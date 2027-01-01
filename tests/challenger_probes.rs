#![cfg(windows)]
use chrono::NaiveDate;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tm_app::cli::CliArgs;
use tm_app::gdi_util::{LayeredSurface, create_font_for_dpi};
use tm_app::panel_layout::resolve_panel_default_text_color;
use tm_app::positioning::{
    PlacementReason, SystemTaskbarBounds, compute_dock_panel_rect, is_pid_alive, rects_overlap,
    resolve_panel_placement,
};
use tm_config::{
    AppConfig, ConfigFileWatcher, DockAnchor, DockMonitorState, DockRect, DockState,
    FileWatchEvent, LookConfig, PanelConfig, TaskbarConfig, decode_ini_bytes,
    import_traffic_monitor_ini_str, sync_plugin_display_str_ini,
};
use tm_core::{
    ColorRef, FontInfo, HistoryTrafficFile, MonitorSnapshot, PublicFormatSettings, SkinAlignment,
    SpeedUnit, format_speed,
};
use tm_plugin_host::{
    ExtendedInfoSettings, ITrafficMonitorRaw, MonitorItem, MouseEventFlag, MouseEventType,
    PluginHostConfig, PluginManager, PluginState, read_wide_ptr, to_wide_null,
};

#[derive(Deserialize)]
struct ProbeRuntimeStatus {
    pid: u32,
    metrics_ticks: u64,
    adapters_count: usize,
    cpu_usage: i32,
    memory_usage: i32,
    plugins_loaded: Vec<String>,
    plugin_items_count: usize,
}

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rustyfiles-traffic-monitor"))
}

fn make_temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rftm_chal_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn probe_antigravity_all_items_dpi_commands_ini_sync_and_mouse_events() {
    let Some(dll_env) = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL") else {
        return;
    };
    let dll_path = PathBuf::from(dll_env);
    if !dll_path.exists() {
        return;
    }

    let cfg_dir = make_temp_dir("ag_full");
    let mut plugin_strs = BTreeMap::new();
    plugin_strs.insert("antigravity_claude".to_string(), "C: ".to_string());
    plugin_strs.insert("antigravity_gemini".to_string(), "G: ".to_string());
    let ini_path = sync_plugin_display_str_ini(&cfg_dir, &plugin_strs, None).unwrap();
    assert!(ini_path.exists());

    let mut cfg = AppConfig::default();
    cfg.taskbar.plugin_display_strings = plugin_strs;
    let ext = ExtendedInfoSettings::from_app_config(&cfg);
    let mut mgr = PluginManager::new(
        PluginHostConfig {
            config_dir: cfg_dir.clone(),
            main_dpi: 96,
            taskbar_dpi: 144,
            ..Default::default()
        },
        ext,
    );
    let idx = mgr.load_plugin_file(&dll_path).expect("load AntigravityPlugin.dll");
    let snap = MonitorSnapshot {
        up_speed_bps: 8192,
        down_speed_bps: 65536,
        today_up_bytes: 2 * 1024 * 1024,
        today_down_bytes: 5 * 1024 * 1024,
        cpu_usage: 44,
        memory_usage: 58,
        cpu_freq_ghz: 4.1,
        ..Default::default()
    };
    mgr.poll_all(&snap);

    let plugin = mgr.plugin(idx).unwrap();
    assert_eq!(plugin.state, PluginState::Loaded);
    assert!(!plugin.metadata.name.is_empty());
    assert!(!plugin.metadata.version.is_empty());
    assert!(!plugin.metadata.author.is_empty());

    let cmds = plugin.commands();
    assert!(!cmds.is_empty());
    for cmd in &cmds {
        assert!(!cmd.name.is_empty());
    }

    for dpi in [96, 144, 192] {
        mgr.update_dpi(dpi, dpi);
        mgr.poll_all(&snap);
        let p = mgr.plugin(idx).unwrap();
        for item in p.items() {
            let w = item.measure_width(None, None, ColorRef::WHITE, dpi);
            assert!(w >= 0);
            if item.is_custom_draw() && w > 0 {
                let h = (26 * dpi) / 96;
                let bmp = item
                    .render_custom(w, h, dpi != 144, None, ColorRef::WHITE)
                    .expect("render_custom");
                assert_eq!(bmp.bgra_premul.len(), (w as usize) * (h as usize) * 4);
                assert!(
                    bmp.bgra_premul
                        .chunks_exact(4)
                        .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3])
                );
            } else {
                let _ = item.label_text();
                let _ = item.value_text();
                let _ = item.sample_text();
            }
            let _ = item.on_mouse_event(
                MouseEventType::WheelUp,
                2,
                2,
                0,
                MouseEventFlag::TaskbarWnd,
            );
            let _ = item.on_mouse_event(
                MouseEventType::WheelDown,
                2,
                2,
                0,
                MouseEventFlag::TaskbarWnd,
            );
        }
    }

    mgr.unload_all();
    drop(mgr);
    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn probe_itraffic_monitor_all_13_items_and_concurrent_callbacks() {
    let cfg_dir = make_temp_dir("tm_host_13");
    let mut mgr = PluginManager::new(
        PluginHostConfig {
            config_dir: cfg_dir.clone(),
            main_dpi: 96,
            taskbar_dpi: 192,
            theme_color: 0x0011_2233,
            language_id: 0x0804,
            on_string_res: Some(Arc::new(|k, s| Some(format!("{s}/{k}")))),
            ..Default::default()
        },
        ExtendedInfoSettings::default(),
    );

    let shared = Arc::clone(mgr.shared_state());
    shared.update_snapshot(MonitorSnapshot {
        up_speed_bps: 10_240,
        down_speed_bps: 1_048_576,
        today_up_bytes: 3 * 1024 * 1024 + 777,
        today_down_bytes: 9 * 1024 * 1024 + 1023,
        cpu_usage: 12,
        memory_usage: 77,
        gpu_usage: -1,
        hdd_usage: 5,
        cpu_temperature: -1.0,
        gpu_temperature: 63.8,
        hdd_temperature: 0.0,
        main_board_temperature: 41.2,
        cpu_freq_ghz: 3.95,
        ..Default::default()
    });

    let app_addr = mgr.host_raw_ptr() as usize;
    unsafe {
        let app = app_addr as *mut ITrafficMonitorRaw;
        let vt = &*(*app).vptr;
        assert_eq!((vt.get_api_version)(app), 1);
        assert_eq!((vt.get_language_id)(app), 0x0804);
        assert_eq!((vt.get_theme_color)(app), 0x0011_2233);
        assert_eq!((vt.get_dpi)(app, 0), 96);
        assert_eq!((vt.get_dpi)(app, 1), 192);
        assert_eq!((vt.get_dpi)(app, 99), 0);

        // Today traffic GetMonitorValue is in bytes, GetMonitorValueString is KB/MB formatted
        assert_eq!(
            (vt.get_monitor_value)(app, MonitorItem::TodayUpTraffic as i32),
            (3 * 1024 * 1024 + 777) as f64
        );
        assert_eq!(
            (vt.get_monitor_value)(app, MonitorItem::TodayDownTraffic as i32),
            (9 * 1024 * 1024 + 1023) as f64
        );
        assert_eq!(
            read_wide_ptr((vt.get_monitor_value_string)(
                app,
                MonitorItem::TodayUpTraffic as i32,
                0
            )),
            "3.00 MB"
        );
        assert_eq!(
            read_wide_ptr((vt.get_monitor_value_string)(
                app,
                MonitorItem::GpuUsage as i32,
                1
            )),
            "-- %"
        );
        assert_eq!(
            read_wide_ptr((vt.get_monitor_value_string)(
                app,
                MonitorItem::CpuTemp as i32,
                1
            )),
            "-- °C"
        );
        assert_eq!(
            read_wide_ptr((vt.get_monitor_value_string)(
                app,
                MonitorItem::GpuTemp as i32,
                1
            )),
            "63 °C"
        );
    }

    let stop = Arc::new(AtomicBool::new(false));
    let mut workers = Vec::new();
    for tid in 0..8usize {
        let stop_r = Arc::clone(&stop);
        workers.push(std::thread::spawn(move || {
            let app = app_addr as *mut ITrafficMonitorRaw;
            let vt = unsafe { &*(*app).vptr };
            let k = to_wide_null(&format!("K{tid}"));
            let s = to_wide_null("S");
            for i in 0..500usize {
                if stop_r.load(Ordering::Relaxed) {
                    break;
                }
                let mi = (i % 13) as i32;
                let val = unsafe { (vt.get_monitor_value)(app, mi) };
                assert!(val.is_finite());
                let txt = unsafe { read_wide_ptr((vt.get_monitor_value_string)(app, mi, (i % 2) as i32)) };
                assert!(!txt.is_empty());
                let res = unsafe { read_wide_ptr((vt.get_string_res)(app, k.as_ptr(), s.as_ptr())) };
                assert_eq!(res, format!("S/K{tid}"));
            }
        }));
    }

    for i in 0..250u64 {
        shared.update_snapshot(MonitorSnapshot {
            up_speed_bps: 512 * (i + 1),
            down_speed_bps: 4096 * (i + 1),
            today_up_bytes: (i + 1) * 1024 * 1024,
            today_down_bytes: (i + 2) * 1024 * 1024,
            cpu_usage: (i % 101) as i32,
            memory_usage: ((i + 30) % 101) as i32,
            ..Default::default()
        });
    }
    stop.store(true, Ordering::Relaxed);
    for w in workers {
        w.join().unwrap();
    }

    drop(mgr);
    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn probe_layered_surface_alpha_floor_and_look_text_color_resolution() {
    let mut surf = LayeredSurface::new(96, 32).expect("DIB surface");
    surf.fill_alpha_floor(1);
    let font = create_font_for_dpi(
        &FontInfo {
            name: "Segoe UI".to_string(),
            size: 10,
            ..Default::default()
        },
        96,
    );
    surf.fill_rect_rgba(4, 4, 80, 20, ColorRef::from_rgb(30, 40, 50), 120);
    surf.draw_text(
        "CPU 42%",
        6,
        4,
        76,
        20,
        font,
        ColorRef::from_rgb(20, 20, 20),
        SkinAlignment::Left,
    );
    surf.ensure_min_alpha(1);
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(
            windows::Win32::Graphics::Gdi::HGDIOBJ(font.0),
        );
    }

    assert!(surf.pixels().chunks_exact(4).all(|px| px[3] >= 1));
    assert!(surf.pixels().chunks_exact(4).any(|px| px[3] >= 120));

    let mut cfg = AppConfig::default();
    let mut look = LookConfig::default();

    // Light look without explicit colors.text -> dark text
    look.theme = "light".into();
    look.colors.text = String::new();
    let c_light = resolve_panel_default_text_color(&cfg, &look);
    assert!(!c_light.is_bright_trafficmonitor());

    // Dark/black look with stock BLACK default_text_color -> adapts to bright/white
    cfg.taskbar.default_text_color = ColorRef::BLACK;
    look.theme = "black".into();
    let c_black = resolve_panel_default_text_color(&cfg, &look);
    assert_eq!(c_black, ColorRef::WHITE);

    // Explicit colors.text overrides fallback
    look.colors.text = "#102030".into();
    assert_eq!(
        resolve_panel_default_text_color(&cfg, &look),
        ColorRef::from_rgb(0x10, 0x20, 0x30)
    );

    // Custom user color with auto_adapt_light_theme = false stays untouched
    cfg.taskbar.default_text_color = ColorRef::from_rgb(12, 220, 90);
    cfg.taskbar.auto_adapt_light_theme = false;
    assert_eq!(
        resolve_panel_default_text_color(&cfg, &look),
        ColorRef::from_rgb(12, 220, 90)
    );
}

#[test]
fn probe_dock_state_multimonitor_negative_coords_missing_islands_and_anchors() {
    let sys_tb = SystemTaskbarBounds {
        taskbar: DockRect {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        },
        start_btn: None,
        tray_notify: Some(DockRect {
            left: 1700,
            top: 1032,
            right: 1920,
            bottom: 1080,
        }),
        taskbar_visible: true,
        fullscreen_active: false,
        ..Default::default()
    };
    let panel_cfg = PanelConfig::default();
    let tb_cfg = TaskbarConfig::default();

    // running = false with live PID -> inactive -> taskbar fallback
    let mut dock_not_running = DockState {
        version: 1,
        pid: std::process::id(),
        running: false,
        edge: "bottom".into(),
        work_area: DockRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        ..Default::default()
    };
    let r_inactive = resolve_panel_placement(
        Some(&dock_not_running),
        is_pid_alive,
        &sys_tb,
        &panel_cfg,
        &tb_cfg,
        150,
        36,
    );
    assert!(!r_inactive.is_dock_active);
    assert_eq!(r_inactive.reason, PlacementReason::TaskbarRight);

    // Multi-monitor: monitors[0] is non-home, monitors[1] is home on negative-X monitor [-1920..0]
    dock_not_running.running = true;
    dock_not_running.monitors = vec![
        DockMonitorState {
            is_home: false,
            away: true,
            dpi_scale: 1.0,
            work_area: DockRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            left_island: None,
            middle_island: None,
            right_island: None,
        },
        DockMonitorState {
            is_home: true,
            away: false,
            dpi_scale: 1.25,
            work_area: DockRect {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080,
            },
            left_island: Some(DockRect {
                left: -1908,
                top: 1020,
                right: -1650,
                bottom: 1068,
            }),
            middle_island: Some(DockRect {
                left: -1300,
                top: 1020,
                right: -600,
                bottom: 1068,
            }),
            right_island: Some(DockRect {
                left: -380,
                top: 1020,
                right: -12,
                bottom: 1068,
            }),
        },
    ];
    let r_neg = compute_dock_panel_rect(&dock_not_running, &panel_cfg, 160, 36);
    assert!(r_neg.visible);
    assert_eq!(r_neg.reason, PlacementReason::DockIsland);
    assert_eq!(r_neg.rect.right, -388);
    assert_eq!(r_neg.rect.left, -548);
    assert!(!rects_overlap(
        r_neg.rect,
        dock_not_running.monitors[1].middle_island.unwrap()
    ));

    // All islands None with ScreenLeftEdge anchor
    let dock_no_islands = DockState {
        version: 1,
        pid: std::process::id(),
        running: true,
        edge: "bottom".into(),
        work_area: DockRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        ..Default::default()
    };
    let mut cfg_screen_left = PanelConfig::default();
    cfg_screen_left.dock_anchor = DockAnchor::ScreenLeftEdge;
    let r_left = compute_dock_panel_rect(&dock_no_islands, &cfg_screen_left, 140, 32);
    assert!(r_left.visible);
    assert_eq!(r_left.reason, PlacementReason::DockIsland);
    assert_eq!(r_left.rect.left, cfg_screen_left.left_gap);

    // No is_home=true in monitors[] falls back to monitors[0] (away=true)
    let mut dock_no_home = dock_no_islands.clone();
    dock_no_home.monitors = vec![DockMonitorState {
        is_home: false,
        away: true,
        ..Default::default()
    }];
    let r_away = compute_dock_panel_rect(&dock_no_home, &panel_cfg, 140, 32);
    assert!(!r_away.visible);
    assert_eq!(r_away.reason, PlacementReason::DockHiddenAway);
}

#[test]
fn probe_common_cpp_formatting_boundaries_history_rollover_and_ini_encodings() {
    // 1. Speed formatting exact boundaries (bytes & bits, normal & short, Auto/KBps/MBps)
    let mut fmt = PublicFormatSettings::default();
    fmt.unit_byte = true;
    fmt.separate_value_unit_with_space = true;
    fmt.speed_unit = SpeedUnit::Auto;
    fmt.speed_short_mode = false;
    assert_eq!(format_speed(10239, &fmt), "10.00 KB/s");
    assert_eq!(format_speed(10240, &fmt), "10.0 KB/s");
    assert_eq!(format_speed(1023999, &fmt), "1000.0 KB/s");
    assert_eq!(format_speed(1024000, &fmt), "0.98 MB/s");
    assert_eq!(format_speed(1024 * 1024 * 1000 - 1, &fmt), "1000.00 MB/s");
    assert_eq!(format_speed(1024 * 1024 * 1000, &fmt), "0.98 GB/s");

    fmt.speed_short_mode = true;
    assert_eq!(format_speed(10239, &fmt), "10.0 K/s");
    assert_eq!(format_speed(10240, &fmt), "10 K/s");
    assert_eq!(format_speed(1023999, &fmt), "1000 K/s");
    assert_eq!(format_speed(1024000, &fmt), "1.0 M/s");

    fmt.speed_unit = SpeedUnit::MBps;
    fmt.hide_unit = true;
    assert_eq!(format_speed(1024 * 1024 * 5, &fmt), "5.0");
    fmt.unit_byte = false;
    fmt.hide_unit = false;
    assert_eq!(format_speed(1024 * 128, &fmt), "1.0 Mb/s");

    // 2. History future-date today reset, leap-year rollover, and 10 MiB autosave boundary
    let feb28 = NaiveDate::from_ymd_opt(2024, 2, 28).unwrap();
    let future_today_file = "\
lines: \"2\"
2099/01/01 500/500
2024/02/28 100/200
";
    let mut hist = HistoryTrafficFile::parse_str(future_today_file, feb28);
    assert_eq!(hist.today_traffic().year, 2024);
    assert_eq!(hist.today_traffic().up_kb, 100);
    assert_eq!(hist.today_traffic().down_kb, 200);
    assert!(hist.history_traffics().is_empty());

    let feb29 = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
    assert!(hist.add_today_traffic_bytes(1024, 2048, feb29));
    let mar01 = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
    assert!(hist.add_today_traffic_bytes(10 * 1024 * 1024 - 1, 0, mar01));
    assert!(!hist.should_autosave(10 * 1024 * 1024));
    assert!(!hist.add_today_traffic_bytes(1, 0, mar01));
    assert!(hist.should_autosave(10 * 1024 * 1024));

    // 3. UTF-16BE BOM, UTF-8 BOM, and sync_plugin_display_str_ini leading/trailing spaces
    let ini_txt = "[task_bar]\r\ntbar_display_item = 7\r\n";
    let mut be_bytes = vec![0xFEu8, 0xFFu8];
    for u in ini_txt.encode_utf16() {
        be_bytes.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(
        import_traffic_monitor_ini_str(&decode_ini_bytes(&be_bytes))
            .taskbar
            .display_item_mask,
        7
    );

    let mut utf8_bom = vec![0xEFu8, 0xBBu8, 0xBFu8];
    utf8_bom.extend_from_slice(ini_txt.as_bytes());
    assert_eq!(
        import_traffic_monitor_ini_str(&decode_ini_bytes(&utf8_bom))
            .taskbar
            .display_item_mask,
        7
    );

    let tmp_dir = make_temp_dir("ini_sync");
    let mut pmap = BTreeMap::new();
    pmap.insert("antigravity_argon".into(), " A: ".into());
    let synced_path = sync_plugin_display_str_ini(&tmp_dir, &pmap, None).unwrap();
    let raw_synced = std::fs::read(&synced_path).unwrap();
    assert!(raw_synced.starts_with(&[0xFF, 0xFE]));
    let reimported = import_traffic_monitor_ini_str(&decode_ini_bytes(&raw_synced));
    assert_eq!(
        reimported
            .taskbar
            .plugin_display_strings
            .get("antigravity_argon")
            .map(String::as_str),
        Some(" A: ")
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn probe_config_watcher_burst_atomic_replacements_and_rapid_stop() {
    let dir = make_temp_dir("watcher_burst");
    let look_path = dir.join("look.json");
    let dock_path = dir.join("dock-state.json");
    std::fs::write(&look_path, br#"{"version":1,"theme":"dark"}"#).unwrap();
    std::fs::write(&dock_path, br#"{"version":1,"running":true}"#).unwrap();

    let (tx, rx) = mpsc::channel();
    let mut watcher =
        ConfigFileWatcher::watch(vec![look_path.clone(), dock_path.clone()], move |ev| {
            let _ = tx.send(ev);
        })
        .unwrap();

    std::thread::sleep(Duration::from_millis(80));
    for i in 0..30usize {
        let tmp = dir.join("look.json.tmp");
        std::fs::write(
            &tmp,
            format!(r#"{{"version":1,"theme":"dark","text_percent":{}}}"#, 90 + i).as_bytes(),
        )
        .unwrap();
        std::fs::rename(&tmp, &look_path).unwrap();
        if i % 5 == 0 {
            let dtmp = dir.join("dock-state.json.tmp");
            std::fs::write(&dtmp, format!(r#"{{"version":1,"pid":{i}}}"#).as_bytes()).unwrap();
            std::fs::rename(&dtmp, &dock_path).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let first = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(first, FileWatchEvent::Changed(_)));

    let start_stop = Instant::now();
    watcher.stop();
    assert!(start_stop.elapsed() < Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn probe_live_binary_cli_flags_apply_cli_settings_and_quit() {
    let args = CliArgs::parse([
        "--theme",
        "light",
        "--lang",
        "zh-CN",
        "--unknown-addon-flag",
        "value",
        "--settings",
    ]);
    assert_eq!(args.theme.as_deref(), Some("light"));
    assert_eq!(args.lang.as_deref(), Some("zh-CN"));
    assert!(args.settings);

    let cfg_dir = make_temp_dir("live_cli");
    let plugins_dir = cfg_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir).unwrap();

    let mut cfg = AppConfig::default();
    cfg.general.monitor_time_span_ms = 200;
    cfg.general.show_notify_icon = false;
    cfg.main_wnd.hide_main_window = true;
    cfg.taskbar.show_taskbar_wnd = false;
    cfg.panel.enable_dock = false;
    cfg.panel.enable_standalone = false;
    cfg.panel.slot = 0;
    cfg.save_atomic(&cfg_dir.join("config.toml")).unwrap();

    let dll_src = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL").map(PathBuf::from);
    let has_ag = dll_src.as_ref().is_some_and(|p| p.exists());
    if let Some(ref src) = dll_src
        && src.exists()
    {
        std::fs::copy(src, plugins_dir.join("AntigravityPlugin.dll")).unwrap();
    }

    let mut child = Command::new(exe_path())
        .args([
            "--config-dir",
            cfg_dir.to_str().unwrap(),
            "--theme",
            "light",
            "--lang",
            "zh-CN",
            "--unknown-flag",
            "ignored",
            "--settings",
        ])
        .env("TRAFFICMONITOR_WRITE_STATUS", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn live app");

    let status_path = cfg_dir.join("runtime-status.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ready = None;
    while Instant::now() < deadline {
        if let Ok(txt) = std::fs::read_to_string(&status_path)
            && let Ok(parsed) = serde_json::from_str::<ProbeRuntimeStatus>(&txt)
            && parsed.metrics_ticks >= 2
            && (!has_ag || !parsed.plugins_loaded.is_empty())
        {
            ready = Some(parsed);
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let st = ready.expect("runtime-status.json ready");
    assert_eq!(st.pid, child.id());
    assert!(st.adapters_count >= 1);
    assert!((0..=100).contains(&st.cpu_usage));
    assert!((0..=100).contains(&st.memory_usage));
    if has_ag {
        assert!(!st.plugins_loaded.is_empty());
        assert!(st.plugin_items_count >= 5);
    }

    // Send ApplyCli (--theme dark --lang en-US) via secondary invocation
    let apply_out = Command::new(exe_path())
        .args([
            "--config-dir",
            cfg_dir.to_str().unwrap(),
            "--theme",
            "dark",
            "--lang",
            "en-US",
        ])
        .output()
        .expect("ApplyCli invocation");
    assert!(apply_out.status.success());

    std::thread::sleep(Duration::from_millis(300));
    let updated_cfg = AppConfig::load_or_default(&cfg_dir.join("config.toml")).unwrap();
    assert_eq!(updated_cfg.general.language, "en-US");

    // Clean exit via --quit while Settings dialog is open
    let quit_out = Command::new(exe_path())
        .args(["--config-dir", cfg_dir.to_str().unwrap(), "--quit"])
        .output()
        .expect("--quit invocation");
    assert!(quit_out.status.success());

    let exit_deadline = Instant::now() + Duration::from_secs(6);
    let exited = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(exited.expect("process exited after --quit").success());
    assert!(cfg_dir.join("history_traffic.dat").exists());

    // --uninstall on non-running config_dir exits 0 cleanly
    let uninst = Command::new(exe_path())
        .args(["--config-dir", cfg_dir.to_str().unwrap(), "--uninstall"])
        .status()
        .expect("--uninstall invocation");
    assert!(uninst.success());

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

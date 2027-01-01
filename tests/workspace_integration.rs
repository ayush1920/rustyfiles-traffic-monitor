#![cfg(windows)]
use serde::Deserialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tm_app::cli::CliArgs;
use tm_app::panel_layout::{FixedMeasurer, collect_render_items, compute_panel_layout};
use tm_app::positioning::{
    PlacementReason, SystemTaskbarBounds, resolve_panel_placement,
};
use tm_config::{AppConfig, DockAnchor, DockRect, DockState, LookConfig, PanelConfig, TaskbarConfig};
use tm_core::{DisplayItem, MonitorSnapshot};
use tm_plugin_host::{ExtendedInfoSettings, PluginHostConfig, PluginManager};

#[derive(Deserialize)]
struct RuntimeStatus {
    pid: u32,
    metrics_ticks: u64,
    adapters_count: usize,
    active_adapter: Option<String>,
    cpu_usage: i32,
    memory_usage: i32,
    plugins_loaded: Vec<String>,
    plugin_items_count: usize,
}

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rustyfiles-traffic-monitor"))
}

fn make_temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rftm_integ_{name}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn live_binary_startup_metrics_plugin_and_quit_ipc() {
    let cfg_dir = make_temp_dir("live_quit");
    let plugins_dir = cfg_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir).unwrap();

    // Pre-write fast polling interval so multiple ticks complete quickly without relying on external config
    let mut cfg = AppConfig::default();
    cfg.general.monitor_time_span_ms = 250;
    cfg.general.show_notify_icon = false;
    cfg.main_wnd.hide_main_window = true;
    cfg.taskbar.show_taskbar_wnd = false;
    cfg.panel.enable_dock = false;
    cfg.panel.enable_standalone = false;
    cfg.panel.slot = 0;
    cfg.save_atomic(&cfg_dir.join("config.toml")).unwrap();

    let antigravity_src = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL").map(PathBuf::from);
    let has_antigravity = antigravity_src.as_ref().is_some_and(|p| p.exists());
    if let Some(ref src) = antigravity_src
        && src.exists()
    {
        std::fs::copy(src, plugins_dir.join("AntigravityPlugin.dll")).unwrap();
        let ini_src = src.with_extension("ini");
        if ini_src.exists() {
            let _ = std::fs::copy(ini_src, plugins_dir.join("AntigravityPlugin.ini"));
        }
    }

    let mut child = Command::new(exe_path())
        .args([
            "--config-dir",
            cfg_dir.to_str().unwrap(),
            "--theme",
            "dark",
            "--lang",
            "en",
            "--unknown-addon-flag",
            "ignored",
        ])
        .env("TRAFFICMONITOR_WRITE_STATUS", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to spawn rustyfiles-traffic-monitor");

    let status_path = cfg_dir.join("runtime-status.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last_status: Option<RuntimeStatus> = None;

    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&status_path)
            && let Ok(parsed) = serde_json::from_str::<RuntimeStatus>(&text)
        {
            let enough_ticks =
                parsed.metrics_ticks >= 2 && (!has_antigravity || !parsed.plugins_loaded.is_empty());
            last_status = Some(parsed);
            if enough_ticks {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let status = last_status.expect("expected runtime-status.json to be written");
    assert_eq!(status.pid, child.id());
    assert!(
        status.metrics_ticks >= 2,
        "expected >= 2 metrics polling intervals, got {}",
        status.metrics_ticks
    );
    assert!(status.adapters_count >= 1, "expected live network adapters");
    assert!(
        status.active_adapter.as_deref().is_none_or(|s| !s.is_empty()),
        "active_adapter should not be empty string"
    );
    assert!((0..=100).contains(&status.cpu_usage));
    assert!((0..=100).contains(&status.memory_usage));
    assert!(cfg_dir.join("config.ini").exists(), "expected synced config.ini");

    if has_antigravity {
        assert!(
            !status.plugins_loaded.is_empty(),
            "expected AntigravityPlugin.dll to load in live app"
        );
        assert!(
            status.plugin_items_count >= 5,
            "expected AntigravityPlugin items, got {}",
            status.plugin_items_count
        );
    }

    // Signal clean exit via --quit IPC
    let quit_out = Command::new(exe_path())
        .args(["--config-dir", cfg_dir.to_str().unwrap(), "--quit"])
        .output()
        .expect("failed to invoke --quit");
    assert!(quit_out.status.success(), "--quit failed: {:?}", quit_out);

    let exit_deadline = Instant::now() + Duration::from_secs(6);
    let exit_status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break Some(st);
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let st = exit_status.expect("process did not exit within timeout after --quit");
    assert!(st.success(), "app exited with non-zero status: {st}");
    assert!(
        cfg_dir.join("history_traffic.dat").exists(),
        "expected history_traffic.dat saved on clean exit"
    );

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn live_binary_headless_smoke_and_uninstall_ipc() {
    let cfg_dir = make_temp_dir("smoke_uninstall");
    let mut cfg = AppConfig::default();
    cfg.general.monitor_time_span_ms = 200;
    cfg.general.show_notify_icon = false;
    cfg.main_wnd.hide_main_window = true;
    cfg.taskbar.show_taskbar_wnd = false;
    cfg.panel.enable_dock = false;
    cfg.panel.enable_standalone = false;
    cfg.panel.slot = 0;
    cfg.save_atomic(&cfg_dir.join("config.toml")).unwrap();

    // 1. Headless smoke timer auto-exit
    let smoke_status = Command::new(exe_path())
        .args([
            "--config-dir",
            cfg_dir.to_str().unwrap(),
            "--headless-smoke",
            "650",
        ])
        .status()
        .expect("failed to run --headless-smoke");
    assert!(smoke_status.success());

    let status_text = std::fs::read_to_string(cfg_dir.join("runtime-status.json"))
        .expect("headless smoke should write runtime-status.json");
    let parsed: RuntimeStatus = serde_json::from_str(&status_text).unwrap();
    assert!(parsed.metrics_ticks >= 1);

    // 2. Persistent instance exited cleanly via --uninstall
    let mut child = Command::new(exe_path())
        .args(["--config-dir", cfg_dir.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to spawn persistent instance");

    std::thread::sleep(Duration::from_millis(500));
    let uninst = Command::new(exe_path())
        .args(["--config-dir", cfg_dir.to_str().unwrap(), "--uninstall"])
        .status()
        .expect("failed to invoke --uninstall");
    assert!(uninst.success());

    let exit_deadline = Instant::now() + Duration::from_secs(6);
    let exited = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break Some(st);
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(exited.expect("process hung after --uninstall").success());

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn end_to_end_panel_layout_and_dock_positioning_integration() {
    let args = CliArgs::parse(["--theme=dark", "--lang", "en", "--unknown"]);
    assert_eq!(args.theme.as_deref(), Some("dark"));
    assert_eq!(args.lang.as_deref(), Some("en"));

    let cfg_dir = make_temp_dir("layout_e2e");
    let mut cfg = AppConfig::default();
    let mut set = cfg.display_item_set();
    set.add(DisplayItem::Up);
    set.add(DisplayItem::Down);
    set.add(DisplayItem::Cpu);
    set.add(DisplayItem::Memory);
    cfg.set_display_item_set(&set);

    let plugins = PluginManager::new(
        PluginHostConfig {
            config_dir: cfg_dir.clone(),
            ..Default::default()
        },
        ExtendedInfoSettings::from_app_config(&cfg),
    );
    let snap = MonitorSnapshot {
        up_speed_bps: 2048,
        down_speed_bps: 1024 * 500,
        cpu_usage: 27,
        memory_usage: 61,
        ..Default::default()
    };
    let mut measurer = FixedMeasurer {
        char_w: 7,
        line_h: 16,
    };
    let look = LookConfig::default();
    let items = collect_render_items(&cfg, &look, &snap, &plugins, &mut measurer, 96, None, None);
    let plan = compute_panel_layout(items, false, 6, 16, 96, false);
    assert!(plan.width > 80);
    assert!(plan.height > 30);

    let dock = DockState {
        version: 1,
        pid: std::process::id(),
        running: true,
        edge: "bottom".to_string(),
        away: false,
        autohide: false,
        unified: false,
        merged: false,
        dpi_scale: 1.0,
        work_area: DockRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        left_island: Some(DockRect {
            left: 12,
            top: 1020,
            right: 240,
            bottom: 1068,
        }),
        middle_island: Some(DockRect {
            left: 600,
            top: 1020,
            right: 1300,
            bottom: 1068,
        }),
        right_island: Some(DockRect {
            left: 1580,
            top: 1020,
            right: 1908,
            bottom: 1068,
        }),
        monitors: vec![],
    };
    let mut panel_cfg = PanelConfig::default();
    panel_cfg.dock_anchor = DockAnchor::LeftOfRightIsland;
    let placement = resolve_panel_placement(
        Some(&dock),
        tm_app::positioning::is_pid_alive,
        &SystemTaskbarBounds::default(),
        &panel_cfg,
        &TaskbarConfig::default(),
        plan.width,
        plan.height,
    );
    assert!(placement.visible);
    assert!(placement.is_dock_active);
    assert_eq!(placement.reason, PlacementReason::DockIsland);
    assert_eq!(placement.rect.right, 1580 - panel_cfg.gap_from_island);

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

// ============================================================================
// Gate 2 Adversarial / Regression Probes
// ============================================================================

#[test]
fn regression_antigravity_rapid_poll_render_extended_info_and_edge_sizes() {
    use tm_core::ColorRef;
    use tm_plugin_host::PluginState;

    let Some(dll_env) = std::env::var_os("TRAFFICMONITOR_TEST_PLUGIN_DLL") else {
        return;
    };
    let dll_path = PathBuf::from(dll_env);
    if !dll_path.exists() {
        return;
    }

    let cfg_dir = make_temp_dir("ag_rapid");
    let mut cfg = AppConfig::default();
    cfg.taskbar.format.hide_percent = false;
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
    assert_eq!(mgr.plugin(idx).unwrap().state, PluginState::Loaded);

    for cycle in 0..120u64 {
        let dpi = match cycle % 3 {
            0 => 96,
            1 => 144,
            _ => 192,
        };
        mgr.update_dpi(dpi, dpi);

        if cycle % 30 == 0 {
            let mut ext2 = ExtendedInfoSettings::from_app_config(&cfg);
            ext2.taskbar_wnd_not_show_percent = (cycle % 60) == 0;
            ext2.label_text_color = ColorRef::from_rgb(240, 240, 240);
            ext2.value_text_color = ColorRef::from_rgb(100, 200, 255);
            mgr.push_extended_info(ext2);
        }

        let snap = MonitorSnapshot {
            up_speed_bps: 1024 * (cycle + 1),
            down_speed_bps: 4096 * (cycle + 1),
            today_up_bytes: (cycle + 1) * 1024 * 1024,
            today_down_bytes: (cycle + 1) * 2 * 1024 * 1024,
            cpu_usage: (cycle % 101) as i32,
            memory_usage: ((cycle + 25) % 101) as i32,
            cpu_freq_ghz: 3.75,
            ..Default::default()
        };
        mgr.poll_all(&snap);

        let plugin = mgr.plugin(idx).unwrap();
        for item in plugin.items() {
            let w = item.measure_width(None, None, ColorRef::WHITE, dpi);
            assert!(w >= 0, "negative width on cycle {cycle} item {}", item.id());
            if item.is_custom_draw() && w > 0 {
                let h = (24 * dpi) / 96;
                let bmp = item
                    .render_custom(w, h, cycle % 2 == 0, None, ColorRef::WHITE)
                    .expect("render_custom failed");
                assert_eq!(bmp.bgra_premul.len(), (w as usize) * (h as usize) * 4);
                assert!(bmp
                    .bgra_premul
                    .chunks_exact(4)
                    .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));
            }
        }
    }

    // Boundary render sizes (0x0 and 1x1) must not crash
    let item0 = mgr.plugin(idx).unwrap().item(0).unwrap();
    let empty_bmp = item0.render_custom(0, 0, true, None, ColorRef::WHITE).unwrap();
    assert!(empty_bmp.bgra_premul.is_empty());
    let tiny_bmp = item0.render_custom(1, 1, false, None, ColorRef::WHITE).unwrap();
    assert_eq!(tiny_bmp.bgra_premul.len(), 4);

    mgr.unload_all();
    drop(mgr);
    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn regression_concurrent_itrafficmonitor_host_callbacks_and_today_bytes_vs_kb() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tm_plugin_host::{ITrafficMonitorRaw, MonitorItem, read_wide_ptr, to_wide_null};

    let cfg_dir = make_temp_dir("concurrent_host");
    let mut mgr = PluginManager::new(
        PluginHostConfig {
            config_dir: cfg_dir.clone(),
            taskbar_dpi: 144,
            theme_color: 0x00AA_BBCC,
            on_string_res: Some(Arc::new(|key, sec| Some(format!("{sec}:{key}")))),
            ..Default::default()
        },
        ExtendedInfoSettings::default(),
    );

    let shared = Arc::clone(mgr.shared_state());
    shared.update_snapshot(MonitorSnapshot {
        up_speed_bps: 12_345,
        down_speed_bps: 67_890,
        today_up_bytes: 5 * 1024 * 1024 + 512,
        today_down_bytes: 12 * 1024 * 1024 + 256,
        cpu_usage: 33,
        memory_usage: 66,
        ..Default::default()
    });

    let app_addr = mgr.host_raw_ptr() as usize;
    unsafe {
        let app = app_addr as *mut ITrafficMonitorRaw;
        let vt = &*(*app).vptr;
        assert_eq!(
            (vt.get_monitor_value)(app, MonitorItem::TodayUpTraffic as i32),
            (5 * 1024 * 1024 + 512) as f64
        );
        assert_eq!(
            (vt.get_monitor_value)(app, MonitorItem::TodayDownTraffic as i32),
            (12 * 1024 * 1024 + 256) as f64
        );
        let s_up = read_wide_ptr((vt.get_monitor_value_string)(
            app,
            MonitorItem::TodayUpTraffic as i32,
            0,
        ));
        assert_eq!(s_up, "5.00 MB");
        let cfg_str = read_wide_ptr((vt.get_plugin_config_dir)(app));
        assert!(cfg_str.ends_with("plugins\\"));
    }

    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for tid in 0..8usize {
        let stop_r = Arc::clone(&stop);
        handles.push(std::thread::spawn(move || {
            let app = app_addr as *mut ITrafficMonitorRaw;
            let vt = unsafe { &*(*app).vptr };
            let k = to_wide_null(&format!("KEY_{tid}"));
            let sec = to_wide_null("SEC");
            for i in 0..400usize {
                if stop_r.load(Ordering::Relaxed) {
                    break;
                }
                let mi = (i % 13) as i32;
                let _v = unsafe { (vt.get_monitor_value)(app, mi) };
                let s = unsafe { read_wide_ptr((vt.get_monitor_value_string)(app, mi, (i % 2) as i32)) };
                assert!(!s.is_empty(), "empty value string for mi={mi}");
                let res = unsafe { read_wide_ptr((vt.get_string_res)(app, k.as_ptr(), sec.as_ptr())) };
                assert_eq!(res, format!("SEC:KEY_{tid}"));
            }
        }));
    }

    for i in 0..300u64 {
        shared.update_snapshot(MonitorSnapshot {
            up_speed_bps: 1024 * (i + 1),
            down_speed_bps: 2048 * (i + 1),
            today_up_bytes: (i + 1) * 1024 * 1024,
            today_down_bytes: (i + 2) * 1024 * 1024,
            cpu_usage: (i % 101) as i32,
            memory_usage: ((i + 10) % 101) as i32,
            ..Default::default()
        });
        shared.set_dpi(96 + ((i % 3) as i32) * 48, 96 + ((i % 3) as i32) * 48);
    }
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().unwrap();
    }

    drop(mgr);
    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn regression_corrupt_and_x86_dll_handling_does_not_crash() {
    use tm_plugin_host::PluginState;

    let cfg_dir = make_temp_dir("bad_dlls");
    let plugins_dir = cfg_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir).unwrap();

    std::fs::write(plugins_dir.join("01_corrupt.dll"), b"NOT_A_PE_FILE").unwrap();

    let mut x86_pe = vec![0u8; 128];
    x86_pe[0..2].copy_from_slice(b"MZ");
    x86_pe[60..64].copy_from_slice(&64u32.to_le_bytes());
    x86_pe[64..68].copy_from_slice(b"PE\0\0");
    x86_pe[68..70].copy_from_slice(&0x014Cu16.to_le_bytes());
    std::fs::write(plugins_dir.join("02_x86.dll"), &x86_pe).unwrap();

    let mut mgr = PluginManager::new(
        PluginHostConfig {
            config_dir: cfg_dir.clone(),
            ..Default::default()
        },
        ExtendedInfoSettings::default(),
    );
    mgr.load_plugins(&[]).expect("load_plugins should not fail on bad DLLs");
    assert_eq!(mgr.plugins().len(), 2);
    assert!(matches!(mgr.plugins()[0].state, PluginState::ModuleLoadFailed(_)));
    assert!(matches!(
        mgr.plugins()[1].state,
        PluginState::UnsupportedArchitecture(_)
    ));
    assert!(mgr.all_items().is_empty());

    let _ = std::fs::remove_dir_all(&cfg_dir);
}

#[test]
fn regression_dock_pid_liveness_away_unified_merged_narrow_gap_and_anchors() {
    use tm_app::positioning::{compute_dock_panel_rect, is_pid_alive, rects_overlap};
    use tm_config::DockMonitorState;

    let sys_tb = SystemTaskbarBounds {
        taskbar: DockRect {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        },
        start_btn: Some(DockRect {
            left: 10,
            top: 1034,
            right: 54,
            bottom: 1078,
        }),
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

    let mk_dock = |pid: u32, away: bool, unified: bool, merged: bool| DockState {
            version: 1,
            pid,
            running: true,
            edge: "bottom".to_string(),
            away,
            autohide: false,
            unified,
            merged,
            dpi_scale: 1.0,
            work_area: DockRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            left_island: Some(DockRect {
                left: 12,
                top: 1020,
                right: 260,
                bottom: 1068,
            }),
            middle_island: Some(DockRect {
                left: 600,
                top: 1020,
                right: 1320,
                bottom: 1068,
            }),
            right_island: Some(DockRect {
                left: 1520,
                top: 1020,
                right: 1908,
                bottom: 1068,
            }),
            monitors: vec![],
    };

    for dead_pid in [0, 999_999_999, u32::MAX] {
        let dock = mk_dock(dead_pid, false, false, false);
        let res = resolve_panel_placement(
            Some(&dock),
            is_pid_alive,
            &sys_tb,
            &panel_cfg,
            &tb_cfg,
            160,
            36,
        );
        assert!(!res.is_dock_active, "dead pid {dead_pid} should not be active");
        assert_eq!(res.reason, PlacementReason::TaskbarRight);
    }

    let mut dock_mon_away = mk_dock(std::process::id(), false, false, false);
    dock_mon_away.monitors.push(DockMonitorState {
        is_home: true,
        away: true,
        dpi_scale: 1.0,
        work_area: dock_mon_away.work_area,
        left_island: dock_mon_away.left_island,
        middle_island: dock_mon_away.middle_island,
        right_island: dock_mon_away.right_island,
    });
    let res_away = resolve_panel_placement(
        Some(&dock_mon_away),
        is_pid_alive,
        &sys_tb,
        &panel_cfg,
        &tb_cfg,
        160,
        36,
    );
    assert!(!res_away.visible);
    assert_eq!(res_away.reason, PlacementReason::DockHiddenAway);

    // Exact gap boundary: middle.right = 1320, right.left = 1520 => avail = 200; gap = 8 => max w = 184
    let dock_fit = mk_dock(std::process::id(), false, false, false);
    let exact_fit = compute_dock_panel_rect(&dock_fit, &panel_cfg, 184, 36);
    assert_eq!(exact_fit.reason, PlacementReason::DockIsland);
    assert_eq!(exact_fit.rect.left, 1328);
    assert_eq!(exact_fit.rect.right, 1512);

    let narrow_fail = compute_dock_panel_rect(&dock_fit, &panel_cfg, 185, 36);
    assert_ne!(narrow_fail.reason, PlacementReason::DockIsland);
    assert!(!rects_overlap(narrow_fail.rect, dock_fit.middle_island.unwrap()));
    assert!(!rects_overlap(narrow_fail.rect, dock_fit.right_island.unwrap()));
    assert!(!rects_overlap(narrow_fail.rect, dock_fit.left_island.unwrap()));

    let mut dock_merged = mk_dock(std::process::id(), false, true, true);
    dock_merged.left_island = None;
    let res_merged = compute_dock_panel_rect(&dock_merged, &panel_cfg, 160, 36);
    assert!(res_merged.visible);
    assert_eq!(res_merged.reason, PlacementReason::DockScreenLeftFallback);
    assert_eq!(res_merged.rect.left, 12);

    let mut dock_top = DockState {
        version: 1,
        pid: std::process::id(),
        running: true,
        edge: "top".to_string(),
        away: false,
        autohide: false,
        unified: true,
        merged: false,
        dpi_scale: 1.5,
        work_area: DockRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        left_island: Some(DockRect {
            left: 12,
            top: 12,
            right: 300,
            bottom: 60,
        }),
        middle_island: Some(DockRect {
            left: 600,
            top: 12,
            right: 1320,
            bottom: 60,
        }),
        right_island: Some(DockRect {
            left: 1520,
            top: 12,
            right: 1908,
            bottom: 60,
        }),
        monitors: vec![],
    };
    let res_top = compute_dock_panel_rect(&dock_top, &panel_cfg, 160, 36);
    assert_eq!(res_top.reason, PlacementReason::DockAboveIslandFallback);
    assert_eq!(res_top.rect.top, 66);

    let mut cfg_rol = PanelConfig::default();
    cfg_rol.dock_anchor = DockAnchor::RightOfLeftIsland;
    dock_top.unified = false;
    let res_rol = compute_dock_panel_rect(&dock_top, &cfg_rol, 160, 36);
    assert_eq!(res_rol.reason, PlacementReason::DockIsland);
    assert_eq!(res_rol.rect.left, 308);
}

#[test]
fn regression_dpi_scaling_and_ini_history_speed_boundaries() {
    use chrono::NaiveDate;
    use tm_config::{decode_ini_bytes, import_traffic_monitor_ini_str};
    use tm_core::{
        ColorRef, CommonDisplayItem, HistoryTrafficFile, PublicFormatSettings, SpeedUnit,
        format_speed,
    };
    use tm_plugin_host::scale_dpi;

    // 1. DPI scaling (96, 144, 192)
    assert_eq!(scale_dpi(80, 96), 80);
    assert_eq!(scale_dpi(80, 144), 120);
    assert_eq!(scale_dpi(80, 192), 160);

    let items = vec![
        tm_app::panel_layout::PanelRenderItem {
            id: CommonDisplayItem::BuiltIn(DisplayItem::Up),
            label: "↑: ".into(),
            value: "1.2 M/s".into(),
            label_color: ColorRef::WHITE,
            value_color: ColorRef::WHITE,
            is_custom_draw: false,
            is_double_line_exclusive: false,
            draw_resource_graph: false,
            resource_graph_ratio: None,
            plugin_indices: None,
            width: 80,
            label_width: 20,
            value_width: 60,
        },
        tm_app::panel_layout::PanelRenderItem {
            id: CommonDisplayItem::BuiltIn(DisplayItem::Down),
            label: "↓: ".into(),
            value: "12.3 M/s".into(),
            label_color: ColorRef::WHITE,
            value_color: ColorRef::WHITE,
            is_custom_draw: false,
            is_double_line_exclusive: false,
            draw_resource_graph: false,
            resource_graph_ratio: None,
            plugin_indices: None,
            width: 90,
            label_width: 20,
            value_width: 70,
        },
    ];
    let p96 = compute_panel_layout(items.clone(), false, 5, 16, 96, false);
    let p144 = compute_panel_layout(items.clone(), false, 5, 24, 144, false);
    let p192 = compute_panel_layout(items, false, 5, 32, 192, false);
    assert!(p144.width > p96.width && p192.width > p144.width);
    assert!(p144.height > p96.height && p192.height > p144.height);

    // 2. UTF-16LE odd trailing byte & missing sections
    let raw = "[task_bar]\r\ntbar_display_item = 15\r\n";
    let mut bytes = vec![0xFFu8, 0xFEu8];
    for u in raw.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    bytes.push(0xAA);
    let cfg = import_traffic_monitor_ini_str(&decode_ini_bytes(&bytes));
    assert_eq!(cfg.taskbar.display_item_mask, 15);
    assert_eq!(
        import_traffic_monitor_ini_str("orphan = 1\n[unknown]\nx = y\n"),
        AppConfig::default()
    );

    // 3. History rollover, future date, invalid leap day, zero-byte lines
    let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    let sample = "\u{feff}lines: \"5\"
2026/12/31 0/0
2099/05/05 888/999
2026/12/30 0/0
2026/12/29 100/200
2026/02/29 50/50
";
    let mut hist = HistoryTrafficFile::parse_str(sample, today);
    assert_eq!(hist.today_traffic().total_kb(), 0);
    assert_eq!(hist.history_traffics().len(), 1);
    assert_eq!(hist.history_traffics()[0].day, 29);

    hist.add_today_traffic_bytes(500, 500, today);
    assert_eq!(hist.today_traffic().total_kb(), 0);
    let jan1 = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    assert!(hist.add_today_traffic_bytes(2048, 4096, jan1));
    assert_eq!(hist.today_traffic().year, 2027);
    assert_eq!(hist.today_traffic().up_kb, 2);
    assert_eq!(hist.today_traffic().down_kb, 4);

    // 4. Common.cpp speed formatting boundaries
    let mut fmt = PublicFormatSettings::default();
    fmt.unit_byte = true;
    fmt.separate_value_unit_with_space = true;
    fmt.speed_unit = SpeedUnit::Auto;
    fmt.speed_short_mode = false;
    assert_eq!(format_speed(10229, &fmt), "9.99 KB/s");
    assert_eq!(format_speed(10240, &fmt), "10.0 KB/s");
    assert_eq!(format_speed(1024 * 1000 - 102, &fmt), "999.9 KB/s");
    assert_eq!(format_speed(1024 * 1000, &fmt), "0.98 MB/s");
    assert_eq!(format_speed(1024 * 1024 * 1000 - 10240, &fmt), "999.99 MB/s");
    assert_eq!(format_speed(1024 * 1024 * 1000, &fmt), "0.98 GB/s");

    fmt.speed_short_mode = true;
    assert_eq!(format_speed(1024 * 9 + 512, &fmt), "9.5 K/s");
    assert_eq!(format_speed(1024 * 10, &fmt), "10 K/s");
    assert_eq!(format_speed(1024 * 1000 - 1, &fmt), "1000 K/s");
    assert_eq!(format_speed(1024 * 1000, &fmt), "1.0 M/s");

    fmt.unit_byte = false;
    assert_eq!(format_speed(128, &fmt), "1.0 Kb/s");
    fmt.speed_short_mode = false;
    assert_eq!(format_speed(128, &fmt), "1.00 Kb/s");
    fmt.hide_unit = true;
    fmt.speed_unit = SpeedUnit::KBps;
    assert_eq!(format_speed(128, &fmt), "1.00");
}

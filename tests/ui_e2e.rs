#![cfg(windows)]

//! Comprehensive end-to-end test suite for TrafficMonitor's modernized Fluent UI,
//! 6-slot RustyFiles Dock integration, rich hover tooltips, usage bar visibility,
//! option persistence, and Traffic History crash regression.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tm_app::fluent_ui::{FluentPalette, FrameInput, UiState, shutdown_d2d};
use tm_app::gdi_util::LayeredSurface;
use tm_app::tooltip_wnd::{build_structured_tooltip_lines, render_tooltip_surface};
use tm_app::ui_dialogs::{
    DeferredAction, PluginSelection, SettingsItemEntry, SettingsState, close_all_dialogs,
    open_or_focus_connection_details, open_or_focus_history, open_or_focus_settings,
    render_settings_frame, update_connection_details, update_history_window,
};
use tm_app::ui_dialogs_sub::{
    ConnDetailsState, HistoryMode, HistoryState, render_connection_frame, render_history_frame,
};
use tm_config::{
    AcrylicBlur, AppConfig, AppearanceConfig, CredentialMode, DockAnchor, LookConfig,
    PanelPlacementMode, ThemeMode, WindowLayer, WindowMaterial,
};
use tm_core::{
    AdapterInfo, CpuMethod, DisplayItem, DoubleClickAction, DriveSpaceDisplay, DriveSpaceInfo,
    HardwareItems, HistoryTrafficFile, HistoryTrafficViewType, MemoryDisplay, MonitorSnapshot,
    SpeedUnit, TrafficTipUnit,
};
use tm_engine::{Cell, build_rich_tooltip, frame};
use tm_metrics::AdapterConnectionDetail;
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::HWND;

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("tm_ui_e2e_{tag}_{nanos}"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rustyfiles-traffic-monitor"))
}

fn sample_snapshot() -> MonitorSnapshot {
    MonitorSnapshot {
        up_speed_bps: 184 * 1024,
        down_speed_bps: 12_400 * 1024,
        today_up_bytes: 910 * 1024 * 1024,
        today_down_bytes: 4_850 * 1024 * 1024,
        cpu_usage: 24,
        memory_usage: 68,
        used_memory_kb: 21 * 1024 * 1024,
        total_memory_kb: 32 * 1024 * 1024,
        gpu_usage: 31,
        hdd_usage: 12,
        cpu_temperature: 54.0,
        gpu_temperature: 47.0,
        hdd_temperature: 36.0,
        main_board_temperature: 41.0,
        cpu_freq_ghz: 4.35,
        active_adapter_name: Some("Intel(R) Wi-Fi 6E AX211 160MHz".to_string()),
        drives: vec![
            DriveSpaceInfo {
                mount: "C:".into(),
                label: "Windows".into(),
                used_bytes: 342 * 1024 * 1024 * 1024,
                total_bytes: 476 * 1024 * 1024 * 1024,
                free_bytes: 134 * 1024 * 1024 * 1024,
                used_percent: 72,
            },
            DriveSpaceInfo {
                mount: "D:".into(),
                label: "Data".into(),
                used_bytes: 240 * 1024 * 1024 * 1024,
                total_bytes: 500 * 1024 * 1024 * 1024,
                free_bytes: 260 * 1024 * 1024 * 1024,
                used_percent: 48,
            },
        ],
        ..MonitorSnapshot::default()
    }
}

fn sample_provider_extras() -> Vec<(Vec<Cell>, String)> {
    vec![
        (
            vec![
                Cell {
                    icon: "Antigravity".into(),
                    label: "G".into(),
                    value: "81%".into(),
                    pct: Some(81),
                    timer: "3h 25m".into(),
                    style: 2,
                    align: true,
                    fixed: true,
                    dim: true,
                    ..Cell::default()
                },
                Cell {
                    label: "Wk".into(),
                    value: "45%".into(),
                    pct: Some(45),
                    timer: "2d 8h".into(),
                    style: 2,
                    align: true,
                    fixed: true,
                    dim: true,
                    ..Cell::default()
                },
            ],
            "Antigravity · work@example.com\nGemini 5h | 81% | 3h 25m\nClaude 5h | 64% | 3h 25m\nWeekly | 45% | 2d 8h"
                .into(),
        ),
        (
            vec![Cell {
                icon: "Kiro".into(),
                label: "".into(),
                value: "74%".into(),
                pct: Some(74),
                timer: "14d".into(),
                style: 2,
                align: true,
                fixed: true,
                dim: true,
                ..Cell::default()
            }],
            "Kiro · Pro\nCredits | 74% | 14d".into(),
        ),
    ]
}

fn sample_history() -> HistoryTrafficFile {
    let mut text = String::from("lines:28\n");
    for day in (1..=28).rev() {
        // Vary daily totals across <1 GB, 1-5 GB, 5-20 GB, and >20 GB heatmap tiers
        let mult: u64 = match day % 5 {
            0 => 42,
            1 => 2,
            2 => 8,
            3 => 18,
            _ => 4,
        };
        let up = mult * 140_000;
        let dn = mult * 480_000;
        text.push_str(&format!("2026/12/{day:02} {up}/{dn}\n"));
    }
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
    HistoryTrafficFile::parse_str(&text, today)
}

fn maybe_dump_bmp(name: &str, surf: &LayeredSurface) {
    let Ok(dir) = std::env::var("TM_DUMP_SHOTS_DIR") else {
        return;
    };
    if dir.is_empty() || surf.width <= 0 || surf.height <= 0 {
        return;
    }
    let dir_p = Path::new(&dir);
    let _ = std::fs::create_dir_all(dir_p);
    let w = surf.width as u32;
    let h = surf.height as u32;
    let pixel_bytes = (w * h * 4) as u32;
    let file_size = 54 + pixel_bytes;
    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(w as i32).to_le_bytes());
    // Negative height = top-down DIB matching LayeredSurface pixel order
    bmp.extend_from_slice(&(-(h as i32)).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&32u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_bytes.to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    // Un-premultiply slightly or keep opaque alpha for crisp viewer preview
    let px = surf.pixels();
    for chunk in px.chunks_exact(4) {
        let a = chunk[3];
        if a == 0 {
            bmp.extend_from_slice(&[24, 26, 31, 255]);
        } else if a == 255 {
            bmp.extend_from_slice(chunk);
        } else {
            let af = f32::from(a) / 255.0;
            let b = (f32::from(chunk[0]) / af).min(255.0) as u8;
            let g = (f32::from(chunk[1]) / af).min(255.0) as u8;
            let r = (f32::from(chunk[2]) / af).min(255.0) as u8;
            bmp.extend_from_slice(&[b, g, r, 255]);
        }
    }
    let _ = std::fs::write(dir_p.join(format!("{name}.bmp")), bmp);
}

#[test]
fn dock_all_six_slots_config_and_frame_roundtrip() {
    let dir = unique_temp_dir("slots");
    let snap = sample_snapshot();
    let extras = sample_provider_extras();

    let expected = [
        (0u8, false, 1u8, "Dock · Left Start"),
        (0u8, true, 4u8, "Dock · Left End"),
        (1u8, false, 5u8, "Dock · Center Start"),
        (1u8, true, 2u8, "Dock · Center End"),
        (2u8, false, 6u8, "Dock · Right Start"),
        (2u8, true, 3u8, "Dock · Right End"),
    ];

    for (seg, at_end, wire_slot, label) in expected {
        let mut cfg = AppConfig::default();
        cfg.panel.set_dock_slot(seg, at_end);
        assert_eq!(cfg.panel.slot, wire_slot);
        assert_eq!(cfg.panel.dock_slot_parts(), (seg, at_end));
        assert_eq!(cfg.panel.slot_label(), label);

        let path = dir.join(format!("slot_{wire_slot}.toml"));
        cfg.save_atomic(&path).unwrap();
        let reloaded = AppConfig::load_or_default(&path).unwrap();
        assert_eq!(reloaded.panel.slot, wire_slot);
        assert_eq!(reloaded.panel.dock_slot_parts(), (seg, at_end));

        let f = frame(&reloaded, &snap, &extras);
        assert_eq!(f.slot, wire_slot);
        assert!(
            (56..=560).contains(&f.width),
            "slot {wire_slot} width out of bounds: {}",
            f.width
        );
        assert!(!f.rows.is_empty());
        assert!(!f.tip.is_empty(), "default config should populate rich tooltip");
    }

    // Standalone (slot 0)
    let mut standalone = AppConfig::default();
    standalone.panel.slot = 0;
    assert_eq!(standalone.panel.slot_label(), "Standalone");
    standalone.normalize();
    assert_eq!(standalone.panel.slot, 0);

    // Out-of-range slot (> 6) clamps back to 1
    let mut bad = AppConfig::default();
    bad.panel.slot = 99;
    bad.normalize();
    assert_eq!(bad.panel.slot, 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn appearance_themes_materials_and_blur_roundtrip() {
    let dir = unique_temp_dir("appearance");
    let base_dark = LookConfig {
        theme: "dark".into(),
        ..LookConfig::default()
    };

    for theme in [ThemeMode::Auto, ThemeMode::Dark, ThemeMode::Light] {
        for material in [
            WindowMaterial::Acrylic,
            WindowMaterial::Mica,
            WindowMaterial::Plain,
        ] {
            for blur in [AcrylicBlur::Off, AcrylicBlur::Light, AcrylicBlur::Full] {
                let mut cfg = AppConfig::default();
                cfg.appearance = AppearanceConfig {
                    theme,
                    material,
                    acrylic_blur: blur,
                    tint_opacity: 48,
                };
                let toml_str = cfg.to_toml_string().unwrap();
                let parsed = AppConfig::from_toml_str(&toml_str).unwrap();
                assert_eq!(parsed.appearance, cfg.appearance);

                let eff = parsed.effective_look(&base_dark);
                match theme {
                    ThemeMode::Dark | ThemeMode::Auto => assert!(eff.is_dark()),
                    ThemeMode::Light => assert!(!eff.is_dark()),
                }
                let pal = FluentPalette::resolve(eff.is_dark(), &parsed.appearance);
                // DeskKeep-aligned surface alpha contract:
                // - Plain: opaque (1.0)
                // - Acrylic: exact linear tint_opacity% (0.48)
                // - Mica: pure transparent (0.0) so native Win11 Mica shines unsmothered
                match material {
                    WindowMaterial::Plain => assert!((pal.window_bg.a - 1.0).abs() < 0.001),
                    WindowMaterial::Acrylic => assert!((pal.window_bg.a - 0.48).abs() < 0.005),
                    WindowMaterial::Mica => assert!(pal.window_bg.a.abs() < 0.001),
                }
                // Ensure text vs window background have strong luminance contrast
                let bg_lum = pal.window_bg.r * 0.299 + pal.window_bg.g * 0.587 + pal.window_bg.b * 0.114;
                let fg_lum = pal.text.r * 0.299 + pal.text.g * 0.587 + pal.text.b * 0.114;
                assert!(
                    (bg_lum - fg_lum).abs() > 0.55,
                    "poor contrast for theme={theme:?} material={material:?}"
                );
            }
        }
    }

    // DWM corner radius mapping (0 => DONOTROUND=1, 1..=5 => ROUNDSMALL=3, 6+ => ROUND=2)
    assert_eq!(tm_app::ui_theme::dwm_corner_preference_for_radius(0), 1);
    assert_eq!(tm_app::ui_theme::dwm_corner_preference_for_radius(4), 3);
    assert_eq!(tm_app::ui_theme::dwm_corner_preference_for_radius(12), 2);

    // Clamp bounds
    let mut cfg = AppConfig::default();
    cfg.appearance.tint_opacity = 5;
    cfg.normalize();
    assert_eq!(cfg.appearance.tint_opacity, 20);
    cfg.appearance.tint_opacity = 250;
    cfg.normalize();
    assert_eq!(cfg.appearance.tint_opacity, 95);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_bar_visibility_for_system_and_providers() {
    let snap = sample_snapshot();
    let extras = sample_provider_extras();

    let mut cfg_off = AppConfig::default();
    cfg_off.taskbar.show_status_bar = false;
    let f_off = frame(&cfg_off, &snap, &extras);

    let mut cfg_on = AppConfig::default();
    cfg_on.taskbar.show_status_bar = true;
    let f_on = frame(&cfg_on, &snap, &extras);

    // Without show_status_bar, no cell has style == 5 (system inline bar)
    assert!(
        !f_off.rows.iter().flatten().any(|c| c.style == 5),
        "style 5 should only appear when show_status_bar is enabled"
    );
    // With show_status_bar, CPU and Memory cells emit style == 5 with valid percentages
    let style5_cells: Vec<&Cell> = f_on.rows.iter().flatten().filter(|c| c.style == 5).collect();
    assert!(
        style5_cells.len() >= 2,
        "expected CPU & Mem inline usage bars, got {}",
        style5_cells.len()
    );
    assert!(style5_cells.iter().all(|c| c.pct.is_some()));

    // Provider bar cells (style == 2) are preserved and frame width widens to avoid clipping
    let style2_cells: Vec<&Cell> = f_on.rows.iter().flatten().filter(|c| c.style == 2).collect();
    assert!(
        !style2_cells.is_empty(),
        "expected provider usage bar cells (style == 2)"
    );
    assert!(
        f_on.width >= f_off.width,
        "width with usage bars ({}) should be >= without ({})",
        f_on.width,
        f_off.width
    );
}

#[test]
fn rich_tooltip_structure_and_d2d_card_rendering() {
    let dir = unique_temp_dir("tooltip");
    let snap = sample_snapshot();
    let extras = sample_provider_extras();
    let mut cfg = AppConfig::default();
    let plugins = PluginManager::from_app_config(&dir, &cfg, None, None);

    // Default config has show_tool_tip == true
    assert!(cfg.taskbar.show_tool_tip);
    let dock_tip = build_rich_tooltip(&cfg, &snap, &extras);
    assert!(dock_tip.contains("Adapter: Intel(R) Wi-Fi 6E AX211 160MHz"));
    assert!(dock_tip.contains("Speed: ↑"));
    assert!(dock_tip.contains("CPU: 24"), "dock_tip={dock_tip}");
    assert!(dock_tip.contains("Mem: 68"), "dock_tip={dock_tip}");
    assert!(dock_tip.contains("Thermals:"));
    assert!(dock_tip.contains("---"));
    assert!(dock_tip.contains("Gemini 5h | 81% | 3h 25m"));
    assert!(dock_tip.len() <= 2000);

    // Standalone structured lines match Dock content
    let lines = build_structured_tooltip_lines(&cfg, &snap, &plugins, &extras);
    assert!(lines.len() >= 10);

    // Render Direct2D card in Dark and Light modes
    for (tag, theme) in [("dark", ThemeMode::Dark), ("light", ThemeMode::Light)] {
        cfg.appearance.theme = theme;
        let look = LookConfig::default();
        let surf = render_tooltip_surface(&lines, 96, &cfg, &look).expect("render tooltip surface");
        assert!(surf.width >= 300 && surf.height >= 120);
        let filled = surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(filled > 15_000, "tooltip {tag} rendered too few pixels: {filled}");
        maybe_dump_bmp(&format!("tooltip_{tag}"), &surf);
    }

    // Disabling show_tool_tip suppresses Dock tooltip
    cfg.taskbar.show_tool_tip = false;
    assert!(build_rich_tooltip(&cfg, &snap, &extras).is_empty());

    shutdown_d2d();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_all_tabs_controls_render_and_toml_persistence() {
    let dir = unique_temp_dir("settings_all");
    let mut cfg = AppConfig::default();

    // Mutate options across ALL 5 tabs to verify every field persists cleanly
    cfg.appearance = AppearanceConfig {
        theme: ThemeMode::Dark,
        material: WindowMaterial::Acrylic,
        acrylic_blur: AcrylicBlur::Full,
        tint_opacity: 48,
    };
    cfg.panel.set_dock_slot(2, false); // Right Start (slot 6)
    cfg.panel.corner_radius = 10;
    cfg.panel.opacity = 210;
    cfg.panel.dock_anchor = DockAnchor::RightOfLeftIsland;
    cfg.taskbar.horizontal_arrange = false;
    cfg.taskbar.format.memory_display = MemoryDisplay::MemoryUsed;
    cfg.taskbar.format.unit_byte = false;
    cfg.taskbar.format.speed_unit = SpeedUnit::KBps;
    cfg.taskbar.format.speed_short_mode = true;
    cfg.taskbar.format.separate_value_unit_with_space = true;
    cfg.taskbar.format.hide_unit = false;
    cfg.taskbar.format.hide_percent = false;
    cfg.taskbar.value_right_align = true;
    cfg.taskbar.show_tool_tip = true;
    cfg.taskbar.show_status_bar = true;
    cfg.taskbar.cm_graph_type = true;
    cfg.taskbar.show_graph_dashed_box = true;
    cfg.taskbar.show_netspeed_figure = true;
    cfg.taskbar.netspeed_figure_max_value = 256;
    cfg.taskbar.netspeed_figure_max_value_unit = 1;
    cfg.taskbar.item_space = 8;
    cfg.taskbar.vertical_margin = 2;
    cfg.taskbar.digits_number = 4;
    cfg.taskbar.double_click_action = DoubleClickAction::SpecificApp;
    cfg.taskbar.double_click_exe = r"C:\Windows\System32\perfmon.exe".into();

    cfg.main_wnd.hide_main_window = false;
    cfg.main_wnd.show_more_info = true;
    cfg.main_wnd.transparency = 86;
    cfg.main_wnd.always_on_top = true;
    cfg.main_wnd.lock_window_pos = true;
    cfg.main_wnd.mouse_penetrate = false;
    cfg.main_wnd.hide_main_wnd_when_fullscreen = true;
    cfg.main_wnd.allow_out_of_border = true;
    cfg.main_wnd.swap_up_down = true;
    cfg.main_wnd.show_tool_tip = true;
    cfg.main_wnd.notify_icon_auto_adapt = false;
    cfg.main_wnd.double_click_action = DoubleClickAction::SpecificApp;
    cfg.main_wnd.double_click_exe = r"C:\Windows\System32\cmd.exe".into();

    // Built-in providers (all 4, exercising unified weekly/monthly + Auto/Manual credentials)
    for i in 0..4 {
        cfg.providers.sources[i].enabled = true;
        cfg.providers.sources[i].show_icon = true;
        cfg.providers.sources[i].refresh_seconds = 60 + (i as u32) * 30;
        cfg.providers.options[i].style = (i as u8) % 5;
        cfg.providers.options[i].hide_monthly = i == 1;
        cfg.providers.options[i].align_columns = true;
        cfg.providers.options[i].tabular_digits = true;
        cfg.providers.options[i].dim_secondary = true;
    }
    cfg.providers.sources[1].credential_mode = CredentialMode::Manual;
    cfg.providers.sources[1].credentials_path = r"C:\Users\Demo\.codex\auth.json".into();
    cfg.general.selected_drives = vec!["C:".into(), "D:".into()];
    cfg.general.drive_space_display = DriveSpaceDisplay::Percentage;
    cfg.main_wnd.window_layer = WindowLayer::Desktop;
    cfg.main_wnd.always_on_top = false;
    cfg.panel.window_layer = WindowLayer::Desktop;

    // System & Alerts
    cfg.general.show_all_interface = true;
    cfg.general.monitor_time_span_ms = 500;
    cfg.general.cpu_method = CpuMethod::CpuTime;
    cfg.general.hard_disk_name = "0 C:".into();
    let mut hw = HardwareItems(0);
    hw.set_enabled(HardwareItems::CPU, true);
    hw.set_enabled(HardwareItems::GPU, true);
    hw.set_enabled(HardwareItems::HDD, true);
    hw.set_enabled(HardwareItems::MAINBOARD, true);
    cfg.general.hardware_monitor_item = hw.0;
    cfg.general.show_notify_icon = true;
    cfg.general.auto_run = true;
    cfg.general.auto_run_by_task_scheduler = true;
    cfg.alerts.notify_interval_secs = 90;
    cfg.alerts.traffic_tip_enable = true;
    cfg.alerts.traffic_tip_value = 5;
    cfg.alerts.traffic_tip_unit = TrafficTipUnit::Gb;
    cfg.alerts.memory_usage_tip.enable = true;
    cfg.alerts.memory_usage_tip.tip_value = 88;
    cfg.alerts.cpu_temp_tip.enable = true;
    cfg.alerts.cpu_temp_tip.tip_value = 85;
    cfg.alerts.gpu_temp_tip.enable = true;
    cfg.alerts.gpu_temp_tip.tip_value = 82;
    cfg.alerts.hdd_temp_tip.enable = true;
    cfg.alerts.hdd_temp_tip.tip_value = 55;
    cfg.alerts.mainboard_temp_tip.enable = true;
    cfg.alerts.mainboard_temp_tip.tip_value = 70;

    // TOML persistence check
    let cfg_path = dir.join("config.toml");
    cfg.save_atomic(&cfg_path).unwrap();
    let loaded = AppConfig::load_or_default(&cfg_path).unwrap();
    assert_eq!(loaded, cfg, "full mutated AppConfig must round-trip losslessly");

    // Construct SettingsState and render EVERY tab in Dark/Light and Acrylic/Mica/Plain
    let items: Vec<SettingsItemEntry> = DisplayItem::ALL
        .iter()
        .enumerate()
        .map(|(i, bi)| SettingsItemEntry {
            order_idx: i,
            builtin: Some(*bi),
            plugin_id: None,
            title: bi.display_name().to_string(),
            enabled: loaded.display_item_set().contains(*bi),
            label: loaded.taskbar_label(*bi),
        })
        .collect();
    let mut st = SettingsState {
        hwnd: HWND::default(),
        dpi: 96,
        config_dir: dir.clone(),
        base_look: LookConfig::default(),
        saved_cfg: loaded.clone(),
        draft: loaded.clone(),
        active_tab: 0,
        status_text: format!("Saved · {}", loaded.panel.slot_label()),
        live_snap: sample_snapshot(),
        provider_statuses: Vec::new(),
        provider_cells: sample_provider_extras(),
        networks: vec![
            "Auto Select".into(),
            "Select All".into(),
            "Intel(R) Wi-Fi 6E AX211 160MHz".into(),
        ],
        cpu_sensors: vec![
            "Average Temperature".into(),
            "Core Average".into(),
            "CPU Package".into(),
            "Core Max".into(),
            "CPU Core #1".into(),
        ],
        disks: vec![
            "_Total".into(),
            "0 C: D:".into(),
            "NVMe Micron MTFDKCD512TFK".into(),
        ],
        sensor_backend: "LibreHardwareMonitor 0.9.4 + Storage WMI".into(),
        skins: vec!["(Built-in Card)".into()],
        item_entries: items,
        selected_item: 0,
        custom_label_buf: "↑:".into(),
        dlls: Vec::new(),
        extensions: Vec::new(),
        plugin_sel: PluginSelection::Builtin(0),
        prov_labels_buf: String::new(),
        portable_json_buf: "{}".into(),
        ui: UiState::default(),
    };

    let tab_names = ["appearance", "hud_dock", "floating", "plugins", "system"];
    let mut surf = LayeredSurface::new(764, 660).unwrap();

    for (theme_tag, theme) in [("dark", ThemeMode::Dark), ("light", ThemeMode::Light)] {
        st.draft.appearance.theme = theme;
        for (tab, tname) in tab_names.iter().enumerate() {
            st.active_tab = tab;
            st.ui.scroll_y = 0.0;
            let (act, _) = render_settings_frame(&mut st, &mut surf, FrameInput::default());
            assert_eq!(act, DeferredAction::None);
            let filled = surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count();
            assert!(
                filled > 250_000,
                "settings tab={tname} theme={theme_tag} under-rendered: {filled}"
            );
            maybe_dump_bmp(&format!("settings_{tab}_{tname}_{theme_tag}"), &surf);
        }
    }

    // Also render each built-in provider in Plugins tab (0..4), Free-Flow HUD mode, and Light+Mica + hovered Auto-adapt!
    st.draft.appearance.theme = ThemeMode::Dark;
    st.active_tab = 3;
    for p_idx in 0..4 {
        st.plugin_sel = PluginSelection::Builtin(p_idx);
        let _ = render_settings_frame(&mut st, &mut surf, FrameInput::default());
        maybe_dump_bmp(&format!("settings_3_plugins_{p_idx}_dark"), &surf);
    }
    st.active_tab = 1;
    st.draft.panel.placement_mode = PanelPlacementMode::FreeFlow;
    st.draft.panel.slot = 0;
    st.draft.panel.free_x = 120;
    st.draft.panel.free_y = 140;
    let _ = render_settings_frame(&mut st, &mut surf, FrameInput::default());
    maybe_dump_bmp("settings_1_hud_freeflow_dark", &surf);

    // Verify Light + Mica and hovered inline toggle render cleanly with high contrast
    st.active_tab = 0;
    st.draft.appearance.theme = ThemeMode::Light;
    st.draft.appearance.material = WindowMaterial::Mica;
    st.ui.mouse_x = 670.0;
    st.ui.mouse_y = 395.0; // hover Auto-adapt inline toggle
    let _ = render_settings_frame(&mut st, &mut surf, FrameInput::default());
    maybe_dump_bmp("settings_0_appearance_light_mica_hover", &surf);
    st.ui.mouse_x = -1000.0;
    st.ui.mouse_y = -1000.0;

    st.draft.appearance.theme = ThemeMode::Dark;
    for (m_tag, mat) in [
        ("acrylic", WindowMaterial::Acrylic),
        ("mica", WindowMaterial::Mica),
        ("plain", WindowMaterial::Plain),
    ] {
        st.draft.appearance.material = mat;
        let _ = render_settings_frame(&mut st, &mut surf, FrameInput::default());
        maybe_dump_bmp(&format!("settings_0_appearance_{m_tag}"), &surf);
    }

    // Real HWND open + close sanity
    let plugins = PluginManager::from_app_config(&dir, &loaded, None, None);
    let hwnd = open_or_focus_settings(&dir, &loaded, &LookConfig::default(), &plugins, &[]);
    assert!(!hwnd.0.is_null());
    close_all_dialogs();
    shutdown_d2d();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn traffic_history_crash_regression_stress_e2e() {
    let history = sample_history();
    let mut cfg = AppConfig::default();
    let look = LookConfig::default();

    // Open real Traffic History window and hammer rapid metrics updates (repro of original crash)
    open_or_focus_history(&history, &cfg, &look);
    let mut live_h = history.clone();
    for tick in 0..60 {
        let _ = live_h.add_today_traffic_bytes(
            (tick as u64) * 1024 * 64,
            (tick as u64) * 1024 * 256,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 28).unwrap(),
        );
        update_history_window(&live_h);
    }
    // Re-focus while already open must not panic or double-borrow
    open_or_focus_history(&history, &cfg, &look);
    close_all_dialogs();

    // Direct offscreen render of all 3 view modes (Split / List / Calendar), all 5 periods, Dark & Light
    let mut st = HistoryState {
        hwnd: HWND::default(),
        dpi: 96,
        dark: true,
        appearance: cfg.appearance.clone(),
        adapter_label: "Wi-Fi 6E AX211".into(),
        mode: HistoryMode::Split,
        view_type: HistoryTrafficViewType::Day,
        use_log_scale: true,
        sunday_first: true,
        cal_year: 2026,
        cal_month: 12,
        history_cache: history,
        hovered_day: None,
        ui: UiState::default(),
    };
    let mut surf = LayeredSurface::new(760, 540).unwrap();

    for (m_tag, mode) in [
        ("split", HistoryMode::Split),
        ("list", HistoryMode::List),
        ("calendar", HistoryMode::Calendar),
    ] {
        st.mode = mode;
        for vt in [
            HistoryTrafficViewType::Day,
            HistoryTrafficViewType::Week,
            HistoryTrafficViewType::Month,
            HistoryTrafficViewType::Quarter,
            HistoryTrafficViewType::Year,
        ] {
            st.view_type = vt;
            let want_close = render_history_frame(&mut st, &mut surf, FrameInput::default());
            assert!(!want_close);
            let filled = surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count();
            assert!(filled > 250_000, "history mode={m_tag} vt={vt:?} pixels={filled}");
        }
        st.view_type = HistoryTrafficViewType::Day;
        let _ = render_history_frame(&mut st, &mut surf, FrameInput::default());
        maybe_dump_bmp(&format!("history_{m_tag}_dark"), &surf);
    }

    // Light mode calendar capture
    cfg.appearance.theme = ThemeMode::Light;
    st.dark = false;
    st.mode = HistoryMode::Split;
    let _ = render_history_frame(&mut st, &mut surf, FrameInput::default());
    maybe_dump_bmp("history_split_light", &surf);

    shutdown_d2d();
}

#[test]
fn connection_details_renders_multi_adapter_cleanly() {
    let details = vec![
        AdapterConnectionDetail {
            info: AdapterInfo {
                name: "{WIFI-GUID}".into(),
                description: "Intel(R) Wi-Fi 6E AX211 160MHz".into(),
                friendly_name: "Wi-Fi".into(),
                ipv4_addresses: vec!["192.168.1.42".into()],
                ipv6_addresses: vec!["fe80::211:aff:fe42:1".into()],
                mac_address: "AA-BB-CC-DD-EE-FF".into(),
                link_speed_bps: 1_201_000_000,
                is_up: true,
                is_hardware: true,
                is_loopback: false,
                bytes_sent_total: 12 * 1024 * 1024 * 1024,
                bytes_recv_total: 84 * 1024 * 1024 * 1024,
            },
            luid: 1,
            interface_type: 71,
            gateways: vec!["192.168.1.1".into()],
            up_speed_bps: 245 * 1024,
            down_speed_bps: 8_400 * 1024,
            bytes_sent_session: 420 * 1024 * 1024,
            bytes_recv_session: 2_310 * 1024 * 1024,
            uptime_secs: 9384,
        },
        AdapterConnectionDetail {
            info: AdapterInfo {
                name: "{ETH-GUID}".into(),
                description: "Realtek PCIe 2.5GbE Family Controller".into(),
                friendly_name: "Ethernet".into(),
                is_up: false,
                is_hardware: true,
                ..AdapterInfo::default()
            },
            luid: 2,
            interface_type: 6,
            gateways: Vec::new(),
            up_speed_bps: 0,
            down_speed_bps: 0,
            bytes_sent_session: 0,
            bytes_recv_session: 0,
            uptime_secs: 9384,
        },
    ];

    let cfg = AppConfig::default();
    let look = LookConfig::default();
    open_or_focus_connection_details(&details, &cfg, &look);
    update_connection_details(&details);
    close_all_dialogs();

    let mut st = ConnDetailsState {
        hwnd: HWND::default(),
        dpi: 96,
        dark: true,
        appearance: cfg.appearance,
        details,
        selected_idx: 0,
        copied_notice: 0,
        ui: UiState::default(),
    };
    let mut surf = LayeredSurface::new(560, 480).unwrap();
    let (want_close, copied) = render_connection_frame(&mut st, &mut surf, FrameInput::default());
    assert!(!want_close);
    assert!(copied.is_none());
    let filled = surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count();
    assert!(filled > 150_000);
    maybe_dump_bmp("connection_details_dark", &surf);

    shutdown_d2d();
}

#[test]
fn live_binary_cli_slots_and_clean_exit_with_settings() {
    let dir = unique_temp_dir("live_slots");
    let mut cfg = AppConfig::default();
    cfg.general.monitor_time_span_ms = 250;
    cfg.general.show_notify_icon = false;
    cfg.main_wnd.hide_main_window = true;
    cfg.taskbar.show_taskbar_wnd = false;
    cfg.save_atomic(&dir.join("config.toml")).unwrap();

    let mut child = Command::new(exe_path())
        .args(["--config-dir", dir.to_str().unwrap(), "--settings", "--left-start"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn live binary");

    std::thread::sleep(Duration::from_millis(900));

    // Switch across all 6 Dock slots + standalone via live CLI IPC
    for (flag, expected_slot) in [
        ("--left-end", 4u8),
        ("--center-start", 5u8),
        ("--center-end", 2u8),
        ("--right-start", 6u8),
        ("--right-end", 3u8),
        ("--standalone", 0u8),
        ("--left-start", 1u8),
    ] {
        let out = Command::new(exe_path())
            .args(["--config-dir", dir.to_str().unwrap(), flag])
            .output()
            .expect("slot cli");
        assert!(out.status.success(), "flag {flag} failed");
        std::thread::sleep(Duration::from_millis(160));
        let loaded = AppConfig::load_or_default(&dir.join("config.toml")).unwrap();
        assert_eq!(loaded.panel.slot, expected_slot, "flag {flag} did not persist slot");
    }

    // Clean exit with Settings still open must exit 0 (COM teardown regression)
    let quit = Command::new(exe_path())
        .args(["--config-dir", dir.to_str().unwrap(), "--quit"])
        .output()
        .expect("quit cli");
    assert!(quit.status.success());

    let deadline = Instant::now() + Duration::from_secs(6);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let status = status.expect("process exited after --quit");
    assert!(status.success(), "expected exit 0, got {:?}", status.code());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn network_selection_modes_and_history_reconciliation_e2e() {
    use tm_metrics::{AdapterSelectionMode, MetricsConfig, NetworkTracker, RawAdapterSnapshot};

    // 1. MetricsConfig keeps SelectAll active even when show_all_interface = true
    let mut cfg = AppConfig::default();
    cfg.connection.select_all = true;
    cfg.connection.auto_select = false;
    cfg.connection.connection_name = "Intel(R) Wi-Fi 6 AX201 160MHz".into();
    cfg.general.show_all_interface = true;
    let mc = MetricsConfig::from_app_config(&cfg);
    assert_eq!(mc.selection_mode, AdapterSelectionMode::SelectAll);

    // 2. End-to-end daily volume accounting: NetworkTracker -> HistoryTrafficFile -> frame & tooltip
    let mk = |luid: u64, desc: &str, alias: &str, hw: bool, flt: bool, rx: u64, tx: u64| {
        RawAdapterSnapshot {
            luid,
            index: luid as u32,
            name: format!("{{GUID-{luid}}}"),
            description: desc.into(),
            friendly_name: alias.into(),
            ipv4_addresses: vec!["192.168.0.119".into()],
            ipv6_addresses: Vec::new(),
            gateways: if hw { vec!["192.168.0.1".into()] } else { Vec::new() },
            mac_address: format!("AA:BB:CC:DD:EE:{luid:02X}"),
            link_speed_bps: 1_000_000_000,
            interface_type: 71,
            is_up: true,
            is_hardware: hw,
            is_loopback: false,
            is_filter: flt,
            bytes_recv_total: rx,
            bytes_sent_total: tx,
        }
    };

    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
    let mut hist = HistoryTrafficFile::new(today);
    let mut tracker = NetworkTracker::new();

    // Baseline poll with physical Wi-Fi + QoS filter + WSL virtual switch
    let _ = tracker.update(
        &[
            mk(9, "Intel(R) Wi-Fi 6 AX201 160MHz", "Wi-Fi", true, false, 1_000_000, 500_000),
            mk(35, "Intel(R) Wi-Fi 6 AX201 160MHz-QoS-0000", "Wi-Fi-QoS", false, true, 1_000_000, 500_000),
            mk(54, "Hyper-V Virtual Ethernet Adapter #2", "vEthernet (WSL)", false, false, 100_000, 900_000),
        ],
        &mc.selection_mode,
        true,
        1000,
    );

    // Second poll: +2 MiB down, +512 KiB up on Wi-Fi (mirrored on QoS filter and forwarded on WSL vEthernet)
    let sample = tracker.update(
        &[
            mk(9, "Intel(R) Wi-Fi 6 AX201 160MHz", "Wi-Fi", true, false, 1_000_000 + 2 * 1024 * 1024, 500_000 + 512 * 1024),
            mk(35, "Intel(R) Wi-Fi 6 AX201 160MHz-QoS-0000", "Wi-Fi-QoS", false, true, 1_000_000 + 2 * 1024 * 1024, 500_000 + 512 * 1024),
            mk(54, "Hyper-V Virtual Ethernet Adapter #2", "vEthernet (WSL)", false, false, 100_000, 900_000 + 2 * 1024 * 1024),
        ],
        &mc.selection_mode,
        true,
        1000,
    );
    assert_eq!(sample.delta_down_bytes, 2 * 1024 * 1024);
    assert_eq!(sample.delta_up_bytes, 512 * 1024);

    hist.add_today_traffic_bytes(sample.delta_up_bytes, sample.delta_down_bytes, today);
    assert_eq!(hist.today_traffic().up_kb, 512);
    assert_eq!(hist.today_traffic().down_kb, 2048);

    let mut snap = sample_snapshot();
    snap.active_adapter_name = sample.active_adapter_name;
    snap.today_up_bytes = hist.today_up_bytes();
    snap.today_down_bytes = hist.today_down_bytes();
    let tip = build_rich_tooltip(&cfg, &snap, &[]);
    assert!(tip.contains("Adapter: All (1) | Today 2.50 MB"), "tip={tip}");
}

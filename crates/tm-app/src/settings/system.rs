//! Tab 3: System — Network Adapter, Hardware & Temperature Sensors, Storage Drives,
//! Threshold Notifications, and Startup & Configuration.

use super::hud_dock::draw_drive_picker_row;
use super::{
    DD_SYS_CPU_SENSOR, DD_SYS_HDD, DD_SYS_NET, DeferredAction, SettingsState,
    refresh_networks_from_os, resolve_selected_network_dropdown_idx, sync_items_to_draft,
};
use crate::fluent_ui::{BtnVariant, FluentUi, RectF};
use tm_config::SensorBackend;
use tm_core::{CpuMethod, DisplayItem, HardwareItems, TrafficTipUnit};

pub(super) fn draw_tab_system(
    ui: &mut FluentUi<'_>,
    st: &mut SettingsState,
    vp: RectF,
    pad: f32,
    action: &mut DeferredAction,
) -> f32 {
    let cw = vp.w - pad * 2.0;
    let mut y = vp.y + 14.0 - ui.ui.scroll_y;
    let start_y = y;
    let ix = pad + 14.0;
    let iw = cw - 28.0;

    // ---- Group 1: Network & Polling ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Network & Sampling",
        "Adapter selection and polling cadence",
    );
    let g1_h = 2.0 * 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, g1_h));
    let mut ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 340.0,
        "Network Connection",
        "Monitored adapter (Auto, All, or specific NIC)",
    );
    if ui.inline_toggle(
        RectF::new(ix + iw - 332.0, ry + 3.0, 108.0, 28.0),
        "Show All",
        st.draft.general.show_all_interface,
    ) {
        st.draft.general.show_all_interface = !st.draft.general.show_all_interface;
        refresh_networks_from_os(st);
    }
    let net_sel = resolve_selected_network_dropdown_idx(st);
    if let Some(idx) = ui.dropdown(
        DD_SYS_NET,
        RectF::new(ix + iw - 216.0, ry + 3.0, 216.0, 28.0),
        &st.networks,
        net_sel,
    ) {
        st.draft.connection.auto_select = idx == 0;
        st.draft.connection.select_all = idx == 1;
        if idx >= 2 {
            st.draft.connection.connection_name = st.networks[idx].clone();
        }
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 336.0,
        "Polling & CPU Sampling",
        "Refresh interval and kernel CPU usage counter source",
    );
    if let Some(ms) = ui.stepper(
        RectF::new(ix + iw - 328.0, ry + 3.0, 118.0, 28.0),
        st.draft.general.monitor_time_span_ms as i32,
        100,
        200,
        30_000,
        "ms",
    ) {
        st.draft.general.monitor_time_span_ms = ms as u32;
    }
    if ui.button(
        RectF::new(ix + iw - 204.0, ry + 3.0, 52.0, 28.0),
        "Reset",
        BtnVariant::Ghost,
    ) {
        st.draft.general.monitor_time_span_ms = 1000;
    }
    if let Some(m) = ui.segmented(
        RectF::new(ix + iw - 146.0, ry + 3.0, 146.0, 28.0),
        &["PDH", "CPU Time"],
        if st.draft.general.cpu_method == CpuMethod::Pdh {
            0
        } else {
            1
        },
    ) {
        st.draft.general.cpu_method = if m == 0 {
            CpuMethod::Pdh
        } else {
            CpuMethod::CpuTime
        };
    }
    y += g1_h + 16.0;

    // ---- Group 2: Hardware Sensors & Storage Drives ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Hardware Sensors & Storage",
        "Thermals, I/O disk, and volume capacity",
    );
    let g2_h = 4.0 * 46.0 + 78.0 + 16.0;
    ui.section_card(RectF::new(pad, y, cw, g2_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 270.0,
        "Hardware Temperature Probes",
        "Enable CPU, GPU, HDD, and Mainboard thermal sensors",
    );
    let mut hw = st.draft.hardware_items();
    let probes = [
        ("CPU", HardwareItems::CPU, DisplayItem::CpuTemp),
        ("GPU", HardwareItems::GPU, DisplayItem::GpuTemp),
        ("HDD", HardwareItems::HDD, DisplayItem::HddTemp),
        ("MBD", HardwareItems::MAINBOARD, DisplayItem::MainBoardTemp),
    ];
    let pw_chip = 60.0;
    for (idx, (lbl, bit, temp_item)) in probes.iter().enumerate() {
        let pr = RectF::new(
            ix + iw - 258.0 + idx as f32 * (pw_chip + 6.0),
            ry + 3.0,
            pw_chip,
            28.0,
        );
        let active = hw.is_enabled(*bit);
        if ui.chip(pr, lbl, active) {
            let next_en = !active;
            hw.set_enabled(*bit, next_en);
            st.draft.general.hardware_monitor_item = hw.0;
            if !next_en {
                for entry in &mut st.item_entries {
                    if entry.builtin == Some(*temp_item) {
                        entry.enabled = false;
                    }
                }
                sync_items_to_draft(st);
            }
        }
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    let backend_sub = if st.sensor_backend.is_empty() {
        "Auto uses LibreHardwareMonitor bridge merged with native OS/vendor probes".to_string()
    } else {
        format!(
            "Active: {} · {} CPU sensors",
            st.sensor_backend,
            st.cpu_sensors.len().saturating_sub(1)
        )
    };
    ui.row_label(ix, ry, iw - 228.0, "Sensor Backend", &backend_sub);
    let backend_idx = match st.draft.general.sensor_backend {
        SensorBackend::Auto => 0,
        SensorBackend::LibreHardwareMonitor => 1,
        SensorBackend::Native => 2,
    };
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 220.0, ry + 3.0, 220.0, 28.0),
        &["Auto", "LHM", "Native"],
        backend_idx,
    ) {
        st.draft.general.sensor_backend = match i {
            1 => SensorBackend::LibreHardwareMonitor,
            2 => SensorBackend::Native,
            _ => SensorBackend::Auto,
        };
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    let cpu_hw_on = st.draft.hardware_items().is_enabled(HardwareItems::CPU);
    let cpu_sub = if cpu_hw_on {
        "Average, package, max, or individual CPU core sensor"
    } else {
        "Enable CPU probe above to read core/package temperatures"
    };
    ui.row_label(ix, ry, iw - 236.0, "CPU Temperature Sensor", cpu_sub);
    let cpu_sel = st
        .cpu_sensors
        .iter()
        .position(|s| s.eq_ignore_ascii_case(st.draft.general.cpu_core_name.trim()))
        .unwrap_or(0);
    if let Some(idx) = ui.dropdown(
        DD_SYS_CPU_SENSOR,
        RectF::new(ix + iw - 228.0, ry + 3.0, 228.0, 28.0),
        &st.cpu_sensors,
        cpu_sel,
    ) {
        st.draft.general.cpu_core_name = st.cpu_sensors[idx].clone();
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 236.0,
        "Hard Disk (I/O & Temp)",
        "Target physical disk for busy % and NVMe/SATA temperature",
    );
    let disk_sel = st
        .disks
        .iter()
        .position(|d| d.eq_ignore_ascii_case(st.draft.general.hard_disk_name.trim()))
        .unwrap_or(0);
    if let Some(idx) = ui.dropdown(
        DD_SYS_HDD,
        RectF::new(ix + iw - 228.0, ry + 3.0, 228.0, 28.0),
        &st.disks,
        disk_sel,
    ) {
        st.draft.general.hard_disk_name = st.disks[idx].clone();
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    draw_drive_picker_row(ui, st, ix, ry, iw);
    y += g2_h + 16.0;

    // ---- Group 3: Threshold Alerts ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Threshold Notifications",
        "Tray balloon alerts when limits are exceeded",
    );
    let g3_h = 34.0 + 34.0 + 68.0 + 18.0;
    ui.section_card(RectF::new(pad, y, cw, g3_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 124.0,
        "Alert Cooldown",
        "Minimum time between repeated notifications",
    );
    if let Some(cd) = ui.stepper(
        RectF::new(ix + iw - 116.0, ry + 3.0, 116.0, 26.0),
        st.draft.alerts.notify_interval_secs as i32,
        15,
        5,
        3600,
        "s",
    ) {
        st.draft.alerts.notify_interval_secs = cd as u64;
    }
    ry += 40.0;
    ui.divider(ix, ry - 5.0, iw);

    let half = (iw - 14.0) * 0.5;
    if ui.inline_toggle(
        RectF::new(ix, ry, 134.0, 26.0),
        "Today Traffic",
        st.draft.alerts.traffic_tip_enable,
    ) {
        st.draft.alerts.traffic_tip_enable = !st.draft.alerts.traffic_tip_enable;
    }
    if let Some(v) = ui.stepper(
        RectF::new(ix + 138.0, ry, 92.0, 26.0),
        st.draft.alerts.traffic_tip_value,
        50,
        1,
        100_000,
        "",
    ) {
        st.draft.alerts.traffic_tip_value = v;
    }
    if let Some(u) = ui.segmented(
        RectF::new(ix + 236.0, ry, 74.0, 26.0),
        &["MB", "GB"],
        usize::from(st.draft.alerts.traffic_tip_unit == TrafficTipUnit::Gb),
    ) {
        st.draft.alerts.traffic_tip_unit = if u == 1 {
            TrafficTipUnit::Gb
        } else {
            TrafficTipUnit::Mb
        };
    }
    let rx = ix + half + 14.0;
    if ui.inline_toggle(
        RectF::new(rx, ry, half - 108.0, 26.0),
        "Memory Usage",
        st.draft.alerts.memory_usage_tip.enable,
    ) {
        st.draft.alerts.memory_usage_tip.enable = !st.draft.alerts.memory_usage_tip.enable;
    }
    if let Some(v) = ui.stepper(
        RectF::new(rx + half - 102.0, ry, 102.0, 26.0),
        st.draft.alerts.memory_usage_tip.tip_value,
        5,
        10,
        99,
        "%",
    ) {
        st.draft.alerts.memory_usage_tip.tip_value = v;
    }
    ry += 34.0;

    let temp_alerts: [(&str, bool, i32, u8); 4] = [
        (
            "CPU Temp",
            st.draft.alerts.cpu_temp_tip.enable,
            st.draft.alerts.cpu_temp_tip.tip_value,
            0,
        ),
        (
            "GPU Temp",
            st.draft.alerts.gpu_temp_tip.enable,
            st.draft.alerts.gpu_temp_tip.tip_value,
            1,
        ),
        (
            "HDD Temp",
            st.draft.alerts.hdd_temp_tip.enable,
            st.draft.alerts.hdd_temp_tip.tip_value,
            2,
        ),
        (
            "Mainboard Temp",
            st.draft.alerts.mainboard_temp_tip.enable,
            st.draft.alerts.mainboard_temp_tip.tip_value,
            3,
        ),
    ];
    for (idx, (lbl, en, thr, code)) in temp_alerts.iter().enumerate() {
        let ax = ix + if idx % 2 == 0 { 0.0 } else { half + 14.0 };
        let ay = ry + (idx / 2) as f32 * 32.0;
        if ui.inline_toggle(RectF::new(ax, ay, half - 108.0, 26.0), lbl, *en) {
            match *code {
                0 => st.draft.alerts.cpu_temp_tip.enable = !en,
                1 => st.draft.alerts.gpu_temp_tip.enable = !en,
                2 => st.draft.alerts.hdd_temp_tip.enable = !en,
                _ => st.draft.alerts.mainboard_temp_tip.enable = !en,
            }
        }
        if let Some(v) = ui.stepper(
            RectF::new(ax + half - 102.0, ay, 102.0, 26.0),
            *thr,
            5,
            30,
            120,
            "°C",
        ) {
            match *code {
                0 => st.draft.alerts.cpu_temp_tip.tip_value = v,
                1 => st.draft.alerts.gpu_temp_tip.tip_value = v,
                2 => st.draft.alerts.hdd_temp_tip.tip_value = v,
                _ => st.draft.alerts.mainboard_temp_tip.tip_value = v,
            }
        }
    }
    y += g3_h + 16.0;

    // ---- Group 4: Startup & Data ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Startup & Configuration",
        "Tray icon, sign-in launch, and migration",
    );
    let g4_h = 3.0 * 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, g4_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 360.0,
        "Tray & Windows Startup",
        "Notification tray icon and automatic sign-in launch",
    );
    if ui.inline_toggle(
        RectF::new(ix + iw - 350.0, ry + 3.0, 96.0, 28.0),
        "Tray",
        st.draft.general.show_notify_icon,
    ) {
        st.draft.general.show_notify_icon = !st.draft.general.show_notify_icon;
    }
    if ui.inline_toggle(
        RectF::new(ix + iw - 248.0, ry + 3.0, 108.0, 28.0),
        "Autorun",
        st.draft.general.auto_run,
    ) {
        st.draft.general.auto_run = !st.draft.general.auto_run;
    }
    if let Some(m) = ui.segmented(
        RectF::new(ix + iw - 134.0, ry + 3.0, 134.0, 28.0),
        &["HKCU", "Task"],
        usize::from(st.draft.general.auto_run_by_task_scheduler),
    ) {
        st.draft.general.auto_run_by_task_scheduler = m == 1;
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 170.0,
        "Tray Icon Theme",
        "Adapt system tray icon to Windows Light/Dark taskbar",
    );
    if ui.inline_toggle(
        RectF::new(ix + iw - 160.0, ry + 3.0, 160.0, 28.0),
        "Auto-Adapt Icon",
        st.draft.main_wnd.notify_icon_auto_adapt,
    ) {
        st.draft.main_wnd.notify_icon_auto_adapt = !st.draft.main_wnd.notify_icon_auto_adapt;
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 336.0,
        "Configuration & Migration",
        "Import legacy TrafficMonitor config.ini or inspect TOML",
    );
    if ui.button(
        RectF::new(ix + iw - 328.0, ry + 3.0, 192.0, 28.0),
        "Import Legacy config.ini",
        BtnVariant::Secondary,
    ) {
        *action = DeferredAction::ImportLegacy;
    }
    if ui.button(
        RectF::new(ix + iw - 128.0, ry + 3.0, 128.0, 28.0),
        "Open Config Dir",
        BtnVariant::Secondary,
    ) {
        *action = DeferredAction::OpenConfigFolder;
    }
    y += g4_h + 18.0;

    y - start_y + 8.0
}

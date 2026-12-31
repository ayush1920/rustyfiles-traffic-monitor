//! GTK 3 ABI shared by the standalone window and the external Xfce panel wrapper.
//! All widget access stays on GTK's main thread. Parents own child references.
#![allow(unsafe_op_in_unsafe_fn)]
use super::{Frame, PathBuf, Shared, mpsc};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{null, null_mut},
    time::Duration,
};
use tm_config::{AppConfig, PLATFORMS};
pub type Widget = *mut c_void;
type Str = *const c_char;
#[derive(Default)]
#[repr(C)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
#[repr(C)]
struct Rgba {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

#[link(name = "libgtk-3.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn gtk_init_check(argc: *mut i32, argv: *mut *mut *mut c_char) -> i32;
    fn gtk_main();
    fn gtk_main_quit();
    fn gtk_window_new(ty: i32) -> Widget;
    fn gtk_window_set_decorated(w: Widget, b: i32);
    fn gtk_window_set_keep_above(w: Widget, b: i32);
    fn gtk_window_set_keep_below(w: Widget, b: i32);
    fn gtk_window_stick(w: Widget);
    fn gtk_window_unstick(w: Widget);
    fn gtk_window_set_resizable(w: Widget, b: i32);
    fn gtk_window_set_title(w: Widget, title: Str);
    fn gtk_window_move(w: Widget, x: i32, y: i32);
    fn gtk_window_get_size(w: Widget, x: *mut i32, y: *mut i32);
    fn gtk_window_set_skip_taskbar_hint(w: Widget, b: i32);
    fn gtk_widget_get_style_context(w: Widget) -> Widget;
    fn gtk_style_context_get_color(c: Widget, state: i32, rgba: *mut Rgba);
    fn gtk_font_button_new_with_font(font: Str) -> Widget;
    fn gtk_font_button_get_font_name(w: Widget) -> Str;
    fn gtk_font_button_set_show_style(w: Widget, b: i32);
    fn gtk_widget_set_size_request(w: Widget, width: i32, height: i32);
    fn gtk_notebook_set_scrollable(w: Widget, b: i32);
    fn gtk_scrolled_window_new(h: Widget, v: Widget) -> Widget;
    fn gtk_widget_set_tooltip_text(w: Widget, text: Str);
    pub fn gtk_widget_show_all(w: Widget);
    fn gtk_widget_hide(w: Widget);
    fn gtk_widget_destroy(w: Widget);
    fn gtk_widget_get_visible(w: Widget) -> i32;
    pub fn gtk_container_add(w: Widget, c: Widget);
    fn gtk_container_set_border_width(w: Widget, n: u32);
    fn gtk_box_new(orientation: i32, space: i32) -> Widget;
    fn gtk_box_pack_start(w: Widget, child: Widget, expand: i32, fill: i32, padding: u32);
    fn gtk_button_new() -> Widget;
    fn gtk_button_set_relief(w: Widget, relief: i32);
    fn gtk_bin_get_child(w: Widget) -> Widget;
    fn gtk_label_new(t: Str) -> Widget;
    fn gtk_label_set_markup(w: Widget, t: Str);
    fn gtk_image_new_from_pixbuf(pix: Widget) -> Widget;
    fn gtk_dialog_new() -> Widget;
    fn gtk_dialog_add_button(w: Widget, text: Str, code: i32) -> Widget;
    fn gtk_dialog_run(w: Widget) -> i32;
    fn gtk_dialog_get_content_area(w: Widget) -> Widget;
    fn gtk_notebook_new() -> Widget;
    fn gtk_notebook_append_page(w: Widget, child: Widget, label: Widget) -> i32;
    fn gtk_check_button_new_with_label(t: Str) -> Widget;
    fn gtk_toggle_button_get_active(w: Widget) -> i32;
    fn gtk_toggle_button_set_active(w: Widget, b: i32);
    fn gtk_combo_box_text_new() -> Widget;
    fn gtk_combo_box_text_append_text(w: Widget, t: Str);
    fn gtk_combo_box_get_active(w: Widget) -> i32;
    fn gtk_combo_box_set_active(w: Widget, i: i32);
    fn gtk_entry_new() -> Widget;
    fn gtk_entry_set_text(w: Widget, s: Str);
    fn gtk_entry_get_text(w: Widget) -> Str;
}
#[link(name = "libgdk-3.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn gdk_display_get_default() -> Widget;
    fn gdk_display_get_n_monitors(d: Widget) -> i32;
    fn gdk_display_get_monitor(d: Widget, i: i32) -> Widget;
    fn gdk_monitor_get_workarea(m: Widget, r: *mut Rect);
}
#[link(
    name = "libgdk_pixbuf-2.0.so.0",
    kind = "dylib",
    modifiers = "+verbatim"
)]
unsafe extern "C" {
    fn gdk_pixbuf_new_from_bytes(
        b: Widget,
        cs: i32,
        a: i32,
        bits: i32,
        w: i32,
        h: i32,
        stride: i32,
    ) -> Widget;
}
#[link(name = "libgobject-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn g_signal_connect_data(
        w: Widget,
        signal: Str,
        cb: *const (),
        data: Widget,
        destroy: Widget,
        flags: i32,
    ) -> usize;
    fn g_object_unref(o: Widget);
}
#[link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_bytes_new(data: *const u8, size: usize) -> Widget;
    fn g_bytes_unref(b: Widget);
    pub fn g_timeout_add(ms: u32, cb: unsafe extern "C" fn(Widget) -> i32, data: Widget) -> u32;
    pub fn g_source_remove(id: u32) -> i32;
}
fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
unsafe fn pack(parent: Widget, child: Widget) {
    gtk_box_pack_start(parent, child, 0, 0, 0)
}
unsafe fn icon(name: &str, light: bool) -> Option<Widget> {
    let mut bytes = tm_engine::icons::raster(name, light, 14)?;
    for p in bytes.chunks_exact_mut(4) {
        p.swap(0, 2);
        let a = p[3] as u16;
        if a > 0 {
            for x in &mut p[..3] {
                *x = ((*x as u16 * 255) / a).min(255) as u8;
            }
        }
    }
    let data = g_bytes_new(bytes.as_ptr(), bytes.len());
    let pix = gdk_pixbuf_new_from_bytes(data, 0, 1, 8, 14, 14, 56);
    g_bytes_unref(data);
    if pix.is_null() {
        return None;
    }
    let w = gtk_image_new_from_pixbuf(pix);
    g_object_unref(pix);
    Some(w)
}
pub struct Display {
    pub button: Widget,
    previous: Option<(Frame, bool)>,
}
impl Display {
    /// # Safety
    /// Must run on a GTK main thread after initialization.
    pub unsafe fn new() -> Self {
        let button = gtk_button_new();
        gtk_button_set_relief(button, 2);
        gtk_container_add(button, gtk_label_new(c"TrafficMonitor".as_ptr()));
        Self {
            button,
            previous: None,
        }
    }
    /// # Safety
    /// The original button must be alive on the calling GTK thread.
    pub unsafe fn render(&mut self, frame: &Frame) {
        if frame.v != 1 || frame.rows.is_empty() {
            return;
        }
        let mut fg = Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
        gtk_style_context_get_color(gtk_widget_get_style_context(self.button), 0, &mut fg);
        let light = fg.r + fg.g + fg.b > 1.5;
        if self
            .previous
            .as_ref()
            .is_some_and(|(f, l)| f == frame && light == *l)
        {
            return;
        }
        if frame.tip.is_empty() {
            gtk_widget_set_tooltip_text(self.button, null());
        } else {
            gtk_widget_set_tooltip_text(self.button, c(&frame.tip).as_ptr());
        }
        if self.previous.as_ref().is_none_or(|(f, l)| {
            f.rows != frame.rows
                || f.font != frame.font
                || f.font_px != frame.font_px
                || light != *l
        }) {
            let rows = gtk_box_new(1, 0);
            let col_count = frame.rows.iter().map(Vec::len).max().unwrap_or(0);
            let col_has_icon: Vec<bool> = (0..col_count)
                .map(|j| {
                    frame
                        .rows
                        .iter()
                        .any(|r| r.get(j).is_some_and(|c| !c.icon.is_empty()))
                })
                .collect();
            for line in &frame.rows {
                let row = gtk_box_new(0, 6);
                for (j, cell) in line.iter().enumerate() {
                    let item = gtk_box_new(0, 3);
                    let column = gtk_box_new(0, 0);
                    gtk_widget_set_size_request(column, i32::from(cell.span.min(480)), -1);
                    gtk_box_pack_start(column, item, 0, 0, 0);
                    if col_has_icon.get(j).copied().unwrap_or(false) {
                        if let Some(w) = icon(&cell.icon, light) {
                            pack(item, w);
                        } else {
                            let spacer = gtk_box_new(0, 0);
                            gtk_widget_set_size_request(spacer, 14, 14);
                            pack(item, spacer);
                        }
                    }
                    let label = gtk_label_new(null());
                    let secondary = |s: &str| {
                        if cell.dim {
                            format!("<span alpha=\"75%\">{}</span>", escape(s))
                        } else {
                            escape(s)
                        }
                    };
                    let value = escape(&cell.value);
                    let value = if cell.fixed {
                        format!("<tt>{value:>4}</tt>")
                    } else if cell.align {
                        format!("{value:>4}")
                    } else {
                        value
                    };
                    let health_hex = |pct: u8| match pct {
                        61.. => "#38be83",
                        21.. => "#e5ad39",
                        _ => "#ee6265",
                    };
                    let usage_hex = |pct: u8| match pct {
                        85.. => "#ee6265",
                        65.. => "#e5ad39",
                        _ => "#6e95b8",
                    };
                    let bar = if (cell.style == 2 || cell.style == 5)
                        && let Some(p) = cell.pct
                    {
                        let slots = if cell.style == 5 { 4usize } else { 5usize };
                        let filled = ((usize::from(p) * slots + 50) / 100).min(slots);
                        let empty = slots.saturating_sub(filled);
                        let col = if cell.style == 5 {
                            usage_hex(p)
                        } else {
                            health_hex(p)
                        };
                        format!(
                            " <span foreground=\"{col}\">{}</span><span alpha=\"35%\">{}</span>",
                            "▰".repeat(filled),
                            "▱".repeat(empty)
                        )
                    } else {
                        String::new()
                    };
                    let timer = if cell.timer.is_empty() {
                        String::new()
                    } else if cell.style == 1 {
                        format!(" {}", secondary(&format!("· {}", cell.timer)))
                    } else {
                        format!(" {}", secondary(&cell.timer))
                    };
                    let mut text = format!("{} {value}{bar}{timer}", secondary(&cell.label))
                        .trim()
                        .to_owned();
                    match cell.style {
                        3 => {
                            let color = health_hex(cell.pct.unwrap_or(0));
                            text = format!("<span foreground=\"{color}\">●</span> {text}")
                        }
                        4 => text = format!("〔{text}〕"),
                        _ => {}
                    }
                    gtk_label_set_markup(
                        label,
                        c(&format!(
                            "<span font_family=\"{}\" size=\"{}\">{text}</span>",
                            escape(&frame.font).replace('"', "&quot;"),
                            frame.font_px.clamp(9, 18) as usize * 768
                        ))
                        .as_ptr(),
                    );
                    pack(item, label);
                    pack(row, column);
                }
                pack(rows, row);
            }
            gtk_widget_destroy(gtk_bin_get_child(self.button));
            gtk_container_add(self.button, rows);
            gtk_widget_show_all(rows);
        }
        self.previous = Some((frame.clone(), light));
    }
}
unsafe fn entry(page: Widget, label: &str, s: &str) -> Widget {
    let row = gtk_box_new(0, 10);
    pack(row, gtk_label_new(c(label).as_ptr()));
    let w = gtk_entry_new();
    gtk_entry_set_text(w, c(s).as_ptr());
    gtk_box_pack_start(row, w, 1, 1, 0);
    pack(page, row);
    w
}
unsafe fn value(w: Widget) -> String {
    CStr::from_ptr(gtk_entry_get_text(w))
        .to_string_lossy()
        .trim()
        .to_owned()
}
unsafe fn combo(page: Widget, labels: &[&str], index: usize) -> Widget {
    let w = gtk_combo_box_text_new();
    for s in labels {
        gtk_combo_box_text_append_text(w, c(s).as_ptr());
    }
    gtk_combo_box_set_active(w, index as i32);
    pack(page, w);
    w
}
unsafe fn tab(book: Widget, title: &str) -> Widget {
    let p = gtk_box_new(1, 5);
    gtk_container_set_border_width(p, 12);
    gtk_notebook_append_page(book, p, gtk_label_new(c(title).as_ptr()));
    p
}
unsafe fn check(row: Widget, title: &str, b: bool) -> Widget {
    let w = gtk_check_button_new_with_label(c(title).as_ptr());
    gtk_toggle_button_set_active(w, b.into());
    gtk_box_pack_start(row, w, 1, 1, 0);
    w
}
unsafe fn settings(
    state: &Shared,
    mut cfg: AppConfig,
    path: &std::path::Path,
    tx: &mpsc::Sender<String>,
) {
    let w = gtk_dialog_new();
    gtk_window_set_title(w, c"TrafficMonitor settings".as_ptr());
    let book = gtk_notebook_new();
    gtk_container_add(gtk_dialog_get_content_area(w), book);
    let main = tab(book, "Display");
    let edges = ["auto", "top", "bottom", "left", "right"];
    let alignment = ["left", "center", "right"];
    let edge = combo(
        main,
        &edges,
        edges.iter().position(|s| *s == cfg.panel.edge).unwrap_or(0),
    );
    let align = combo(
        main,
        &alignment,
        alignment
            .iter()
            .position(|s| *s == cfg.panel.alignment)
            .unwrap_or(0),
    );
    let display = entry(main, "Monitor (from 0)", &cfg.panel.monitor.to_string());
    let interval = entry(
        main,
        "Sample interval (ms)",
        &cfg.general.monitor_time_span_ms.to_string(),
    );
    let horizontal = check(main, "Single row", cfg.taskbar.horizontal_arrange);
    let show_bars = check(main, "Resource usage bars", cfg.taskbar.show_status_bar);
    let show_tip = check(main, "Hover tooltip", cfg.taskbar.show_tool_tip);
    pack(main, gtk_label_new(c"Theme".as_ptr()));
    let theme_combo = combo(
        main,
        &["Auto", "Dark", "Light"],
        match cfg.appearance.theme {
            tm_config::ThemeMode::Auto => 0,
            tm_config::ThemeMode::Dark => 1,
            tm_config::ThemeMode::Light => 2,
        },
    );
    pack(main, gtk_label_new(c"Window layer".as_ptr()));
    let layer_combo = combo(
        main,
        &["Always on Top", "Normal", "Desktop (Pin behind apps)"],
        match cfg.panel.window_layer {
            tm_config::WindowLayer::AlwaysOnTop => 0,
            tm_config::WindowLayer::Normal => 1,
            tm_config::WindowLayer::Desktop => 2,
        },
    );
    let (mut devices, mut cpu_sensors, mut disk_list, sensor_backend, log) = {
        let st = state.lock().unwrap();
        (
            st.adapters.clone(),
            st.cpu_sensors.clone(),
            st.disks.clone(),
            st.sensor_backend.clone(),
            st.history.clone(),
        )
    };
    let conn = &cfg.connection;
    if !conn.connection_name.is_empty() && !devices.contains(&conn.connection_name) {
        devices.push(conn.connection_name.clone());
    }
    let mut labels = vec!["Automatic", "All connections"];
    labels.extend(devices.iter().map(String::as_str));
    let selected = if conn.select_all {
        1
    } else if conn.auto_select {
        0
    } else {
        labels
            .iter()
            .position(|s| *s == conn.connection_name)
            .unwrap_or(0)
    };
    pack(main, gtk_label_new(c"Network connection".as_ptr()));
    let network = combo(main, &labels, selected);
    pack(main, gtk_label_new(c"Panel font".as_ptr()));
    let font = gtk_font_button_new_with_font(
        c(&format!(
            "{} {}",
            cfg.taskbar.font.name, cfg.taskbar.font.size
        ))
        .as_ptr(),
    );
    gtk_font_button_set_show_style(font, 0);
    pack(main, font);
    pack(main, gtk_label_new(c"Speed units".as_ptr()));
    let units = combo(
        main,
        &["Automatic", "Kilo", "Mega"],
        cfg.taskbar.format.speed_unit.as_i32() as usize,
    );
    let bits = check(main, "Bits per second", !cfg.taskbar.format.unit_byte);
    let hide_unit = check(main, "Hide fixed unit", cfg.taskbar.format.hide_unit);
    let short = check(
        main,
        "Short speed format",
        cfg.taskbar.format.speed_short_mode,
    );
    let main = tab(book, "Items");
    let mut metrics = vec![];
    for (i, name) in [
        "Upload",
        "Download",
        "CPU",
        "Memory",
        "GPU",
        "CPU temperature",
        "GPU temperature",
        "Disk temperature",
        "Board temperature",
        "Disk usage",
        "Total speed",
        "CPU frequency",
        "Today’s traffic",
        "Drive space",
    ]
    .iter()
    .enumerate()
    {
        metrics.push(check(
            main,
            name,
            cfg.taskbar.display_item_mask & (1 << i) != 0,
        ));
    }
    let hw_tab = tab(book, "Hardware & Alerts");
    let backend_info = if sensor_backend.is_empty() {
        "Sensor backend: Linux sysfs (hwmon / thermal_zone) + NVML".to_string()
    } else {
        format!("Sensor backend: {sensor_backend}")
    };
    pack(hw_tab, gtk_label_new(c(&backend_info).as_ptr()));
    let hw = cfg.hardware_items();
    let hw_row1 = gtk_box_new(0, 8);
    pack(hw_tab, hw_row1);
    let hw_cpu = check(
        hw_row1,
        "CPU monitoring",
        hw.is_enabled(tm_core::HardwareItems::CPU),
    );
    let hw_gpu = check(
        hw_row1,
        "GPU monitoring",
        hw.is_enabled(tm_core::HardwareItems::GPU),
    );
    let hw_row2 = gtk_box_new(0, 8);
    pack(hw_tab, hw_row2);
    let hw_hdd = check(
        hw_row2,
        "Hard disk monitoring",
        hw.is_enabled(tm_core::HardwareItems::HDD),
    );
    let hw_mbd = check(
        hw_row2,
        "Mainboard monitoring",
        hw.is_enabled(tm_core::HardwareItems::MAINBOARD),
    );

    if cpu_sensors.is_empty() {
        cpu_sensors.push(tm_metrics::AVERAGE_TEMPERATURE_LABEL.to_string());
    }
    if !cfg.general.cpu_core_name.trim().is_empty()
        && !cpu_sensors
            .iter()
            .any(|s| s.eq_ignore_ascii_case(cfg.general.cpu_core_name.trim()))
    {
        cpu_sensors.push(cfg.general.cpu_core_name.trim().to_string());
    }
    let cpu_sensor_refs: Vec<&str> = cpu_sensors.iter().map(String::as_str).collect();
    let cpu_sensor_idx = cpu_sensors
        .iter()
        .position(|s| s.eq_ignore_ascii_case(cfg.general.cpu_core_name.trim()))
        .unwrap_or(0);
    pack(hw_tab, gtk_label_new(c"CPU temperature sensor".as_ptr()));
    let cpu_sensor_combo = combo(hw_tab, &cpu_sensor_refs, cpu_sensor_idx);

    let mut disk_labels: Vec<String> = vec!["All disks".to_string()];
    for d in disk_list.drain(..) {
        if !disk_labels.iter().any(|x| x.eq_ignore_ascii_case(&d)) {
            disk_labels.push(d);
        }
    }
    let hdd_pref = cfg.general.hard_disk_name.trim();
    if !hdd_pref.is_empty()
        && !hdd_pref.eq_ignore_ascii_case("_total")
        && !hdd_pref.eq_ignore_ascii_case("all")
        && !disk_labels.iter().any(|x| x.eq_ignore_ascii_case(hdd_pref))
    {
        disk_labels.push(hdd_pref.to_string());
    }
    let disk_refs: Vec<&str> = disk_labels.iter().map(String::as_str).collect();
    let disk_idx = if hdd_pref.is_empty() || hdd_pref.eq_ignore_ascii_case("_total") {
        0
    } else {
        disk_labels
            .iter()
            .position(|x| x.eq_ignore_ascii_case(hdd_pref))
            .unwrap_or(0)
    };
    pack(hw_tab, gtk_label_new(c"Hard disk to monitor".as_ptr()));
    let hdd_combo = combo(hw_tab, &disk_refs, disk_idx);
    pack(hw_tab, gtk_label_new(c"Drive space display format".as_ptr()));
    let drive_fmt_combo = combo(
        hw_tab,
        &["Percent %", "Used / Total", "Free space"],
        cfg.general.drive_space_display.as_i32().clamp(0, 2) as usize,
    );
    let selected_drives_entry = entry(
        hw_tab,
        "Drives to show (blank = auto)",
        &cfg.general.selected_drives.join(", "),
    );

    pack(hw_tab, gtk_label_new(c"Threshold notifications".as_ptr()));
    let alert_row1 = gtk_box_new(0, 6);
    pack(hw_tab, alert_row1);
    let al_traf_en = check(alert_row1, "Today traffic", cfg.alerts.traffic_tip_enable);
    let al_traf_val = entry(alert_row1, "Limit", &cfg.alerts.traffic_tip_value.to_string());
    let al_traf_unit = combo(
        alert_row1,
        &["MB", "GB"],
        usize::from(cfg.alerts.traffic_tip_unit == tm_core::TrafficTipUnit::Gb),
    );
    let alert_row2 = gtk_box_new(0, 6);
    pack(hw_tab, alert_row2);
    let al_mem_en = check(alert_row2, "Memory %", cfg.alerts.memory_usage_tip.enable);
    let al_mem_val = entry(
        alert_row2,
        "Threshold",
        &cfg.alerts.memory_usage_tip.tip_value.to_string(),
    );
    let alert_row3 = gtk_box_new(0, 6);
    pack(hw_tab, alert_row3);
    let al_cpu_en = check(alert_row3, "CPU °C", cfg.alerts.cpu_temp_tip.enable);
    let al_cpu_val = entry(
        alert_row3,
        "Max",
        &cfg.alerts.cpu_temp_tip.tip_value.to_string(),
    );
    let al_gpu_en = check(alert_row3, "GPU °C", cfg.alerts.gpu_temp_tip.enable);
    let al_gpu_val = entry(
        alert_row3,
        "Max",
        &cfg.alerts.gpu_temp_tip.tip_value.to_string(),
    );
    let alert_row4 = gtk_box_new(0, 6);
    pack(hw_tab, alert_row4);
    let al_hdd_en = check(alert_row4, "HDD °C", cfg.alerts.hdd_temp_tip.enable);
    let al_hdd_val = entry(
        alert_row4,
        "Max",
        &cfg.alerts.hdd_temp_tip.tip_value.to_string(),
    );
    let al_mbd_en = check(
        alert_row4,
        "Board °C",
        cfg.alerts.mainboard_temp_tip.enable,
    );
    let al_mbd_val = entry(
        alert_row4,
        "Max",
        &cfg.alerts.mainboard_temp_tip.tip_value.to_string(),
    );
    let al_cooldown = entry(
        hw_tab,
        "Alert cooldown (seconds)",
        &cfg.alerts.notify_interval_secs.to_string(),
    );
    let hist = tab(book, "Traffic history");
    let periods = gtk_notebook_new();
    gtk_box_pack_start(hist, periods, 1, 1, 0);
    let snapshot = log.lock().unwrap().clone();
    for (i, title) in ["Day", "Week", "Month", "Quarter", "Year"]
        .iter()
        .enumerate()
    {
        let page = tab(periods, title);
        let sc = gtk_scrolled_window_new(null_mut(), null_mut());
        gtk_widget_set_size_request(sc, 470, 300);
        gtk_box_pack_start(page, sc, 1, 1, 0);
        let mut text = format!(
            "{:<14} {:>12} {:>12} {:>12}\n",
            "Period", "Upload", "Download", "Total"
        );
        for row in snapshot.aggregate(
            tm_core::HistoryTrafficViewType::from_i32(i as i32),
            cfg.history.sunday_first,
        ) {
            let split = |kb| {
                if row.mixed {
                    "-".to_owned()
                } else {
                    tm_core::kbytes_to_string(kb)
                }
            };
            text.push_str(&format!(
                "{:<14} {:>12} {:>12} {:>12}\n",
                row.label,
                split(row.up_kb),
                split(row.down_kb),
                tm_core::kbytes_to_string(row.total_kb)
            ));
        }
        let label = gtk_label_new(null());
        gtk_label_set_markup(label, c(&format!("<tt>{}</tt>", escape(&text))).as_ptr());
        gtk_container_add(sc, label);
    }
    let host = tab(book, "Plugins");
    let book = gtk_notebook_new();
    gtk_notebook_set_scrollable(book, 1);
    gtk_widget_set_size_request(book, 480, -1);
    gtk_box_pack_start(host, book, 1, 1, 0);
    let mut portable = Vec::new();
    for ext in
        tm_engine::plugins::extensions(&path.with_file_name("plugins"), &cfg.providers.plugins, 0)
    {
        if let tm_engine::plugins::Extension::Process { path, name } = ext {
            let page = tab(book, &name);
            let enabled = check(
                page,
                "Enable this plugin only if you trust it",
                cfg.providers.plugins.contains(&path),
            );
            let options = entry(
                page,
                "Options (JSON)",
                cfg.providers
                    .plugin_options
                    .get(&path)
                    .map_or("{}", String::as_str),
            );
            portable.push((path, enabled, options));
        }
    }
    let mut controls = Vec::new();
    let mut hub = null_mut();
    for (i, name) in PLATFORMS.iter().enumerate() {
        let page = tab(book, name);
        let s = &cfg.providers.sources[i];
        let o = &cfg.providers.options[i];
        let style = combo(
            page,
            &[
                "Classic",
                "Typographic hierarchy",
                "Micro progress bars",
                "Minimal status dots",
                "Stacked pill badges",
            ],
            o.style.min(4) as usize,
        );
        let mut toggles = vec![];
        for row in [
            ("Enable provider", s.enabled, "Provider icon", s.show_icon),
            (
                "Dynamic switch (Antigravity)",
                o.smart_mode,
                "Hide weekly",
                o.hide_weekly,
            ),
            (
                "Hide monthly",
                o.hide_monthly,
                "Short countdown",
                o.short_reset,
            ),
            ("Hide reset", o.hide_reset, "Hide labels", o.hide_labels),
            (
                "Hide %",
                o.hide_percent,
                "Align columns",
                o.align_columns,
            ),
            (
                "Fixed-width digits",
                o.tabular_digits,
                "Dim secondary text",
                o.dim_secondary,
            ),
            (
                "Count used",
                o.count_up,
                "Show amounts",
                o.show_amounts,
            ),
            (
                "Show overage",
                o.show_overage,
                "Two rows",
                o.two_lines,
            ),
            (
                "Profile/Plan in tooltip",
                o.show_account,
                "Manual credentials",
                s.uses_manual_credentials(),
            ),
        ] {
            let line = gtk_box_new(0, 6);
            pack(page, line);
            toggles.push(check(line, row.0, row.1));
            toggles.push(check(line, row.2, row.3));
        }
        let cred_info = tm_engine::inspect_credentials(i, s, &cfg.providers.hub_url);
        pack(
            page,
            gtk_label_new(c(&format!("Source: {} ({})", cred_info.resolved_source, cred_info.detail)).as_ptr()),
        );
        let refresh = entry(page, "Refresh (seconds)", &s.refresh_seconds.to_string());
        let snapshot = entry(
            page,
            "Credential / Snapshot file",
            s.effective_manual_path().unwrap_or(""),
        );
        let account = entry(page, "Profile ID or gh user", &s.account);
        let hidden = entry(page, "Hidden IDs", &s.hidden.join(","));
        let proxy = entry(page, "Proxy URL", &s.proxy);
        let labels = entry(
            page,
            "Labels (ID=text)",
            &o.labels
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(","),
        );
        if i == 0 {
            hub = entry(page, "Antigravity Hub URL", &cfg.providers.hub_url);
        }
        controls.push((
            style, toggles, refresh, snapshot, account, hidden, labels, proxy,
        ));
    }
    for (name, id) in [
        ("Quit monitor", 3),
        ("Refresh quotas", 2),
        ("Cancel", 0),
        ("Save", 1),
    ] {
        gtk_dialog_add_button(w, c(name).as_ptr(), id);
    }
    gtk_widget_show_all(w);
    match gtk_dialog_run(w) {
        1 => {
            cfg.panel.edge = edges[gtk_combo_box_get_active(edge).max(0) as usize].into();
            cfg.panel.alignment = alignment[gtk_combo_box_get_active(align).max(0) as usize].into();
            cfg.panel.monitor = value(display).parse().unwrap_or(cfg.panel.monitor);
            cfg.general.monitor_time_span_ms = value(interval)
                .parse::<u32>()
                .unwrap_or(1000)
                .clamp(250, 60000);
            let n = gtk_combo_box_get_active(network).max(0) as usize;
            cfg.connection.auto_select = n == 0;
            cfg.connection.select_all = n == 1;
            if n >= 2 {
                cfg.connection.connection_name = labels[n].to_owned();
            }
            let face = CStr::from_ptr(gtk_font_button_get_font_name(font)).to_string_lossy();
            if let Some((name, size)) = face.rsplit_once(' ') {
                cfg.taskbar.font.name = name.into();
                cfg.taskbar.font.size = size.parse().unwrap_or(9i32).clamp(7, 16);
            }
            cfg.taskbar.format.speed_unit =
                tm_core::SpeedUnit::from_i32(gtk_combo_box_get_active(units));
            cfg.taskbar.format.unit_byte = gtk_toggle_button_get_active(bits) == 0;
            cfg.taskbar.format.hide_unit = gtk_toggle_button_get_active(hide_unit) != 0;
            cfg.taskbar.format.speed_short_mode = gtk_toggle_button_get_active(short) != 0;
            for (path, enabled, opts) in portable {
                let raw = value(opts);
                if raw.len() <= 4096
                    && serde_json::from_str::<serde_json::Value>(&raw).is_ok_and(|v| v.is_object())
                {
                    cfg.providers.plugin_options.insert(path.clone(), raw);
                }
                cfg.providers.plugins.retain(|p| p != &path);
                if gtk_toggle_button_get_active(enabled) != 0 {
                    cfg.providers.plugins.push(path);
                }
            }
            cfg.taskbar.horizontal_arrange = gtk_toggle_button_get_active(horizontal) != 0;
            cfg.taskbar.show_status_bar = gtk_toggle_button_get_active(show_bars) != 0;
            cfg.taskbar.show_tool_tip = gtk_toggle_button_get_active(show_tip) != 0;
            cfg.appearance.theme = match gtk_combo_box_get_active(theme_combo) {
                1 => tm_config::ThemeMode::Dark,
                2 => tm_config::ThemeMode::Light,
                _ => tm_config::ThemeMode::Auto,
            };
            cfg.panel.window_layer = match gtk_combo_box_get_active(layer_combo) {
                1 => tm_config::WindowLayer::Normal,
                2 => tm_config::WindowLayer::Desktop,
                _ => tm_config::WindowLayer::AlwaysOnTop,
            };
            let prev_mask = cfg.taskbar.display_item_mask;
            for (i, m) in metrics.into_iter().enumerate() {
                cfg.taskbar.display_item_mask = (cfg.taskbar.display_item_mask & !(1 << i))
                    | ((gtk_toggle_button_get_active(m) as u32) << i);
            }
            let mut new_hw = tm_core::HardwareItems(0);
            new_hw.set_enabled(
                tm_core::HardwareItems::CPU,
                gtk_toggle_button_get_active(hw_cpu) != 0,
            );
            new_hw.set_enabled(
                tm_core::HardwareItems::GPU,
                gtk_toggle_button_get_active(hw_gpu) != 0,
            );
            new_hw.set_enabled(
                tm_core::HardwareItems::HDD,
                gtk_toggle_button_get_active(hw_hdd) != 0,
            );
            new_hw.set_enabled(
                tm_core::HardwareItems::MAINBOARD,
                gtk_toggle_button_get_active(hw_mbd) != 0,
            );
            // Auto-enable required hardware probe if user newly checked a temperature display item;
            // conversely hide temp items whose hardware monitor was explicitly turned off.
            for item in [
                tm_core::DisplayItem::CpuTemp,
                tm_core::DisplayItem::GpuTemp,
                tm_core::DisplayItem::HddTemp,
                tm_core::DisplayItem::MainBoardTemp,
            ] {
                if let Some(req) = item.required_hardware() {
                    let newly_checked =
                        (cfg.taskbar.display_item_mask & item.bit()) != 0 && (prev_mask & item.bit()) == 0;
                    if newly_checked {
                        new_hw.set_enabled(req, true);
                    } else if !new_hw.is_enabled(req) {
                        cfg.taskbar.display_item_mask &= !item.bit();
                    }
                }
            }
            cfg.general.hardware_monitor_item = new_hw.0;

            let cs_idx = gtk_combo_box_get_active(cpu_sensor_combo).max(0) as usize;
            if let Some(chosen) = cpu_sensors.get(cs_idx) {
                cfg.general.cpu_core_name = chosen.clone();
            }
            let hd_idx = gtk_combo_box_get_active(hdd_combo).max(0) as usize;
            cfg.general.hard_disk_name = if hd_idx == 0 {
                String::new()
            } else {
                disk_labels.get(hd_idx).cloned().unwrap_or_default()
            };
            cfg.general.drive_space_display =
                tm_core::DriveSpaceDisplay::from_i32(gtk_combo_box_get_active(drive_fmt_combo));
            cfg.general.selected_drives = value(selected_drives_entry)
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();

            cfg.alerts.traffic_tip_enable = gtk_toggle_button_get_active(al_traf_en) != 0;
            cfg.alerts.traffic_tip_value = value(al_traf_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.traffic_tip_value)
                .clamp(1, 32767);
            cfg.alerts.traffic_tip_unit = if gtk_combo_box_get_active(al_traf_unit) == 1 {
                tm_core::TrafficTipUnit::Gb
            } else {
                tm_core::TrafficTipUnit::Mb
            };
            cfg.alerts.memory_usage_tip.enable = gtk_toggle_button_get_active(al_mem_en) != 0;
            cfg.alerts.memory_usage_tip.tip_value = value(al_mem_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.memory_usage_tip.tip_value)
                .clamp(1, 100);
            cfg.alerts.cpu_temp_tip.enable = gtk_toggle_button_get_active(al_cpu_en) != 0;
            cfg.alerts.cpu_temp_tip.tip_value = value(al_cpu_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.cpu_temp_tip.tip_value)
                .clamp(1, 120);
            cfg.alerts.gpu_temp_tip.enable = gtk_toggle_button_get_active(al_gpu_en) != 0;
            cfg.alerts.gpu_temp_tip.tip_value = value(al_gpu_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.gpu_temp_tip.tip_value)
                .clamp(1, 120);
            cfg.alerts.hdd_temp_tip.enable = gtk_toggle_button_get_active(al_hdd_en) != 0;
            cfg.alerts.hdd_temp_tip.tip_value = value(al_hdd_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.hdd_temp_tip.tip_value)
                .clamp(1, 120);
            cfg.alerts.mainboard_temp_tip.enable = gtk_toggle_button_get_active(al_mbd_en) != 0;
            cfg.alerts.mainboard_temp_tip.tip_value = value(al_mbd_val)
                .parse::<i32>()
                .unwrap_or(cfg.alerts.mainboard_temp_tip.tip_value)
                .clamp(1, 120);
            cfg.alerts.notify_interval_secs = value(al_cooldown)
                .parse::<u64>()
                .unwrap_or(cfg.alerts.notify_interval_secs)
                .clamp(5, 3600);
            cfg.providers.hub_url = value(hub);
            for (i, (style, t, sec, path, user, hidden, labels, proxy)) in
                controls.into_iter().enumerate()
            {
                let s = &mut cfg.providers.sources[i];
                let o = &mut cfg.providers.options[i];
                let on = |n: usize| gtk_toggle_button_get_active(t[n]) != 0;
                o.style = gtk_combo_box_get_active(style).max(0) as u8;
                s.enabled = on(0);
                s.show_icon = on(1);
                o.smart_mode = on(2);
                o.hide_weekly = on(3);
                o.hide_monthly = on(4);
                o.short_reset = on(5);
                o.hide_reset = on(6);
                o.hide_labels = on(7);
                o.hide_percent = on(8);
                o.align_columns = on(9);
                o.tabular_digits = on(10);
                o.dim_secondary = on(11);
                o.count_up = on(12);
                o.show_amounts = on(13);
                o.show_overage = on(14);
                o.two_lines = on(15);
                o.show_account = on(16);
                let manual_on = on(17);
                s.refresh_seconds = value(sec)
                    .parse::<u32>()
                    .unwrap_or(s.refresh_seconds)
                    .clamp(15, 86400);
                let cred_val = value(path);
                s.credential_mode = if manual_on || !cred_val.is_empty() {
                    tm_config::CredentialMode::Manual
                } else {
                    tm_config::CredentialMode::Auto
                };
                s.credentials_path = cred_val;
                s.snapshot.clear();
                s.proxy = value(proxy);
                s.account = value(user);
                s.hidden = value(hidden)
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                o.labels = value(labels)
                    .split(',')
                    .filter_map(|s| {
                        s.split_once('=')
                            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
                    })
                    .collect();
            }
            match cfg.save_atomic(path) {
                Ok(()) => {
                    let _ = tx.send("reload".into());
                }
                Err(e) => eprintln!("Cannot save settings: {e}"),
            }
        }
        2 => {
            let _ = tx.send("refresh".into());
        }
        3 => {
            let _ = tx.send("quit".into());
        }
        _ => {}
    }
    gtk_widget_destroy(w);
}
struct App {
    w: Widget,
    view: Display,
    state: Shared,
    tx: mpsc::Sender<String>,
    path: PathBuf,
    last: Option<(i32, i32)>,
}
unsafe extern "C" fn clicked(_: Widget, data: Widget) {
    let state = &*(data as *const Shared);
    state.lock().unwrap().settings = true;
}
unsafe extern "C" fn close(_: Widget, _: Widget, data: Widget) -> i32 {
    let tx = &*(data as *const mpsc::Sender<String>);
    let _ = tx.send("quit".into());
    1
}
unsafe extern "C" fn update(data: Widget) -> i32 {
    let app = &mut *(data as *mut App);
    let (cfg, frame, show, hide) = {
        let mut s = app.state.lock().unwrap();
        if s.done {
            gtk_main_quit();
            return 0;
        }
        (
            s.cfg.clone(),
            s.frame.clone(),
            std::mem::take(&mut s.settings),
            !s.detached
                && s.last_panel
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(5)),
        )
    };
    if hide {
        if gtk_widget_get_visible(app.w) != 0 {
            gtk_widget_hide(app.w);
            app.last = None;
        }
    } else {
        match cfg.panel.window_layer {
            tm_config::WindowLayer::AlwaysOnTop => {
                gtk_window_set_keep_below(app.w, 0);
                gtk_window_set_keep_above(app.w, 1);
                gtk_window_unstick(app.w);
            }
            tm_config::WindowLayer::Normal => {
                gtk_window_set_keep_above(app.w, 0);
                gtk_window_set_keep_below(app.w, 0);
                gtk_window_unstick(app.w);
            }
            tm_config::WindowLayer::Desktop => {
                gtk_window_set_keep_above(app.w, 0);
                gtk_window_set_keep_below(app.w, 1);
                gtk_window_stick(app.w);
            }
        }
        app.view.render(&frame);
        if gtk_widget_get_visible(app.w) == 0 {
            gtk_widget_show_all(app.w);
        }
        let d = gdk_display_get_default();
        let m = gdk_display_get_monitor(
            d,
            (cfg.panel.monitor as i32).clamp(0, (gdk_display_get_n_monitors(d) - 1).max(0)),
        );
        if !m.is_null() {
            let mut r = Rect::default();
            gdk_monitor_get_workarea(m, &mut r);
            let (mut width, mut height) = (0, 0);
            gtk_window_get_size(app.w, &mut width, &mut height);
            let (dx, dy) = ((r.w - width - 8).max(0), (r.h - height - 8).max(0));
            let aligned = |len| match cfg.panel.alignment.as_str() {
                "center" => len / 2,
                "right" => len,
                _ => 0,
            };
            let (x, y) = match cfg.panel.edge.as_str() {
                "left" => (0, aligned(dy)),
                "right" => (dx, aligned(dy)),
                "top" => (aligned(dx), 0),
                _ => (aligned(dx), dy),
            };
            let pos = (r.x + 4 + x, r.y + 4 + y);
            if app.last != Some(pos) {
                gtk_window_move(app.w, pos.0, pos.1);
                app.last = Some(pos);
            }
        }
    }
    if show {
        settings(&app.state, cfg, &app.path, &app.tx);
    }
    1
}
pub fn run(state: Shared, tx: mpsc::Sender<String>, path: PathBuf) -> bool {
    unsafe {
        if gtk_init_check(null_mut(), null_mut()) == 0 {
            let _ = tx.send("quit".into());
            return false;
        }
        let w = gtk_window_new(0);
        gtk_window_set_title(w, c"TrafficMonitor".as_ptr());
        gtk_window_set_keep_above(w, 1);
        gtk_window_set_decorated(w, 0);
        gtk_window_set_resizable(w, 0);
        gtk_window_set_skip_taskbar_hint(w, 1);
        let view = Display::new();
        gtk_container_add(w, view.button);
        let mut app = App {
            w,
            view,
            state: state.clone(),
            tx: tx.clone(),
            path,
            last: None,
        };
        g_signal_connect_data(
            app.view.button,
            c"clicked".as_ptr(),
            clicked as *const (),
            (&raw const state).cast_mut().cast(),
            null_mut(),
            0,
        );
        g_signal_connect_data(
            w,
            c"delete-event".as_ptr(),
            close as *const (),
            (&raw const tx).cast_mut().cast(),
            null_mut(),
            0,
        );
        g_timeout_add(250, update, (&raw mut app).cast());
        gtk_main();
        gtk_widget_destroy(w);
        true
    }
}

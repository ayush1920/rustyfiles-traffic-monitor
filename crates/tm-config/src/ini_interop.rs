use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tm_core::{
    ColorRef, CpuMethod, DisplayItem, DoubleClickAction, FontInfo, HistoryTrafficViewType,
    MemoryDisplay, SpeedUnit, TaskbarItemColor, TrafficTipUnit,
};

use crate::app_config::{AppConfig, ConfigError};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IniFile {
    pub sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl IniFile {
    pub fn parse(text: &str) -> Self {
        let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut current = String::new();

        for raw_line in text.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[')
                && let Some(end) = line.find(']')
            {
                current = line[1..end].trim().to_string();
                sections.entry(current.clone()).or_default();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_string();
                if key.is_empty() {
                    continue;
                }
                let val = v.trim().to_string();
                sections
                    .entry(current.clone())
                    .or_default()
                    .insert(key, val);
            }
        }
        Self { sections }
    }

    pub fn get_raw(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(section)
            .and_then(|sec| sec.get(key))
            .map(String::as_str)
    }

    pub fn get_string(&self, section: &str, key: &str) -> Option<String> {
        let raw = self.get_raw(section, key)?;
        let mut s = raw.trim().to_string();
        if s.len() >= 2
            && ((s.starts_with('"') && s.ends_with('"'))
                || (s.starts_with('$') && s.ends_with('$')))
        {
            s = s[1..s.len() - 1].to_string();
        }
        Some(unescape_ini_string(&s))
    }

    pub fn get_i32(&self, section: &str, key: &str) -> Option<i32> {
        self.get_raw(section, key)?.trim().parse::<i32>().ok()
    }

    pub fn get_u32(&self, section: &str, key: &str) -> Option<u32> {
        self.get_raw(section, key)?.trim().parse::<u32>().ok()
    }

    pub fn get_u64(&self, section: &str, key: &str) -> Option<u64> {
        self.get_raw(section, key)?.trim().parse::<u64>().ok()
    }

    pub fn get_bool(&self, section: &str, key: &str) -> Option<bool> {
        let raw = self.get_raw(section, key)?.trim();
        if raw.eq_ignore_ascii_case("true") {
            Some(true)
        } else if raw.eq_ignore_ascii_case("false") {
            Some(false)
        } else {
            raw.parse::<i32>().ok().map(|v| v != 0)
        }
    }

    pub fn get_string_list(&self, section: &str, key: &str) -> Vec<String> {
        let Some(raw) = self.get_raw(section, key) else {
            return Vec::new();
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        if trimmed.contains("\",\"") {
            let mut parts: Vec<String> = trimmed
                .split("\",\"")
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .collect();
            for p in &mut parts {
                *p = unescape_ini_string(p);
            }
            parts
        } else {
            trimmed
                .split(',')
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .collect()
        }
    }

    pub fn set_section(&mut self, section: &str, entries: BTreeMap<String, String>) {
        self.sections.insert(section.to_string(), entries);
    }

    pub fn serialize(&self, line_ending: &str) -> String {
        let mut out = String::new();
        for (sec_idx, (section, entries)) in self.sections.iter().enumerate() {
            if sec_idx > 0 && !out.ends_with(line_ending) {
                out.push_str(line_ending);
            }
            if !section.is_empty() {
                out.push('[');
                out.push_str(section);
                out.push(']');
                out.push_str(line_ending);
            }
            for (k, v) in entries {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(v);
                out.push_str(line_ending);
            }
        }
        out
    }
}

/// Decodes UTF-16LE, UTF-16BE, UTF-8 (with or without BOM), or Windows ANSI (`CP_ACP`) INI bytes.
pub fn decode_ini_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_owned();
    }
    decode_ansi_bytes(bytes)
}

#[cfg(windows)]
fn decode_ansi_bytes(bytes: &[u8]) -> String {
    use windows::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
    if bytes.is_empty() {
        return String::new();
    }
    // Safety: valid slice pointer and length passed to MultiByteToWideChar.
    unsafe {
        let len = MultiByteToWideChar(CP_ACP, Default::default(), bytes, None);
        if len <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; len as usize];
        let written = MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut wide));
        if written <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf16_lossy(&wide[..written as usize])
    }
}

#[cfg(not(windows))]
fn decode_ansi_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn unescape_ini_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some(';') => out.push(';'),
                Some('#') => out.push('#'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn import_traffic_monitor_ini(path: &Path) -> Result<AppConfig, ConfigError> {
    let bytes = std::fs::read(path)?;
    let text = decode_ini_bytes(&bytes);
    let mut cfg = import_traffic_monitor_ini_str(&text);
    if let Some(dir) = path.parent()
        && let Ok(bytes) = std::fs::read(dir.join("plugins").join("AntigravityPlugin.ini"))
    {
        import_antigravity(&mut cfg, &IniFile::parse(&decode_ini_bytes(&bytes)));
    }
    Ok(cfg)
}

fn import_antigravity(cfg: &mut AppConfig, ini: &IniFile) {
    let source = &mut cfg.providers.sources[0];
    let options = &mut cfg.providers.options[0];
    // Follow the user's selected items through the local, token-free Rainmeter snapshot.
    source.enabled = cfg
        .taskbar
        .plugin_display_items
        .iter()
        .any(|s| s.starts_with("antigravity_"));
    let flag = |key: &str, default| ini.get_bool("Display", key).unwrap_or(default);
    source.refresh_seconds = ini
        .get_u32("Display", "PollIntervalSec")
        .unwrap_or(300)
        .clamp(15, 86400);
    options.style = ini
        .get_u32("Display", "DisplayStyle")
        .filter(|v| *v <= 4)
        .unwrap_or(1) as u8;
    options.smart_mode = flag("SmartMode", false);
    options.hide_weekly = flag("HideWeeklyQuota", false);
    options.hide_reset = flag("HideResetTime", false);
    options.short_reset = flag("ShortResetTime", false);
    options.hide_labels = flag("HideLabels", false);
    options.align_columns = flag("AlignColumns", true);
    options.tabular_digits = flag("TabularDigits", true);
    options.dim_secondary = flag("DimSecondaryInfo", true);
    options.hide_percent = cfg.taskbar.format.hide_percent;
    for (model, key) in [("gemini", "g_5h"), ("claude", "c_5h"), ("argon", "a_wk")] {
        let id = format!("antigravity_{model}");
        if let Some(label) = cfg.taskbar.plugin_display_strings.get(&id) {
            options.labels.insert(key.into(), label.clone());
        }
        if source.enabled && !cfg.taskbar.plugin_display_items.contains(&id) {
            source.hidden.push(key.into());
            if key != "a_wk" {
                source.hidden.push(format!("{}_wk", &key[..1]));
            }
        }
    }
}

#[test]
fn antigravity_migration_preserves_options_and_only_selected_families() {
    let mut cfg = AppConfig::default();
    cfg.taskbar.plugin_display_items =
        vec!["antigravity_gemini".into(), "antigravity_argon".into()];
    import_antigravity(
        &mut cfg,
        &IniFile::parse(
            "[Display]\nSmartMode=1\nDisplayStyle=2\nPollIntervalSec=95\nTabularDigits=0\n",
        ),
    );
    let s = &cfg.providers.sources[0];
    let o = &cfg.providers.options[0];
    assert!(s.enabled && s.show_icon && o.smart_mode && !o.tabular_digits);
    assert_eq!((s.refresh_seconds, o.style), (95, 2));
    assert_eq!(s.hidden, ["c_5h", "c_wk"]);
}

pub fn import_traffic_monitor_ini_str(content: &str) -> AppConfig {
    let ini = IniFile::parse(content);
    let mut cfg = AppConfig::default();

    // [general]
    if let Some(lang) = ini.get_string("general", "language") {
        cfg.general.language = if lang == "0" { String::new() } else { lang };
    }
    if let Some(v) = ini.get_bool("general", "show_all_interface") {
        cfg.general.show_all_interface = v;
    }
    if let Some(v) = ini.get_i32("general", "cpu_usage_acquire_method") {
        cfg.general.cpu_method = CpuMethod::from_i32(v);
    } else if let Some(v) = ini.get_bool("general", "get_cpu_usage_by_cpu_times") {
        cfg.general.cpu_method = if v {
            CpuMethod::CpuTime
        } else {
            CpuMethod::Pdh
        };
    }
    if let Some(v) = ini.get_i32("general", "monitor_time_span") {
        cfg.general.monitor_time_span_ms = v.clamp(200, 30_000) as u32;
    }
    if let Some(v) = ini.get_string("general", "hard_disk_name") {
        cfg.general.hard_disk_name = v;
    }
    if let Some(v) = ini.get_string("general", "cpu_core_name") {
        cfg.general.cpu_core_name = v;
    }
    if let Some(v) = ini.get_u32("general", "hardware_monitor_item") {
        cfg.general.hardware_monitor_item = v;
    }
    let hidden = ini.get_string_list("general", "connections_hide");
    if !hidden.is_empty() {
        cfg.general.connections_hide = hidden;
    }

    // [connection]
    if let Some(v) = ini.get_bool("connection", "auto_select") {
        cfg.connection.auto_select = v;
    }
    if let Some(v) = ini.get_bool("connection", "select_all") {
        cfg.connection.select_all = v;
    }
    if let Some(v) = ini.get_string("connection", "connection_name") {
        cfg.connection.connection_name = v;
    }

    // [config]
    if let Some(v) = ini.get_i32("config", "transparency") {
        cfg.main_wnd.transparency = v.clamp(10, 100) as u8;
    }
    if let Some(v) = ini.get_bool("config", "always_on_top") {
        cfg.main_wnd.always_on_top = v;
        cfg.main_wnd.window_layer = if v {
            crate::WindowLayer::AlwaysOnTop
        } else {
            crate::WindowLayer::Normal
        };
    }
    if let Some(v) = ini.get_bool("config", "lock_window_pos") {
        cfg.main_wnd.lock_window_pos = v;
    }
    if let Some(v) = ini.get_bool("config", "show_notify_icon") {
        cfg.general.show_notify_icon = v;
    }
    if let Some(v) = ini.get_bool("config", "show_cpu_memory") {
        cfg.main_wnd.show_more_info = v;
    }
    if let Some(v) = ini.get_bool("config", "mouse_penetrate") {
        cfg.main_wnd.mouse_penetrate = v;
    }
    if let Some(v) = ini.get_bool("config", "show_task_bar_wnd") {
        cfg.taskbar.show_taskbar_wnd = v;
    }
    if let Some(v) = ini.get_i32("config", "position_x") {
        cfg.main_wnd.position_x = v;
    }
    if let Some(v) = ini.get_i32("config", "position_y") {
        cfg.main_wnd.position_y = v;
    }
    if let Some(v) = ini.get_bool("config", "hide_main_window") {
        cfg.main_wnd.hide_main_window = v;
    }
    if let Some(mut v) = ini.get_string("config", "skin_selected") {
        if let Some(rest) = v.strip_prefix(r".\skins\") {
            v = rest.to_string();
        }
        cfg.main_wnd.skin_selected = v;
    }
    if let Some(v) = ini.get_i32("config", "notify_icon_selected") {
        cfg.main_wnd.notify_icon_selected = v;
    }
    if let Some(v) = ini.get_bool("config", "notify_icon_auto_adapt") {
        cfg.main_wnd.notify_icon_auto_adapt = v;
    }
    if let Some(v) = ini.get_bool("config", "swap_up_down") {
        cfg.main_wnd.swap_up_down = v;
    }
    if let Some(v) = ini.get_bool("config", "hide_main_wnd_when_fullscreen") {
        cfg.main_wnd.hide_main_wnd_when_fullscreen = v;
    }
    if let Some(v) = ini.get_bool("config", "speed_short_mode") {
        cfg.main_wnd.format.speed_short_mode = v;
    }
    if let Some(v) = ini.get_bool("config", "separate_value_unit_with_space") {
        cfg.main_wnd.format.separate_value_unit_with_space = v;
    }
    if let Some(v) = ini.get_bool("config", "show_tool_tip") {
        cfg.main_wnd.show_tool_tip = v;
    }
    if let Some(v) = ini.get_i32("config", "memory_display") {
        cfg.main_wnd.format.memory_display = MemoryDisplay::from_i32(v);
    }
    if let Some(v) = ini.get_bool("config", "unit_byte") {
        cfg.main_wnd.format.unit_byte = v;
    }
    if let Some(v) = ini.get_i32("config", "speed_unit") {
        cfg.main_wnd.format.speed_unit = SpeedUnit::from_i32(v);
    }
    if let Some(v) = ini.get_bool("config", "hide_unit") {
        cfg.main_wnd.format.hide_unit = v;
    }
    if let Some(v) = ini.get_bool("config", "hide_percent") {
        cfg.main_wnd.format.hide_percent = v;
    }
    if let Some(v) = ini.get_i32("config", "double_click_action") {
        cfg.main_wnd.double_click_action = DoubleClickAction::from_i32(v);
    }
    if let Some(v) = ini.get_string("config", "double_click_exe") {
        cfg.main_wnd.double_click_exe = v;
    }
    if let Some(v) = ini.get_bool("config", "alow_out_of_border") {
        cfg.main_wnd.allow_out_of_border = v;
    }
    if let Some(font) = load_font_from_ini(&ini, "config", &cfg.main_wnd.font) {
        cfg.main_wnd.font = font;
    }
    if let Some(v) = ini.get_bool("config", "specify_each_item_color") {
        cfg.main_wnd.specify_each_item_color = v;
    }
    if let Some(raw_colors) = ini.get_raw("config", "text_color") {
        for (idx, part) in raw_colors
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .enumerate()
        {
            if let (Some(item), Ok(val)) =
                (DisplayItem::from_index(idx), part.trim().parse::<u32>())
            {
                cfg.main_wnd
                    .text_colors
                    .insert(item.ini_key_name().to_string(), ColorRef::from(val));
            }
        }
    }
    for item in DisplayItem::ALL {
        if let Some(val) = ini.get_string("config", item.ini_key_name()) {
            cfg.main_wnd
                .display_strings
                .insert(item.ini_key_name().to_string(), val);
        }
    }
    let disabled = ini.get_string_list("config", "plugin_disabled");
    if !disabled.is_empty() {
        cfg.plugins.disabled = disabled;
    }

    // [skins]
    if let Some(v) = ini.get_bool("skins", "skin_auto_adapt") {
        cfg.main_wnd.skin_auto_adapt = v;
    }
    if let Some(v) = ini.get_string("skins", "skin_name_dark_mode") {
        cfg.main_wnd.skin_name_dark_mode = v;
    }
    if let Some(v) = ini.get_string("skins", "skin_name_light_mode") {
        cfg.main_wnd.skin_name_light_mode = v;
    }

    // [notify_tip]
    if let Some(v) = ini.get_bool("notify_tip", "traffic_tip_enable") {
        cfg.alerts.traffic_tip_enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "traffic_tip_value") {
        cfg.alerts.traffic_tip_value = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "traffic_tip_unit") {
        cfg.alerts.traffic_tip_unit = TrafficTipUnit::from_i32(v);
    }
    if let Some(v) = ini.get_bool("notify_tip", "memory_usage_tip_enable") {
        cfg.alerts.memory_usage_tip.enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "memory_tip_value") {
        cfg.alerts.memory_usage_tip.tip_value = v;
    }
    if let Some(v) = ini.get_bool("notify_tip", "cpu_temperature_tip_enable") {
        cfg.alerts.cpu_temp_tip.enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "cpu_temperature_tip_value") {
        cfg.alerts.cpu_temp_tip.tip_value = v;
    }
    if let Some(v) = ini.get_bool("notify_tip", "gpu_temperature_tip_enable") {
        cfg.alerts.gpu_temp_tip.enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "gpu_temperature_tip_value") {
        cfg.alerts.gpu_temp_tip.tip_value = v;
    }
    if let Some(v) = ini.get_bool("notify_tip", "hdd_temperature_tip_enable") {
        cfg.alerts.hdd_temp_tip.enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "hdd_temperature_tip_value") {
        cfg.alerts.hdd_temp_tip.tip_value = v;
    }
    if let Some(v) = ini.get_bool("notify_tip", "mainboard_temperature_tip_enable") {
        cfg.alerts.mainboard_temp_tip.enable = v;
    }
    if let Some(v) = ini.get_i32("notify_tip", "mainboard_temperature_tip_value") {
        cfg.alerts.mainboard_temp_tip.tip_value = v;
    }

    // [task_bar]
    if let Some(v) = ini.get_u32("task_bar", "task_bar_back_color") {
        cfg.taskbar.back_color = ColorRef::from(v);
    }
    if let Some(v) = ini.get_u32("task_bar", "transparent_color") {
        cfg.taskbar.transparent_color = ColorRef::from(v);
    }
    if let Some(v) = ini.get_u32("task_bar", "status_bar_color") {
        cfg.taskbar.status_bar_color = ColorRef::from(v);
    }
    if let Some(v) = ini.get_bool("task_bar", "specify_each_item_color") {
        cfg.taskbar.specify_each_item_color = v;
    }
    if let Some(v) = ini.get_u32("task_bar", "tbar_display_item") {
        cfg.taskbar.display_item_mask = v;
    }
    if let Some(font) = load_font_from_ini(&ini, "task_bar", &cfg.taskbar.font) {
        cfg.taskbar.font = font;
    }
    for item in DisplayItem::ALL {
        if let Some(val) = ini.get_string("task_bar", item.ini_key_name()) {
            cfg.taskbar
                .display_strings
                .insert(item.ini_key_name().to_string(), val);
        }
    }
    let plugin_disp = ini.get_string_list("task_bar", "plugin_display_item");
    if !plugin_disp.is_empty() {
        cfg.taskbar.plugin_display_items = plugin_disp;
    }
    if let Some(raw_colors) = ini.get_raw("task_bar", "task_bar_text_color") {
        let vals: Vec<u32> = raw_colors
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .filter_map(|s| s.trim().parse::<u32>().ok())
            .collect();
        if let Some(&first) = vals.first() {
            cfg.taskbar.default_text_color = ColorRef::from(first);
        }
        for idx in 0..(vals.len() / 2) {
            let label = ColorRef::from(vals[idx * 2]);
            let value = ColorRef::from(vals[idx * 2 + 1]);
            let key = if idx < DisplayItem::LEGACY_COUNT
                && let Some(builtin) = DisplayItem::from_index(idx)
            {
                builtin.ini_key_name().to_string()
            } else {
                format!("plugin_{}", idx.saturating_sub(DisplayItem::LEGACY_COUNT))
            };
            cfg.taskbar
                .text_colors
                .insert(key, TaskbarItemColor { label, value });
        }
    }
    if let Some(raw_order) = ini.get_raw("task_bar", "item_order") {
        let order: Vec<usize> = raw_order
            .split(',')
            .filter_map(|s| s.trim().parse::<usize>().ok())
            .map(|idx| {
                // Legacy TrafficMonitor INI has 13 built-ins (0..=12), plugins start at 13.
                // Shift legacy plugin indices by +1 so `DisplayItem::DriveSpace = 13` doesn't collide.
                if idx >= DisplayItem::LEGACY_COUNT {
                    idx + (DisplayItem::COUNT - DisplayItem::LEGACY_COUNT)
                } else {
                    idx
                }
            })
            .collect();
        if !order.is_empty() {
            cfg.taskbar.item_order = order;
        }
    }
    if let Some(v) = ini.get_bool("task_bar", "task_bar_wnd_on_left") {
        cfg.taskbar.tbar_wnd_on_left = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "task_bar_wnd_snap") {
        cfg.taskbar.tbar_wnd_snap = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "task_bar_speed_short_mode") {
        cfg.taskbar.format.speed_short_mode = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "unit_byte") {
        cfg.taskbar.format.unit_byte = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "task_bar_speed_unit") {
        cfg.taskbar.format.speed_unit = SpeedUnit::from_i32(v);
    }
    if let Some(v) = ini.get_bool("task_bar", "task_bar_hide_unit") {
        cfg.taskbar.format.hide_unit = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "task_bar_hide_percent") {
        cfg.taskbar.format.hide_percent = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "value_right_align") {
        cfg.taskbar.value_right_align = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "horizontal_arrange") {
        cfg.taskbar.horizontal_arrange = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "show_status_bar") {
        cfg.taskbar.show_status_bar = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "separate_value_unit_with_space") {
        cfg.taskbar.format.separate_value_unit_with_space = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "show_tool_tip") {
        cfg.taskbar.show_tool_tip = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "digits_number") {
        cfg.taskbar.digits_number = v.clamp(1, 8) as usize;
    }
    if let Some(v) = ini.get_i32("task_bar", "memory_display") {
        cfg.taskbar.format.memory_display = MemoryDisplay::from_i32(v);
    }
    if let Some(v) = ini.get_i32("task_bar", "double_click_action") {
        cfg.taskbar.double_click_action = DoubleClickAction::from_i32(v);
    }
    if let Some(v) = ini.get_string("task_bar", "double_click_exe") {
        cfg.taskbar.double_click_exe = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "cm_graph_type") {
        cfg.taskbar.cm_graph_type = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "show_graph_dashed_box") {
        cfg.taskbar.show_graph_dashed_box = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "item_space") {
        cfg.taskbar.item_space = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "vertical_margin") {
        cfg.taskbar.vertical_margin = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "window_offset_top") {
        cfg.taskbar.window_offset_top = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "window_offset_left") {
        cfg.taskbar.window_offset_left = v;
        if (0..=100).contains(&v) {
            cfg.panel.left_gap = v;
        }
    }
    if let Some(v) = ini.get_bool("task_bar", "avoid_overlap_with_widgets") {
        cfg.taskbar.avoid_overlap_with_widgets = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "taskbar_left_space_win11") {
        cfg.taskbar.taskbar_left_space_win11 = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "taskbar_right_space_win11") {
        cfg.taskbar.taskbar_right_space_win11 = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "show_taskbar_wnd_in_secondary_display") {
        cfg.taskbar.show_taskbar_wnd_in_secondary_display = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "secondary_display_index") {
        cfg.taskbar.secondary_display_index = v.max(0) as usize;
    }
    if let Some(v) = ini.get_bool("task_bar", "auto_adapt_light_theme") {
        cfg.taskbar.auto_adapt_light_theme = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "dark_default_style") {
        cfg.taskbar.dark_default_style = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "light_default_style") {
        cfg.taskbar.light_default_style = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "auto_set_background_color") {
        cfg.taskbar.auto_set_background_color = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "auto_save_taskbar_color_settings_to_preset") {
        cfg.taskbar.auto_save_taskbar_color_settings_to_preset = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "show_netspeed_figure") {
        cfg.taskbar.show_netspeed_figure = v;
    }
    if let Some(v) = ini.get_u64("task_bar", "netspeed_figure_max_value") {
        cfg.taskbar.netspeed_figure_max_value = v;
    }
    if let Some(v) = ini.get_i32("task_bar", "netspeed_figure_max_value_unit") {
        cfg.taskbar.netspeed_figure_max_value_unit = v.clamp(0, 1) as u8;
    }
    if let Some(v) = ini.get_bool("task_bar", "graph_color_following_system") {
        cfg.taskbar.graph_color_following_system = v;
    }
    if let Some(v) = ini.get_bool("task_bar", "enable_colorful_emoji") {
        cfg.taskbar.enable_colorful_emoji = v;
    }

    // [histroy_traffic] (sic: TrafficMonitor INI section spelling)
    if let Some(v) = ini.get_bool("histroy_traffic", "use_log_scale") {
        cfg.history.use_log_scale = v;
    }
    if let Some(v) = ini.get_bool("histroy_traffic", "sunday_first") {
        cfg.history.sunday_first = v;
    }
    if let Some(v) = ini.get_i32("histroy_traffic", "view_type") {
        cfg.history.view_type = HistoryTrafficViewType::from_i32(v);
    }

    // [other]
    if let Some(v) = ini.get_i32("other", "notify_interval") {
        cfg.alerts.notify_interval_secs = v.max(1) as u64;
    }
    if let Some(v) = ini.get_bool("other", "debug_log") {
        cfg.debug_log = v;
    }

    // [plugin_display_str_main_window] & [plugin_display_str_taskbar_window]
    if let Some(sec) = ini.sections.get("plugin_display_str_main_window") {
        for key in sec.keys() {
            if let Some(val) = ini.get_string("plugin_display_str_main_window", key) {
                cfg.main_wnd.plugin_display_strings.insert(key.clone(), val);
            }
        }
    }
    if let Some(sec) = ini.sections.get("plugin_display_str_taskbar_window") {
        for key in sec.keys() {
            if let Some(val) = ini.get_string("plugin_display_str_taskbar_window", key) {
                cfg.taskbar.plugin_display_strings.insert(key.clone(), val);
            }
        }
    }

    // Original INI `show_task_bar_wnd` already means the taskbar window, so skip the
    // rustyfiles HUD-master migration and keep the imported value.
    cfg.taskbar.taskbar_wnd_schema = true;
    cfg.normalize();
    cfg
}

fn load_font_from_ini(ini: &IniFile, section: &str, default_font: &FontInfo) -> Option<FontInfo> {
    let name = ini.get_string(section, "font_name");
    let size = ini.get_i32(section, "font_size");
    let style = ini.get_i32(section, "font_style");
    if name.is_none() && size.is_none() && style.is_none() {
        return None;
    }
    Some(FontInfo::from_style_bits(
        name.unwrap_or_else(|| default_font.name.clone()),
        size.unwrap_or(default_font.size),
        style.unwrap_or(default_font.style_bits() as i32).max(0) as u32,
    ))
}

/// Writes/synchronizes `[plugin_display_str_taskbar_window]` (and optional main window section)
/// into `<config_dir>\config.ini` encoded as UTF-16LE with BOM so Win32 `GetPrivateProfileStringW`
/// (used by plugins like `AntigravityPlugin.dll`) reads Unicode labels reliably.
pub fn sync_plugin_display_str_ini(
    config_dir: &Path,
    taskbar_plugin_strs: &BTreeMap<String, String>,
    main_wnd_plugin_strs: Option<&BTreeMap<String, String>>,
) -> Result<PathBuf, ConfigError> {
    std::fs::create_dir_all(config_dir)?;
    let ini_path = config_dir.join("config.ini");

    let mut ini = if ini_path.exists() {
        let bytes = std::fs::read(&ini_path)?;
        IniFile::parse(&decode_ini_bytes(&bytes))
    } else {
        IniFile::default()
    };

    let format_entries = |map: &BTreeMap<String, String>| -> BTreeMap<String, String> {
        map.iter()
            .map(|(k, v)| {
                let formatted = if v.starts_with(' ') || v.ends_with(' ') {
                    format!("\"{v}\"")
                } else {
                    v.clone()
                };
                (k.clone(), formatted)
            })
            .collect()
    };

    ini.set_section(
        "plugin_display_str_taskbar_window",
        format_entries(taskbar_plugin_strs),
    );
    if let Some(main_map) = main_wnd_plugin_strs {
        ini.set_section("plugin_display_str_main_window", format_entries(main_map));
    }

    let text = ini.serialize("\r\n");
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM for Win32 GetPrivateProfileStringW
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }

    let mut tmp_os = ini_path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);
    std::fs::write(&tmp_path, &bytes)?;
    if let Err(err) = std::fs::rename(&tmp_path, &ini_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ConfigError::Io(err));
    }
    Ok(ini_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_utf16le_utf8_and_import_synthetic_ini() {
        let raw_ini = "\
[general]
show_all_interface = false
cpu_usage_acquire_method = 1
monitor_time_span = 500
hardware_monitor_item = 3
[config]
hide_main_window = 1
show_task_bar_wnd = true
[connection]
auto_select = false
connection_name = Wi-Fi 6
[notify_tip]
traffic_tip_enable = true
traffic_tip_value = 500
traffic_tip_unit = 1
memory_usage_tip_enable = true
memory_tip_value = 90
[task_bar]
tbar_display_item = 47
font_name = Segoe UI Semibold
font_size = 11
item_order = 0,1,2,3,13,14
plugin_display_item = antigravity_argon,antigravity_claude
window_offset_left = 16
[histroy_traffic]
use_log_scale = false
view_type = 2
[plugin_display_str_taskbar_window]
antigravity_argon = A:
antigravity_gemini = G
";
        // Encode as UTF-16LE with BOM
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for u in raw_ini.encode_utf16() {
            utf16_bytes.extend_from_slice(&u.to_le_bytes());
        }
        let decoded = decode_ini_bytes(&utf16_bytes);
        let cfg = import_traffic_monitor_ini_str(&decoded);
        assert_eq!(cfg.general.monitor_time_span_ms, 500);
        assert_eq!(cfg.general.cpu_method, CpuMethod::Pdh);
        assert_eq!(cfg.connection.connection_name, "Wi-Fi 6");
        assert!(cfg.alerts.traffic_tip_enable);
        assert_eq!(cfg.alerts.traffic_tip_value, 500);
        assert_eq!(cfg.alerts.memory_usage_tip.tip_value, 90);
        assert_eq!(cfg.taskbar.display_item_mask, 47);
        assert!(cfg.taskbar.show_taskbar_wnd);
        assert!(cfg.taskbar.taskbar_wnd_schema);
        assert_eq!(cfg.panel.left_gap, 16);
        assert_eq!(cfg.history.view_type, HistoryTrafficViewType::Month);
        assert_eq!(
            cfg.taskbar
                .plugin_display_strings
                .get("antigravity_argon")
                .map(String::as_str),
            Some("A:")
        );
    }

    #[test]
    fn import_real_config_ini_and_sync_plugin_strings() {
        if let Some(real_ini) = std::env::var_os("TRAFFICMONITOR_TEST_INI") {
            let real_ini = std::path::PathBuf::from(real_ini);
            if real_ini.exists() {
                let cfg = import_traffic_monitor_ini(&real_ini).unwrap();
                assert!(cfg.taskbar.display_item_mask != 0);
            }
        }

        let dir = std::env::temp_dir().join("tm_config_ini_sync_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut map = BTreeMap::new();
        map.insert("antigravity_argon".to_string(), "A:".to_string());
        map.insert("antigravity_gemini".to_string(), "G ".to_string());
        let written = sync_plugin_display_str_ini(&dir, &map, None).unwrap();
        let bytes = std::fs::read(&written).unwrap();
        assert!(bytes.starts_with(&[0xFF, 0xFE]));
        let reparsed = IniFile::parse(&decode_ini_bytes(&bytes));
        assert_eq!(
            reparsed
                .get_string("plugin_display_str_taskbar_window", "antigravity_argon")
                .as_deref(),
            Some("A:")
        );
        assert_eq!(
            reparsed
                .get_string("plugin_display_str_taskbar_window", "antigravity_gemini")
                .as_deref(),
            Some("G ")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

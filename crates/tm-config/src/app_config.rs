use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tm_core::{
    AlertConfig, ColorRef, CpuMethod, DisplayItem, DisplayItemSet, DoubleClickAction, FontInfo,
    HardwareItems, HistoryTrafficViewType, ItemOrderHelper, MemoryDisplay, PublicFormatSettings,
    SpeedUnit, TaskbarItemColor,
};

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockAnchor {
    #[default]
    Auto,
    LeftOfRightIsland,
    RightOfLeftIsland,
    ScreenLeftEdge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub language: String,
    pub show_all_interface: bool,
    pub cpu_method: CpuMethod,
    pub monitor_time_span_ms: u32,
    pub hard_disk_name: String,
    pub cpu_core_name: String,
    pub hardware_monitor_item: u32,
    pub connections_hide: Vec<String>,
    pub show_notify_icon: bool,
    pub auto_run: bool,
    pub auto_run_by_task_scheduler: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: String::new(),
            show_all_interface: false,
            cpu_method: CpuMethod::Pdh,
            monitor_time_span_ms: 1000,
            hard_disk_name: "_Total".to_string(),
            cpu_core_name: "Core Average".to_string(),
            hardware_monitor_item: HardwareItems::CPU,
            connections_hide: Vec::new(),
            show_notify_icon: true,
            auto_run: false,
            auto_run_by_task_scheduler: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionConfig {
    pub auto_select: bool,
    pub select_all: bool,
    pub connection_name: String,
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self {
            auto_select: true,
            select_all: false,
            connection_name: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MainWndConfig {
    pub hide_main_window: bool,
    pub show_more_info: bool,
    pub transparency: u8,
    pub always_on_top: bool,
    pub lock_window_pos: bool,
    pub mouse_penetrate: bool,
    pub allow_out_of_border: bool,
    pub position_x: i32,
    pub position_y: i32,
    pub skin_selected: String,
    pub skin_auto_adapt: bool,
    pub skin_name_dark_mode: String,
    pub skin_name_light_mode: String,
    pub notify_icon_selected: i32,
    pub notify_icon_auto_adapt: bool,
    pub swap_up_down: bool,
    pub hide_main_wnd_when_fullscreen: bool,
    pub show_tool_tip: bool,
    pub double_click_action: DoubleClickAction,
    pub double_click_exe: String,
    pub format: PublicFormatSettings,
    pub font: FontInfo,
    pub specify_each_item_color: bool,
    pub text_colors: BTreeMap<String, ColorRef>,
    pub display_strings: BTreeMap<String, String>,
    pub plugin_display_strings: BTreeMap<String, String>,
}

impl Default for MainWndConfig {
    fn default() -> Self {
        Self {
            hide_main_window: true,
            show_more_info: false,
            transparency: 80,
            always_on_top: true,
            lock_window_pos: false,
            mouse_penetrate: false,
            allow_out_of_border: false,
            position_x: -1,
            position_y: -1,
            skin_selected: String::new(),
            skin_auto_adapt: false,
            skin_name_dark_mode: String::new(),
            skin_name_light_mode: String::new(),
            notify_icon_selected: 0,
            notify_icon_auto_adapt: true,
            swap_up_down: false,
            hide_main_wnd_when_fullscreen: true,
            show_tool_tip: true,
            double_click_action: DoubleClickAction::ConnectionInfo,
            double_click_exe: r"C:\Windows\system32\Taskmgr.exe".to_string(),
            format: PublicFormatSettings::default(),
            font: FontInfo {
                name: "Segoe UI".to_string(),
                size: 10,
                ..Default::default()
            },
            specify_each_item_color: false,
            text_colors: BTreeMap::new(),
            display_strings: default_display_strings(true),
            plugin_display_strings: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskbarConfig {
    pub show_taskbar_wnd: bool,
    pub back_color: ColorRef,
    pub transparent_color: ColorRef,
    pub status_bar_color: ColorRef,
    pub default_text_color: ColorRef,
    pub specify_each_item_color: bool,
    pub text_colors: BTreeMap<String, TaskbarItemColor>,
    /// Bitmask matching `tbar_display_item` (`1 << DisplayItem::index()`).
    pub display_item_mask: u32,
    pub plugin_display_items: Vec<String>,
    pub item_order: Vec<usize>,
    pub font: FontInfo,
    pub display_strings: BTreeMap<String, String>,
    pub plugin_display_strings: BTreeMap<String, String>,
    pub format: PublicFormatSettings,
    pub value_right_align: bool,
    pub digits_number: usize,
    pub horizontal_arrange: bool,
    pub show_status_bar: bool,
    pub tbar_wnd_on_left: bool,
    pub tbar_wnd_snap: bool,
    pub cm_graph_type: bool,
    pub show_graph_dashed_box: bool,
    pub item_space: i32,
    pub vertical_margin: i32,
    pub window_offset_top: i32,
    pub window_offset_left: i32,
    pub avoid_overlap_with_widgets: bool,
    pub taskbar_left_space_win11: i32,
    pub taskbar_right_space_win11: i32,
    pub show_taskbar_wnd_in_secondary_display: bool,
    pub secondary_display_index: usize,
    pub auto_adapt_light_theme: bool,
    pub dark_default_style: i32,
    pub light_default_style: i32,
    pub auto_set_background_color: bool,
    pub auto_save_taskbar_color_settings_to_preset: bool,
    pub show_netspeed_figure: bool,
    pub netspeed_figure_max_value: u64,
    pub netspeed_figure_max_value_unit: u8,
    pub graph_color_following_system: bool,
    pub enable_colorful_emoji: bool,
    pub show_tool_tip: bool,
    pub double_click_action: DoubleClickAction,
    pub double_click_exe: String,
}

impl Default for TaskbarConfig {
    fn default() -> Self {
        let mut default_items = DisplayItemSet::default();
        default_items.add(DisplayItem::Cpu);
        default_items.add(DisplayItem::Memory);
        default_items.add(DisplayItem::CpuTemp);

        Self {
            show_taskbar_wnd: true,
            back_color: ColorRef::BLACK,
            transparent_color: ColorRef::BLACK,
            status_bar_color: ColorRef(0x005A_5A5A),
            default_text_color: ColorRef::WHITE,
            specify_each_item_color: false,
            text_colors: BTreeMap::new(),
            display_item_mask: default_items.to_bitmask(), // 47
            plugin_display_items: Vec::new(),
            item_order: (0..DisplayItem::COUNT).collect(),
            font: FontInfo {
                name: "Segoe UI Semibold".to_string(),
                size: 11,
                ..Default::default()
            },
            display_strings: default_display_strings(false),
            plugin_display_strings: BTreeMap::new(),
            format: PublicFormatSettings {
                speed_short_mode: true,
                separate_value_unit_with_space: true,
                memory_display: MemoryDisplay::UsagePercentage,
                unit_byte: true,
                speed_unit: SpeedUnit::Auto,
                hide_unit: false,
                hide_percent: true,
            },
            value_right_align: false,
            digits_number: 3,
            horizontal_arrange: false,
            show_status_bar: false,
            tbar_wnd_on_left: true,
            tbar_wnd_snap: false,
            cm_graph_type: true,
            show_graph_dashed_box: false,
            item_space: 5,
            vertical_margin: 0,
            window_offset_top: -3,
            window_offset_left: 12,
            avoid_overlap_with_widgets: false,
            taskbar_left_space_win11: 160,
            taskbar_right_space_win11: 280,
            show_taskbar_wnd_in_secondary_display: false,
            secondary_display_index: 0,
            auto_adapt_light_theme: false,
            dark_default_style: 0,
            light_default_style: 3,
            auto_set_background_color: false,
            auto_save_taskbar_color_settings_to_preset: true,
            show_netspeed_figure: false,
            netspeed_figure_max_value: 512,
            netspeed_figure_max_value_unit: 0,
            graph_color_following_system: false,
            enable_colorful_emoji: true,
            show_tool_tip: true,
            double_click_action: DoubleClickAction::TaskManager,
            double_click_exe: r"C:\Windows\system32\Taskmgr.exe".to_string(),
        }
    }
}

impl TaskbarConfig {
    pub fn clamp_margins(&mut self) {
        self.item_space = self.item_space.clamp(0, 32);
        self.vertical_margin = self.vertical_margin.clamp(-10, 10);
        self.window_offset_top = self.window_offset_top.clamp(-20, 20);
        self.window_offset_left = self.window_offset_left.clamp(-800, 800);
        self.digits_number = self.digits_number.clamp(1, 8);
    }

    pub fn netspeed_figure_max_bytes(&self) -> u64 {
        if self.netspeed_figure_max_value_unit == 0 {
            self.netspeed_figure_max_value.saturating_mul(1024)
        } else {
            self.netspeed_figure_max_value.saturating_mul(1024 * 1024)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelConfig {
    pub left_gap: i32,
    pub corner_radius: i32,
    pub opacity: u8,
    pub dock_anchor: DockAnchor,
    pub gap_from_island: i32,
    pub vertical_inset: i32,
    /// Fallback acrylic tint RGB (`0x00RRGGBB`, default `0x003D2F26` from Windhawk mod).
    pub acrylic_tint_rgb: u32,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            left_gap: 12,
            corner_radius: 12,
            opacity: 0xD0,
            dock_anchor: DockAnchor::Auto,
            gap_from_island: 8,
            vertical_inset: 4,
            acrylic_tint_rgb: 0x003D_2F26,
        }
    }
}

impl PanelConfig {
    pub fn clamp_values(&mut self) {
        self.left_gap = self.left_gap.clamp(0, 100);
        self.corner_radius = self.corner_radius.max(0);
        self.opacity = self.opacity.clamp(32, 240);
        self.gap_from_island = self.gap_from_island.clamp(0, 100);
        self.vertical_inset = self.vertical_inset.clamp(0, 20);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    pub use_log_scale: bool,
    pub sunday_first: bool,
    pub view_type: HistoryTrafficViewType,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            use_log_scale: true,
            sunday_first: true,
            view_type: HistoryTrafficViewType::Day,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    pub disabled: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub general: GeneralConfig,
    pub connection: ConnectionConfig,
    pub main_wnd: MainWndConfig,
    pub taskbar: TaskbarConfig,
    pub panel: PanelConfig,
    pub history: HistoryConfig,
    pub alerts: AlertConfig,
    pub plugins: PluginsConfig,
    pub debug_log: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            general: GeneralConfig::default(),
            connection: ConnectionConfig::default(),
            main_wnd: MainWndConfig::default(),
            taskbar: TaskbarConfig::default(),
            panel: PanelConfig::default(),
            history: HistoryConfig::default(),
            alerts: AlertConfig::default(),
            plugins: PluginsConfig::default(),
            debug_log: false,
        }
    }
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        Self::from_toml_str(&text)
    }

    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let mut cfg: Self = toml::from_str(text)?;
        cfg.normalize();
        Ok(cfg)
    }

    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let content = self.to_toml_string()?;
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp_path = PathBuf::from(tmp_os);
        std::fs::write(&tmp_path, content.as_bytes())?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(ConfigError::Io(err));
        }
        Ok(())
    }

    pub fn normalize(&mut self) {
        self.general.monitor_time_span_ms = self.general.monitor_time_span_ms.clamp(200, 30_000);
        self.main_wnd.transparency = self.main_wnd.transparency.clamp(10, 100);
        self.taskbar.clamp_margins();
        self.panel.clamp_values();
    }

    pub fn hardware_items(&self) -> HardwareItems {
        HardwareItems(self.general.hardware_monitor_item)
    }

    pub fn display_item_set(&self) -> DisplayItemSet {
        DisplayItemSet::from_bitmask(self.taskbar.display_item_mask)
    }

    pub fn set_display_item_set(&mut self, set: &DisplayItemSet) {
        self.taskbar.display_item_mask = set.to_bitmask();
    }

    pub fn taskbar_item_order(&self, plugin_ids: &[String]) -> ItemOrderHelper {
        let mut helper = ItemOrderHelper {
            order: self.taskbar.item_order.clone(),
        };
        helper.normalize(DisplayItem::COUNT + plugin_ids.len());
        helper
    }

    pub fn taskbar_label(&self, item: DisplayItem) -> String {
        self.taskbar
            .display_strings
            .get(item.ini_key_name())
            .cloned()
            .unwrap_or_else(|| item.default_label(false).to_string())
    }

    pub fn main_wnd_label(&self, item: DisplayItem) -> String {
        self.main_wnd
            .display_strings
            .get(item.ini_key_name())
            .cloned()
            .unwrap_or_else(|| item.default_label(true).to_string())
    }
}

pub fn default_display_strings(is_main_window: bool) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for item in DisplayItem::ALL {
        map.insert(
            item.ini_key_name().to_string(),
            item.default_label(is_main_window).to_string(),
        );
    }
    map
}

pub fn default_config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("rustyfiles-traffic-monitor");
    }
    PathBuf::from(".")
}

pub fn resolve_config_dir(cli_override: Option<&Path>) -> PathBuf {
    if let Some(p) = cli_override {
        return p.to_path_buf();
    }
    if let Some(env_dir) = std::env::var_os("TRAFFICMONITOR_CONFIG_DIR")
        && !env_dir.is_empty()
    {
        return PathBuf::from(env_dir);
    }
    default_config_dir()
}

pub fn detect_legacy_ini_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let p = PathBuf::from(appdata)
            .join("TrafficMonitor")
            .join("config.ini");
        if p.exists() {
            out.push(p);
        }
    }
    let d_drive = PathBuf::from(r"D:\TrafficMonitor\config.ini");
    if d_drive.exists() && !out.contains(&d_drive) {
        out.push(d_drive);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_config_defaults_and_toml_roundtrip() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.panel.left_gap, 12);
        assert_eq!(cfg.panel.corner_radius, 12);
        assert_eq!(cfg.panel.opacity, 0xD0);
        assert_eq!(cfg.panel.dock_anchor, DockAnchor::Auto);
        assert_eq!(cfg.taskbar.display_item_mask, 47);

        let dir = std::env::temp_dir().join("tm_config_app_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.toml");
        let _ = std::fs::remove_file(&path);

        cfg.save_atomic(&path).unwrap();
        let loaded = AppConfig::load_or_default(&path).unwrap();
        assert_eq!(cfg, loaded);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

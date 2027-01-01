use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tm_core::{
    AlertConfig, ColorRef, CpuMethod, DisplayItem, DisplayItemSet, DoubleClickAction,
    DriveSpaceDisplay, FontInfo, HardwareItems, HistoryTrafficViewType, ItemOrderHelper,
    MemoryDisplay, PublicFormatSettings, SpeedUnit, TaskbarItemColor,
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
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMaterial {
    #[default]
    Acrylic,
    Mica,
    Plain,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcrylicBlur {
    Off,
    #[default]
    Light,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
    pub material: WindowMaterial,
    pub acrylic_blur: AcrylicBlur,
    /// Acrylic tint opacity percentage (`20..=95`).
    pub tint_opacity: u8,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            material: WindowMaterial::Acrylic,
            acrylic_blur: AcrylicBlur::Light,
            tint_opacity: 52,
        }
    }
}

impl AppearanceConfig {
    pub fn clamp_values(&mut self) {
        self.tint_opacity = self.tint_opacity.clamp(20, 95);
    }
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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelPlacementMode {
    /// Embedded natively inside RustyFiles Dock slot `1..=6` (with fallback to edge/taskbar when Dock is absent).
    #[default]
    Dock,
    /// Detached standalone bar snapped to a screen edge (`top`/`bottom`/`left`/`right`).
    EdgeSnap,
    /// Free-flow draggable HUD placed anywhere inside the monitor work area (never overlaps taskbar).
    FreeFlow,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLayer {
    /// Always floats above normal application windows (`HWND_TOPMOST`).
    #[default]
    AlwaysOnTop,
    /// Regular Z-order alongside normal desktop windows (`HWND_NOTOPMOST`).
    Normal,
    /// Pinned directly on the desktop behind normal windows (Rainmeter-style, survives Win+D).
    Desktop,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorBackend {
    /// Automatically uses LibreHardwareMonitor helper (if available) merged with native OS/vendor sensors.
    #[default]
    Auto,
    /// Prefer LibreHardwareMonitor helper + external LHM/HWiNFO telemetry.
    LibreHardwareMonitor,
    /// Pure native OS/vendor sensors only (NVML, AMD ADL, Storage WMI/IOCTL, ACPI/hwmon; never spawns helper).
    Native,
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
    pub sensor_backend: SensorBackend,
    /// Logical drives selected for storage capacity display (e.g. `["C:", "D:"]`).
    /// Empty means automatically show the primary fixed drive (or all fixed drives in tooltip).
    pub selected_drives: Vec<String>,
    pub drive_space_display: DriveSpaceDisplay,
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
            sensor_backend: SensorBackend::Auto,
            selected_drives: Vec::new(),
            drive_space_display: DriveSpaceDisplay::Percentage,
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
    pub window_layer: WindowLayer,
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
            window_layer: WindowLayer::AlwaysOnTop,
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
    /// Internal schema flag so configs that reused `show_taskbar_wnd` as the HUD/Dock
    /// master switch migrate once: keep HUD/Dock, restore the taskbar window switch.
    #[serde(default = "default_taskbar_wnd_schema_missing")]
    pub taskbar_wnd_schema: bool,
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
            taskbar_wnd_schema: true,
            show_taskbar_wnd: false,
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
                name: "Segoe UI".to_string(),
                size: 9,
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
            tbar_wnd_on_left: false,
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
            auto_adapt_light_theme: true,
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

fn default_v2_missing() -> bool {
    false
}

fn default_taskbar_wnd_schema_missing() -> bool {
    false
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelConfig {
    /// Internal schema flag so legacy configs lacking `enable_dock` / `enable_standalone`
    /// migrate cleanly once on load.
    #[serde(default = "default_v2_missing")]
    pub display_mode_v2: bool,
    /// Independently enable RustyFiles Dock integration (`true` streams to Dock slot `1..=6`).
    pub enable_dock: bool,
    /// Independently enable the unified Standalone HUD window (works alongside or without Dock).
    pub enable_standalone: bool,
    pub left_gap: i32,
    pub corner_radius: i32,
    pub opacity: u8,
    pub dock_anchor: DockAnchor,
    /// Wire Dock slot (`0` when Dock is disabled; `1..=6` when Dock is enabled).
    pub slot: u8,
    /// Preferred RustyFiles Dock slot `1..=6` remembered across Dock toggles.
    pub dock_slot: u8,
    /// Standalone HUD placement mode (`FreeFlow` = drag freely anywhere; `EdgeSnap` = edge anchor).
    pub placement_mode: PanelPlacementMode,
    /// Standalone HUD Z-order (`AlwaysOnTop`, `Normal`, or Rainmeter-style `Desktop`).
    pub window_layer: WindowLayer,
    /// Saved Free-Flow desktop coordinates (`-1, -1` = auto-place cleanly on primary monitor).
    pub free_x: i32,
    pub free_y: i32,
    /// Persistent Windows display device ID (e.g. `\\.\DISPLAY1`) that last hosted the HUD.
    /// If missing after restart/crash/monitor change, HUD automatically recovers onto an active screen.
    pub monitor_id: String,
    /// Offset relative to `monitor_id`'s work-area origin (`-1` = unset).
    pub free_rel_x: i32,
    pub free_rel_y: i32,
    /// Work-area dimensions of `monitor_id` when position was saved (for DPI/resolution recovery).
    pub monitor_work_w: i32,
    pub monitor_work_h: i32,
    /// Unified Standalone HUD behaviors (merged from legacy Floating Window):
    pub lock_position: bool,
    pub mouse_penetrate: bool,
    pub hide_when_fullscreen: bool,
    pub show_more_info: bool,
    /// Standalone HUD custom TrafficMonitor skin (empty = built-in DeskKeep Fluent card).
    pub skin_selected: String,
    pub skin_auto_adapt: bool,
    pub skin_name_dark_mode: String,
    pub skin_name_light_mode: String,
    pub monitor: u32,
    pub edge: String,
    pub alignment: String,
    pub gap_from_island: i32,
    pub vertical_inset: i32,
    /// Fallback acrylic tint RGB (`0x00RRGGBB`, default `0x003D2F26` from Windhawk mod).
    pub acrylic_tint_rgb: u32,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            display_mode_v2: true,
            enable_dock: true,
            enable_standalone: false,
            left_gap: 12,
            corner_radius: 12,
            opacity: 0xD0,
            dock_anchor: DockAnchor::Auto,
            slot: 1,
            dock_slot: 1,
            placement_mode: PanelPlacementMode::FreeFlow,
            window_layer: WindowLayer::AlwaysOnTop,
            free_x: -1,
            free_y: -1,
            monitor_id: String::new(),
            free_rel_x: -1,
            free_rel_y: -1,
            monitor_work_w: 0,
            monitor_work_h: 0,
            lock_position: false,
            mouse_penetrate: false,
            hide_when_fullscreen: true,
            show_more_info: false,
            skin_selected: String::new(),
            skin_auto_adapt: false,
            skin_name_dark_mode: String::new(),
            skin_name_light_mode: String::new(),
            monitor: 0,
            edge: "auto".into(),
            alignment: "left".into(),
            gap_from_island: 8,
            vertical_inset: 4,
            acrylic_tint_rgb: 0x003D_2F26,
        }
    }
}

impl PanelConfig {
    /// Clears all saved Free-Flow coordinates and monitor affinity so the Standalone HUD
    /// restores to a guaranteed-visible position on the primary monitor.
    pub fn reset_position(&mut self) {
        self.free_x = -1;
        self.free_y = -1;
        self.free_rel_x = -1;
        self.free_rel_y = -1;
        self.monitor_id.clear();
        self.monitor_work_w = 0;
        self.monitor_work_h = 0;
        self.monitor = 0;
    }

    /// Independently toggles RustyFiles Dock integration without affecting `enable_standalone`.
    pub fn set_dock_enabled(&mut self, enabled: bool) {
        self.display_mode_v2 = true;
        self.enable_dock = enabled;
        if self.dock_slot == 0 || self.dock_slot > 6 {
            self.dock_slot = 1;
        }
        self.slot = if enabled { self.dock_slot } else { 0 };
    }

    /// Independently toggles the Standalone HUD and resets its saved position whenever toggled,
    /// guaranteeing the HUD is always immediately visible even if monitors changed while hidden.
    pub fn set_standalone_enabled(&mut self, enabled: bool) {
        self.display_mode_v2 = true;
        if self.enable_standalone != enabled {
            self.enable_standalone = enabled;
            self.reset_position();
        }
        if enabled && self.placement_mode == PanelPlacementMode::Dock {
            self.placement_mode = PanelPlacementMode::FreeFlow;
        }
    }

    /// Returns the active RustyFiles Dock wire slot (`1..=6`) when Dock is enabled, else `0`.
    pub fn effective_dock_slot(&self) -> u8 {
        if self.enable_dock && self.slot > 0 {
            self.slot.clamp(1, 6)
        } else if self.enable_dock {
            self.dock_slot.clamp(1, 6)
        } else {
            0
        }
    }

    pub fn clamp_values(&mut self) {
        self.left_gap = self.left_gap.clamp(0, 100);
        self.corner_radius = self.corner_radius.clamp(0, 24);
        self.opacity = self.opacity.clamp(32, 240);
        self.gap_from_island = self.gap_from_island.clamp(0, 100);
        self.vertical_inset = self.vertical_inset.clamp(0, 20);
        if self.slot > 6 {
            self.slot = 1;
        }
        if self.dock_slot == 0 || self.dock_slot > 6 {
            self.dock_slot = if (1..=6).contains(&self.slot) {
                self.slot
            } else {
                1
            };
        }
        if self.display_mode_v2 {
            if self.enable_dock {
                if self.slot == 0 {
                    // Explicit `slot = 0` mutation switches dock off and standalone on.
                    self.enable_dock = false;
                    self.enable_standalone = true;
                } else {
                    self.dock_slot = self.slot;
                }
            } else {
                self.slot = 0;
            }
            if self.enable_standalone && self.placement_mode == PanelPlacementMode::Dock {
                self.placement_mode = PanelPlacementMode::FreeFlow;
            }
        }
    }

    /// Standalone HUD placement mode (`FreeFlow` or `EdgeSnap`).
    pub fn effective_standalone_mode(&self) -> PanelPlacementMode {
        if self.placement_mode == PanelPlacementMode::EdgeSnap {
            PanelPlacementMode::EdgeSnap
        } else {
            PanelPlacementMode::FreeFlow
        }
    }

    pub fn effective_placement_mode(&self) -> PanelPlacementMode {
        if self.enable_standalone {
            self.effective_standalone_mode()
        } else if self.enable_dock && self.slot > 0 {
            PanelPlacementMode::Dock
        } else if self.slot == 0 {
            self.effective_standalone_mode()
        } else {
            PanelPlacementMode::Dock
        }
    }

    /// Returns `(segment, at_end)` where `segment` is `0` = Left, `1` = Center, `2` = Right.
    pub fn dock_slot_parts(&self) -> (u8, bool) {
        let s = if (1..=6).contains(&self.slot) {
            self.slot
        } else {
            self.dock_slot.clamp(1, 6)
        };
        match s {
            4 => (0, true),
            5 => (1, false),
            2 => (1, true),
            6 => (2, false),
            3 => (2, true),
            _ => (0, false),
        }
    }

    /// Maps `(segment, at_end)` to wire slot `1..=6` (keeping `1, 2, 3` backward-compatible)
    /// without disabling an independently enabled Standalone HUD.
    pub fn set_dock_slot(&mut self, segment: u8, at_end: bool) {
        self.display_mode_v2 = true;
        self.enable_dock = true;
        let wire = match (segment.min(2), at_end) {
            (0, false) => 1,
            (0, true) => 4,
            (1, false) => 5,
            (1, true) => 2,
            (_, false) => 6,
            (_, true) => 3,
        };
        self.dock_slot = wire;
        self.slot = wire;
    }

    pub fn slot_label(&self) -> &'static str {
        let dock_on = self.enable_dock && self.slot > 0;
        if dock_on && self.enable_standalone {
            return "Dock + Standalone HUD";
        }
        if dock_on {
            return match self.slot {
                1 => "Dock · Left Start",
                4 => "Dock · Left End",
                5 => "Dock · Center Start",
                2 => "Dock · Center End",
                6 => "Dock · Right Start",
                3 => "Dock · Right End",
                _ => "Dock",
            };
        }
        if self.enable_standalone {
            return match self.effective_standalone_mode() {
                PanelPlacementMode::FreeFlow => match self.window_layer {
                    WindowLayer::Desktop => "Free-Flow · Desktop",
                    WindowLayer::Normal => "Free-Flow · Normal",
                    WindowLayer::AlwaysOnTop => "Free-Flow · On Top",
                },
                PanelPlacementMode::EdgeSnap | PanelPlacementMode::Dock => "Standalone",
            };
        }
        if self.enable_dock && self.slot == 0 {
            return "Standalone";
        }
        "Tray Only"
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
    /// Only for trusted legacy plugins that require native window handles.
    pub in_process: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub appearance: AppearanceConfig,
    pub general: GeneralConfig,
    pub connection: ConnectionConfig,
    pub main_wnd: MainWndConfig,
    pub taskbar: TaskbarConfig,
    pub panel: PanelConfig,
    pub history: HistoryConfig,
    pub alerts: AlertConfig,
    pub plugins: PluginsConfig,
    pub providers: crate::Providers,
    pub debug_log: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            appearance: AppearanceConfig::default(),
            general: GeneralConfig::default(),
            connection: ConnectionConfig::default(),
            main_wnd: MainWndConfig::default(),
            taskbar: TaskbarConfig::default(),
            panel: PanelConfig::default(),
            history: HistoryConfig::default(),
            alerts: AlertConfig::default(),
            plugins: PluginsConfig::default(),
            providers: crate::Providers::default(),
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
        self.appearance.clamp_values();
        self.general.monitor_time_span_ms = self.general.monitor_time_span_ms.clamp(200, 30_000);
        self.main_wnd.transparency = self.main_wnd.transparency.clamp(10, 100);
        if !self.main_wnd.always_on_top && self.main_wnd.window_layer == WindowLayer::AlwaysOnTop {
            self.main_wnd.window_layer = WindowLayer::Normal;
        }
        self.main_wnd.always_on_top = self.main_wnd.window_layer == WindowLayer::AlwaysOnTop;
        self.taskbar.clamp_margins();

        // One-time seamless migration from legacy config files lacking `display_mode_v2`.
        if !self.panel.display_mode_v2 {
            let legacy_dock = self.panel.slot >= 1
                && self.panel.placement_mode != PanelPlacementMode::EdgeSnap
                && self.panel.edge == "auto";
            let legacy_standalone = (self.panel.slot == 0
                || self.panel.placement_mode == PanelPlacementMode::EdgeSnap
                || self.panel.edge != "auto")
                || !self.main_wnd.hide_main_window;
            self.panel.enable_dock = legacy_dock;
            self.panel.enable_standalone = legacy_standalone;
            self.panel.dock_slot = if (1..=6).contains(&self.panel.slot) {
                self.panel.slot
            } else {
                1
            };
            if self.panel.placement_mode == PanelPlacementMode::Dock {
                self.panel.placement_mode = if self.panel.edge != "auto" && self.panel.slot == 0 {
                    PanelPlacementMode::EdgeSnap
                } else {
                    PanelPlacementMode::FreeFlow
                };
            }
            self.panel.lock_position |= self.main_wnd.lock_window_pos;
            self.panel.mouse_penetrate |= self.main_wnd.mouse_penetrate;
            self.panel.hide_when_fullscreen = self.main_wnd.hide_main_wnd_when_fullscreen;
            self.panel.show_more_info |= self.main_wnd.show_more_info;
            if self.panel.skin_selected.is_empty() && !self.main_wnd.skin_selected.is_empty() {
                self.panel.skin_selected = self.main_wnd.skin_selected.clone();
                self.panel.skin_auto_adapt = self.main_wnd.skin_auto_adapt;
                self.panel.skin_name_dark_mode = self.main_wnd.skin_name_dark_mode.clone();
                self.panel.skin_name_light_mode = self.main_wnd.skin_name_light_mode.clone();
            }
            self.panel.display_mode_v2 = true;
        }

        // One-time migration: older TOML reused `show_taskbar_wnd` as the HUD/Dock master switch.
        // Keep HUD/Dock visibility, and leave the restored taskbar window off.
        if !self.taskbar.taskbar_wnd_schema {
            if !self.taskbar.show_taskbar_wnd {
                self.panel.enable_dock = false;
                self.panel.enable_standalone = false;
            }
            self.taskbar.show_taskbar_wnd = false;
            self.taskbar.taskbar_wnd_schema = true;
        }
        self.panel.clamp_values();
    }

    /// Resolves effective theme/material look combining RustyFiles `look.json` with user's Appearance settings.
    pub fn effective_look(&self, base: &crate::LookConfig) -> crate::LookConfig {
        let mut out = base.clone();
        match self.appearance.theme {
            ThemeMode::Auto => {}
            ThemeMode::Dark => out.theme = "dark".to_string(),
            ThemeMode::Light => out.theme = "light".to_string(),
        }
        out.material = match self.appearance.material {
            WindowMaterial::Acrylic => crate::LookMaterial::Acrylic,
            WindowMaterial::Mica => crate::LookMaterial::Mica,
            WindowMaterial::Plain => crate::LookMaterial::Solid,
        };
        if out.is_dark() {
            out.colors.window = if self.appearance.material == WindowMaterial::Plain {
                "#1A1C1E".to_string()
            } else {
                "#121416".to_string()
            };
            out.colors.card = "#202327".to_string();
            out.colors.content = "#24272B".to_string();
            out.colors.border = "#2E3238".to_string();
            out.colors.text = "#E2E2E5".to_string();
            out.colors.text_secondary = "#A6ACB3".to_string();
            out.accent = "#6E95B8".to_string();
        } else {
            out.colors.window = "#F9F9FC".to_string();
            out.colors.card = "#FFFFFF".to_string();
            out.colors.content = "#EEEDF0".to_string();
            out.colors.border = "#C2C7CE".to_string();
            out.colors.text = "#1A1C1E".to_string();
            out.colors.text_secondary = "#42474D".to_string();
            out.accent = "#3A6282".to_string();
        }
        out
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
    if cfg!(target_os = "linux") {
        return std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
            })
            .join("traffic-monitor");
    }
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
    if let Some(env_path) = std::env::var_os("TRAFFICMONITOR_LEGACY_INI")
        && !env_path.is_empty()
    {
        let p = PathBuf::from(env_path);
        if p.exists() {
            out.push(p);
        }
    }
    for env_key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(env_key) {
            let p = PathBuf::from(base).join("TrafficMonitor").join("config.ini");
            if p.exists() && !out.contains(&p) {
                out.push(p);
            }
        }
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
        assert!(!cfg.taskbar.show_taskbar_wnd);
        assert!(!cfg.taskbar.tbar_wnd_on_left);
        assert!(cfg.taskbar.taskbar_wnd_schema);

        let dir = std::env::temp_dir().join("tm_config_app_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.toml");
        let _ = std::fs::remove_file(&path);

        cfg.save_atomic(&path).unwrap();
        let loaded = AppConfig::load_or_default(&path).unwrap();
        assert_eq!(cfg, loaded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_show_taskbar_wnd_master_migrates_without_enabling_taskbar_window() {
        let toml = r#"
version = 1

[taskbar]
show_taskbar_wnd = true

[panel]
display_mode_v2 = true
enable_dock = true
enable_standalone = true
slot = 1
"#;
        let cfg = AppConfig::from_toml_str(toml).unwrap();
        assert!(cfg.taskbar.taskbar_wnd_schema);
        assert!(
            !cfg.taskbar.show_taskbar_wnd,
            "legacy HUD master flag must not turn on the restored taskbar window"
        );
        assert!(cfg.panel.enable_dock);
        assert!(cfg.panel.enable_standalone);
    }

    #[test]
    fn legacy_hidden_master_keeps_hud_and_dock_off() {
        let toml = r#"
version = 1

[taskbar]
show_taskbar_wnd = false

[panel]
display_mode_v2 = true
enable_dock = true
enable_standalone = true
slot = 1
"#;
        let cfg = AppConfig::from_toml_str(toml).unwrap();
        assert!(!cfg.taskbar.show_taskbar_wnd);
        assert!(!cfg.panel.enable_dock);
        assert!(!cfg.panel.enable_standalone);
    }
}

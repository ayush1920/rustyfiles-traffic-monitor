use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// All 14 built-in display items (`0..=12` match `TrafficMonitor/DisplayItem.h` `TDI_UP`..`TDI_TODAY_TRAFFIC`;
/// `13` extends with logical drive storage capacity monitoring).
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DisplayItem {
    Up = 0,
    Down = 1,
    Cpu = 2,
    Memory = 3,
    GpuUsage = 4,
    CpuTemp = 5,
    GpuTemp = 6,
    HddTemp = 7,
    MainBoardTemp = 8,
    HddUsage = 9,
    TotalSpeed = 10,
    CpuFreq = 11,
    TodayTraffic = 12,
    DriveSpace = 13,
}

impl DisplayItem {
    pub const COUNT: usize = 14;
    pub const LEGACY_COUNT: usize = 13;

    pub const ALL: [DisplayItem; 14] = [
        DisplayItem::Up,
        DisplayItem::Down,
        DisplayItem::Cpu,
        DisplayItem::Memory,
        DisplayItem::GpuUsage,
        DisplayItem::CpuTemp,
        DisplayItem::GpuTemp,
        DisplayItem::HddTemp,
        DisplayItem::MainBoardTemp,
        DisplayItem::HddUsage,
        DisplayItem::TotalSpeed,
        DisplayItem::CpuFreq,
        DisplayItem::TodayTraffic,
        DisplayItem::DriveSpace,
    ];

    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Up),
            1 => Some(Self::Down),
            2 => Some(Self::Cpu),
            3 => Some(Self::Memory),
            4 => Some(Self::GpuUsage),
            5 => Some(Self::CpuTemp),
            6 => Some(Self::GpuTemp),
            7 => Some(Self::HddTemp),
            8 => Some(Self::MainBoardTemp),
            9 => Some(Self::HddUsage),
            10 => Some(Self::TotalSpeed),
            11 => Some(Self::CpuFreq),
            12 => Some(Self::TodayTraffic),
            13 => Some(Self::DriveSpace),
            _ => None,
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    /// Bitmask value matching `tbar_display_item` (`1 << index`).
    pub const fn bit(self) -> u32 {
        1u32 << (self as u32)
    }

    /// INI key name matching `CommonDisplayItem::GetItemIniKeyName()`.
    pub const fn ini_key_name(self) -> &'static str {
        match self {
            Self::Up => "up_string",
            Self::Down => "down_string",
            Self::Cpu => "cpu_string",
            Self::Memory => "memory_string",
            Self::GpuUsage => "gpu_string",
            Self::CpuTemp => "cpu_temp_string",
            Self::GpuTemp => "gpu_temp_string",
            Self::HddTemp => "hdd_temp_string",
            Self::MainBoardTemp => "main_board_temp_string",
            Self::HddUsage => "hdd_string",
            Self::TotalSpeed => "total_speed_string",
            Self::CpuFreq => "cpu_freq_string",
            Self::TodayTraffic => "today_traffic_string",
            Self::DriveSpace => "drive_space_string",
        }
    }

    /// XML node name matching `CSkinFile::GetDisplayItemXmlNodeName()`.
    pub const fn xml_node_name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::GpuUsage => "gpu",
            Self::CpuTemp => "cpu_temperature",
            Self::GpuTemp => "gpu_temperature",
            Self::HddTemp => "hdd_temperature",
            Self::MainBoardTemp => "main_board_temperature",
            Self::HddUsage => "hdd",
            Self::TotalSpeed => "total_speed",
            Self::CpuFreq => "cpu_freq",
            Self::TodayTraffic => "today_traffic",
            Self::DriveSpace => "drive_space",
        }
    }

    pub fn from_xml_node_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.xml_node_name() == name)
    }

    /// Default label text matching `CommonDisplayItem::DefaultString(is_main_window)`.
    pub const fn default_label(self, is_main_window: bool) -> &'static str {
        match self {
            Self::Up => {
                if is_main_window {
                    "Upload: "
                } else {
                    "↑: "
                }
            }
            Self::Down => {
                if is_main_window {
                    "Download: "
                } else {
                    "↓: "
                }
            }
            Self::TotalSpeed => "↑↓: ",
            Self::TodayTraffic => "Traffic used: ",
            Self::Cpu | Self::CpuTemp => "CPU: ",
            Self::CpuFreq => "CPU Freq: ",
            Self::Memory => "Memory: ",
            Self::GpuUsage | Self::GpuTemp => "GPU: ",
            Self::HddTemp | Self::HddUsage => "HDD: ",
            Self::MainBoardTemp => "MBD: ",
            Self::DriveSpace => {
                if is_main_window {
                    "Drive: "
                } else {
                    ""
                }
            }
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Up => "Upload",
            Self::Down => "Download",
            Self::Cpu => "CPU Usage",
            Self::Memory => "Memory Usage",
            Self::GpuUsage => "GPU Usage",
            Self::CpuTemp => "CPU Temperature",
            Self::GpuTemp => "GPU Temperature",
            Self::HddTemp => "HDD Temperature",
            Self::MainBoardTemp => "Mainboard Temperature",
            Self::HddUsage => "HDD I/O Usage",
            Self::TotalSpeed => "Total Net Speed",
            Self::CpuFreq => "CPU Frequency",
            Self::TodayTraffic => "Today's Traffic",
            Self::DriveSpace => "Drive Space",
        }
    }

    pub const fn is_temperature(self) -> bool {
        matches!(
            self,
            Self::CpuTemp | Self::GpuTemp | Self::HddTemp | Self::MainBoardTemp
        )
    }

    pub const fn required_hardware(self) -> Option<u32> {
        match self {
            Self::CpuTemp => Some(HardwareItems::CPU),
            Self::GpuTemp => Some(HardwareItems::GPU),
            Self::HddTemp => Some(HardwareItems::HDD),
            Self::MainBoardTemp => Some(HardwareItems::MAINBOARD),
            _ => None,
        }
    }
}

/// Bitmask set of `DisplayItem` matching `DisplayItemSet` (`tbar_display_item`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayItemSet {
    pub items: BTreeSet<DisplayItem>,
}

impl Default for DisplayItemSet {
    fn default() -> Self {
        let mut items = BTreeSet::new();
        items.insert(DisplayItem::Up);
        items.insert(DisplayItem::Down);
        Self { items }
    }
}

impl DisplayItemSet {
    pub fn empty() -> Self {
        Self {
            items: BTreeSet::new(),
        }
    }

    pub fn from_items<I: IntoIterator<Item = DisplayItem>>(iter: I) -> Self {
        Self {
            items: iter.into_iter().collect(),
        }
    }

    pub fn add(&mut self, item: DisplayItem) {
        self.items.insert(item);
    }

    pub fn remove(&mut self, item: DisplayItem) {
        self.items.remove(&item);
    }

    pub fn contains(&self, item: DisplayItem) -> bool {
        self.items.contains(&item)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn to_bitmask(&self) -> u32 {
        self.items.iter().fold(0u32, |acc, item| acc | item.bit())
    }

    pub fn from_bitmask(value: u32) -> Self {
        let mut items = BTreeSet::new();
        for item in DisplayItem::ALL {
            if (value & item.bit()) != 0 {
                items.insert(item);
            }
        }
        Self { items }
    }
}

/// Built-in or plugin display item identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CommonDisplayItem {
    BuiltIn(DisplayItem),
    Plugin(String),
}

/// Hardware monitoring enable bitmask (`HI_CPU`..`HI_MBD` in `CommonData.h`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareItems(pub u32);

impl HardwareItems {
    pub const CPU: u32 = 1 << 0;
    pub const GPU: u32 = 1 << 1;
    pub const HDD: u32 = 1 << 2;
    pub const MAINBOARD: u32 = 1 << 3;

    pub const fn is_enabled(self, flag: u32) -> bool {
        (self.0 & flag) != 0
    }

    pub fn set_enabled(&mut self, flag: u32, enabled: bool) {
        if enabled {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }
}

/// Maps `item_order` indices (`0..=12` built-in, `>= 13` plugins) matching `CTaskbarItemOrderHelper`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemOrderHelper {
    pub order: Vec<usize>,
}

impl ItemOrderHelper {
    pub fn from_string(s: &str, total_items: usize) -> Self {
        let mut order = Vec::new();
        for part in s.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(idx) = trimmed.parse::<usize>() {
                order.push(idx);
            }
        }
        let mut helper = Self { order };
        helper.normalize(total_items);
        helper
    }

    pub fn to_ini_string(&self) -> String {
        self.order
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn normalize(&mut self, total_items: usize) {
        let mut seen = vec![false; total_items];
        self.order.retain(|&idx| {
            if idx < total_items && !seen[idx] {
                seen[idx] = true;
                true
            } else {
                false
            }
        });
        for (idx, was_seen) in seen.into_iter().enumerate() {
            if !was_seen {
                self.order.push(idx);
            }
        }
    }

    pub fn resolve(
        &self,
        plugin_ids: &[String],
        hardware_mask: Option<HardwareItems>,
    ) -> Vec<CommonDisplayItem> {
        let total = DisplayItem::COUNT + plugin_ids.len();
        let mut normalized = self.clone();
        normalized.normalize(total);

        let mut out = Vec::with_capacity(total);
        for idx in normalized.order {
            if let Some(builtin) = DisplayItem::from_index(idx) {
                if let (Some(mask), Some(req)) = (hardware_mask, builtin.required_hardware()) {
                    if !mask.is_enabled(req) {
                        continue;
                    }
                }
                out.push(CommonDisplayItem::BuiltIn(builtin));
            } else {
                let plugin_idx = idx - DisplayItem::COUNT;
                if let Some(id) = plugin_ids.get(plugin_idx) {
                    out.push(CommonDisplayItem::Plugin(id.clone()));
                }
            }
        }
        out
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedUnit {
    #[default]
    Auto = 0,
    KBps = 1,
    MBps = 2,
}

impl SpeedUnit {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::KBps,
            2 => Self::MBps,
            _ => Self::Auto,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryDisplay {
    #[default]
    UsagePercentage = 0,
    MemoryUsed = 1,
    MemoryAvailable = 2,
}

impl MemoryDisplay {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::MemoryUsed,
            2 => Self::MemoryAvailable,
            _ => Self::UsagePercentage,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuMethod {
    CpuTime = 0,
    #[default]
    Pdh = 1,
}

impl CpuMethod {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::CpuTime,
            _ => Self::Pdh,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoubleClickAction {
    #[default]
    ConnectionInfo = 0,
    HistoryTraffic = 1,
    ShowMoreInfo = 2,
    Options = 3,
    TaskManager = 4,
    SpecificApp = 5,
    ChangeSkin = 6,
    None = 7,
}

impl DoubleClickAction {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::HistoryTraffic,
            2 => Self::ShowMoreInfo,
            3 => Self::Options,
            4 => Self::TaskManager,
            5 => Self::SpecificApp,
            6 => Self::ChangeSkin,
            7 => Self::None,
            _ => Self::ConnectionInfo,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryTrafficViewType {
    #[default]
    Day = 0,
    Week = 1,
    Month = 2,
    Quarter = 3,
    Year = 4,
}

impl HistoryTrafficViewType {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Week,
            2 => Self::Month,
            3 => Self::Quarter,
            4 => Self::Year,
            _ => Self::Day,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Win32 `COLORREF` (`0x00BBGGRR`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorRef(pub u32);

impl ColorRef {
    pub const BLACK: Self = Self(0x0000_0000);
    pub const WHITE: Self = Self(0x00FF_FFFF);

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
    }

    pub const fn r(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    pub const fn b(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    pub const fn to_rgb(self) -> (u8, u8, u8) {
        (self.r(), self.g(), self.b())
    }

    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r(), self.g(), self.b())
    }

    pub fn from_hex_rgb(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self::from_rgb(r, g, b))
    }

    pub const fn to_argb(self, alpha: u8) -> u32 {
        ((alpha as u32) << 24) | ((self.r() as u32) << 16) | ((self.g() as u32) << 8) | (self.b() as u32)
    }

    /// Approximate brightness matching `SkinFile.cpp` (`(R + G + B) / 2 >= 128`).
    pub const fn is_bright_trafficmonitor(self) -> bool {
        (self.r() as u32 + self.g() as u32 + self.b() as u32) / 2 >= 128
    }
}

impl From<u32> for ColorRef {
    fn from(v: u32) -> Self {
        Self(v & 0x00FF_FFFF)
    }
}

impl From<ColorRef> for u32 {
    fn from(c: ColorRef) -> Self {
        c.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarItemColor {
    pub label: ColorRef,
    pub value: ColorRef,
}

impl Default for TaskbarItemColor {
    fn default() -> Self {
        Self {
            label: ColorRef::WHITE,
            value: ColorRef::WHITE,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontInfo {
    pub name: String,
    pub size: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike_out: bool,
}

impl Default for FontInfo {
    fn default() -> Self {
        Self {
            name: "Segoe UI".to_string(),
            size: 9,
            bold: false,
            italic: false,
            underline: false,
            strike_out: false,
        }
    }
}

impl FontInfo {
    pub const fn from_style_bits(name: String, size: i32, style: u32) -> Self {
        Self {
            name,
            size,
            bold: (style & 1) != 0,
            italic: (style & 2) != 0,
            underline: (style & 4) != 0,
            strike_out: (style & 8) != 0,
        }
    }

    pub const fn style_bits(&self) -> u32 {
        (self.bold as u32)
            | ((self.italic as u32) << 1)
            | ((self.underline as u32) << 2)
            | ((self.strike_out as u32) << 3)
    }
}

/// Formatting settings subset shared between main window and taskbar/panel formatting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicFormatSettings {
    pub speed_short_mode: bool,
    pub separate_value_unit_with_space: bool,
    pub memory_display: MemoryDisplay,
    pub unit_byte: bool,
    pub speed_unit: SpeedUnit,
    pub hide_unit: bool,
    pub hide_percent: bool,
}

impl Default for PublicFormatSettings {
    fn default() -> Self {
        Self {
            speed_short_mode: false,
            separate_value_unit_with_space: true,
            memory_display: MemoryDisplay::UsagePercentage,
            unit_byte: true,
            speed_unit: SpeedUnit::Auto,
            hide_unit: false,
            hide_percent: false,
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveSpaceDisplay {
    /// Percentage used (e.g. `72%`).
    #[default]
    Percentage = 0,
    /// Used / Total capacity (e.g. `340/476 GB`).
    UsedTotal = 1,
    /// Free space remaining (e.g. `136 GB free`).
    FreeSpace = 2,
}

impl DriveSpaceDisplay {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::UsedTotal,
            2 => Self::FreeSpace,
            _ => Self::Percentage,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Logical volume / mount storage capacity telemetry (`C:`, `D:`, `/`, `/home`, etc.).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveSpaceInfo {
    /// Drive letter on Windows (`"C:"`, `"D:"`) or mount point on Linux (`"/"`, `"/home"`).
    pub mount: String,
    /// Optional volume label (e.g. `"Windows"`, `"Data"`).
    pub label: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Storage fill percentage (`0..=100`).
    pub used_percent: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub name: String,
    pub description: String,
    pub friendly_name: String,
    pub ipv4_addresses: Vec<String>,
    pub ipv6_addresses: Vec<String>,
    pub mac_address: String,
    pub link_speed_bps: u64,
    pub is_up: bool,
    pub is_hardware: bool,
    pub is_loopback: bool,
    pub bytes_sent_total: u64,
    pub bytes_recv_total: u64,
}

/// Live system & network metrics snapshot produced by `tm-metrics` and consumed by `tm-plugin-host` and `tm-app`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorSnapshot {
    pub up_speed_bps: u64,
    pub down_speed_bps: u64,
    pub today_up_bytes: u64,
    pub today_down_bytes: u64,
    /// CPU usage in `0..=100`, or `-1` when unavailable.
    pub cpu_usage: i32,
    /// Memory usage in `0..=100`, or `-1` when unavailable.
    pub memory_usage: i32,
    pub used_memory_kb: u64,
    pub total_memory_kb: u64,
    pub available_memory_kb: u64,
    /// GPU usage in `0..=100`, or `-1` when unavailable.
    pub gpu_usage: i32,
    /// HDD/Disk usage in `0..=100`, or `-1` when unavailable.
    pub hdd_usage: i32,
    /// CPU temperature in °C (`<= 0.0` means unavailable).
    pub cpu_temperature: f32,
    /// GPU temperature in °C (`<= 0.0` means unavailable).
    pub gpu_temperature: f32,
    /// HDD temperature in °C (`<= 0.0` means unavailable).
    pub hdd_temperature: f32,
    /// Mainboard temperature in °C (`<= 0.0` means unavailable).
    pub main_board_temperature: f32,
    /// CPU frequency in GHz (`< 0.0` means unavailable).
    pub cpu_freq_ghz: f32,
    pub active_adapter_name: Option<String>,
    pub adapters: Vec<AdapterInfo>,
    #[serde(default)]
    pub drives: Vec<DriveSpaceInfo>,
    pub sample_interval_ms: u32,
}

impl Default for MonitorSnapshot {
    fn default() -> Self {
        Self {
            up_speed_bps: 0,
            down_speed_bps: 0,
            today_up_bytes: 0,
            today_down_bytes: 0,
            cpu_usage: -1,
            memory_usage: -1,
            used_memory_kb: 0,
            total_memory_kb: 0,
            available_memory_kb: 0,
            gpu_usage: -1,
            hdd_usage: -1,
            cpu_temperature: -1.0,
            gpu_temperature: -1.0,
            hdd_temperature: -1.0,
            main_board_temperature: -1.0,
            cpu_freq_ghz: -1.0,
            active_adapter_name: None,
            adapters: Vec::new(),
            drives: Vec::new(),
            sample_interval_ms: 1000,
        }
    }
}

impl MonitorSnapshot {
    pub fn total_speed_bps(&self) -> u64 {
        self.up_speed_bps.saturating_add(self.down_speed_bps)
    }

    pub fn today_total_bytes(&self) -> u64 {
        self.today_up_bytes.saturating_add(self.today_down_bytes)
    }

    pub fn cpu_temp_opt(&self) -> Option<f32> {
        (self.cpu_temperature > 0.0).then_some(self.cpu_temperature)
    }

    pub fn gpu_temp_opt(&self) -> Option<f32> {
        (self.gpu_temperature > 0.0).then_some(self.gpu_temperature)
    }

    pub fn hdd_temp_opt(&self) -> Option<f32> {
        (self.hdd_temperature > 0.0).then_some(self.hdd_temperature)
    }

    pub fn main_board_temp_opt(&self) -> Option<f32> {
        (self.main_board_temperature > 0.0).then_some(self.main_board_temperature)
    }

    pub fn cpu_freq_opt(&self) -> Option<f32> {
        (self.cpu_freq_ghz >= 0.0).then_some(self.cpu_freq_ghz)
    }

    /// Integer truncation matching `TrafficMonitorDlg.cpp` (`MonitorInfoRaw.cpu_freq`).
    pub fn cpu_freq_raw_i32(&self) -> i32 {
        if self.cpu_freq_ghz < 0.0 {
            -1
        } else {
            self.cpu_freq_ghz as i32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_item_bitmask_matches_config_ini() {
        // Legacy TrafficMonitor config.ini sample: tbar_display_item = 47 (0b101111 = Up, Down, Cpu, Memory, CpuTemp)
        let set = DisplayItemSet::from_bitmask(47);
        assert!(set.contains(DisplayItem::Up));
        assert!(set.contains(DisplayItem::Down));
        assert!(set.contains(DisplayItem::Cpu));
        assert!(set.contains(DisplayItem::Memory));
        assert!(!set.contains(DisplayItem::GpuUsage));
        assert!(set.contains(DisplayItem::CpuTemp));
        assert_eq!(set.to_bitmask(), 47);
    }

    #[test]
    fn item_order_helper_normalizes_and_maps_plugins() {
        let plugins = vec![
            "antigravity_argon".to_string(),
            "antigravity_claude".to_string(),
            "antigravity_gemini".to_string(),
        ];
        let total = DisplayItem::COUNT + plugins.len();
        let helper = ItemOrderHelper::from_string("0,1,14,999,1,15", total);
        assert_eq!(
            helper.order,
            vec![0, 1, 14, 15, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 16]
        );
        let resolved = helper.resolve(&plugins, Some(HardwareItems(HardwareItems::CPU)));
        assert_eq!(resolved[0], CommonDisplayItem::BuiltIn(DisplayItem::Up));
        assert_eq!(resolved[2], CommonDisplayItem::Plugin("antigravity_argon".into()));
        assert!(!resolved.contains(&CommonDisplayItem::BuiltIn(DisplayItem::GpuTemp)));
        assert!(resolved.contains(&CommonDisplayItem::BuiltIn(DisplayItem::CpuTemp)));
    }
}

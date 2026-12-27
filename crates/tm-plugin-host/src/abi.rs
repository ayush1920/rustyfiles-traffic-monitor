use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use tm_core::MonitorSnapshot;

/// Entrypoint exported by TrafficMonitor C++ plugin DLLs (`TMPluginGetInstance`).
pub type TMPluginGetInstanceFn = unsafe extern "C" fn() -> *mut ITMPluginRaw;

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MouseEventType {
    LeftClick = 0,
    RightClick = 1,
    DoubleClick = 2,
    WheelUp = 3,
    WheelDown = 4,
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MouseEventFlag {
    None = 0,
    TaskbarWnd = 1 << 0,
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyboardEventFlag {
    None = 0,
    TaskbarWnd = 1 << 0,
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OptionReturn {
    OptionChanged = 0,
    OptionUnchanged = 1,
    OptionNotProvided = 2,
}

impl OptionReturn {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::OptionChanged,
            1 => Self::OptionUnchanged,
            _ => Self::OptionNotProvided,
        }
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PluginInfoIndex {
    Name = 0,
    Description = 1,
    Author = 2,
    Copyright = 3,
    Version = 4,
    Url = 5,
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtendedInfoIndex {
    LabelTextColor = 0,
    ValueTextColor = 1,
    DrawTaskbarWnd = 2,
    MainWndNetSpeedShortMode = 3,
    MainWndSeparateWithSpace = 4,
    MainWndUnitByte = 5,
    MainWndUnitSelect = 6,
    MainWndNotShowUnit = 7,
    MainWndNotShowPercent = 8,
    TaskbarWndNetSpeedShortMode = 9,
    TaskbarWndSeparateWithSpace = 10,
    TaskbarWndValueRightAlign = 11,
    TaskbarWndNetSpeedWidth = 12,
    TaskbarWndUnitByte = 13,
    TaskbarWndUnitSelect = 14,
    TaskbarWndNotShowUnit = 15,
    TaskbarWndNotShowPercent = 16,
    ConfigDir = 17,
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MonitorItem {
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
    CpuFreq = 10,
    TodayUpTraffic = 11,
    TodayDownTraffic = 12,
}

impl MonitorItem {
    pub const fn from_i32(v: i32) -> Option<Self> {
        match v {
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
            10 => Some(Self::CpuFreq),
            11 => Some(Self::TodayUpTraffic),
            12 => Some(Self::TodayDownTraffic),
            _ => None,
        }
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DpiType {
    MainWnd = 0,
    Taskbar = 1,
}

impl DpiType {
    pub const fn from_i32(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::MainWnd),
            1 => Some(Self::Taskbar),
            _ => None,
        }
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DrawerStretchMode {
    Stretch = 0,
    Fill = 1,
    Fit = 2,
}

impl DrawerStretchMode {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Fill,
            2 => Self::Fit,
            _ => Self::Stretch,
        }
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DrawerAlignment {
    Left = 0,
    Right = 1,
    Center = 2,
}

impl DrawerAlignment {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Right,
            2 => Self::Center,
            _ => Self::Left,
        }
    }
}

/// `ITMPlugin::MonitorInfo` (`#[repr(C)]`, 56 bytes, align 8 on `x86_64-pc-windows-msvc`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonitorInfoRaw {
    pub up_speed: u64,
    pub down_speed: u64,
    pub cpu_usage: i32,
    pub memory_usage: i32,
    pub gpu_usage: i32,
    pub hdd_usage: i32,
    pub cpu_temperature: i32,
    pub gpu_temperature: i32,
    pub hdd_temperature: i32,
    pub main_board_temperature: i32,
    pub cpu_freq: i32,
}

impl From<&MonitorSnapshot> for MonitorInfoRaw {
    fn from(snap: &MonitorSnapshot) -> Self {
        let temp_i32 = |t: f32| -> i32 {
            if t <= 0.0 {
                -1
            } else {
                t as i32
            }
        };
        Self {
            up_speed: snap.up_speed_bps,
            down_speed: snap.down_speed_bps,
            cpu_usage: snap.cpu_usage,
            memory_usage: snap.memory_usage,
            gpu_usage: snap.gpu_usage,
            hdd_usage: snap.hdd_usage,
            cpu_temperature: temp_i32(snap.cpu_temperature),
            gpu_temperature: temp_i32(snap.gpu_temperature),
            hdd_temperature: temp_i32(snap.hdd_temperature),
            main_board_temperature: temp_i32(snap.main_board_temperature),
            cpu_freq: snap.cpu_freq_raw_i32(),
        }
    }
}

#[repr(C)]
pub struct IPluginItemRaw {
    pub vptr: *const IPluginItemVTable,
}

#[repr(C)]
pub struct IPluginItemVTable {
    pub get_item_name: unsafe extern "C" fn(this: *const IPluginItemRaw) -> *const u16,
    pub get_item_id: unsafe extern "C" fn(this: *const IPluginItemRaw) -> *const u16,
    pub get_item_lable_text: unsafe extern "C" fn(this: *const IPluginItemRaw) -> *const u16,
    pub get_item_value_text: unsafe extern "C" fn(this: *const IPluginItemRaw) -> *const u16,
    pub get_item_value_sample_text: unsafe extern "C" fn(this: *const IPluginItemRaw) -> *const u16,
    pub is_custom_draw: unsafe extern "C" fn(this: *const IPluginItemRaw) -> u8,
    pub get_item_width: unsafe extern "C" fn(this: *const IPluginItemRaw) -> i32,
    pub draw_item: unsafe extern "C" fn(
        this: *mut IPluginItemRaw,
        hdc: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        dark_mode: u8,
    ),
    pub get_item_width_ex: unsafe extern "C" fn(this: *const IPluginItemRaw, hdc: *mut c_void) -> i32,
    pub on_mouse_event: unsafe extern "C" fn(
        this: *mut IPluginItemRaw,
        event_type: i32,
        x: i32,
        y: i32,
        hwnd: *mut c_void,
        flag: i32,
    ) -> i32,
    pub on_keyboard_event: unsafe extern "C" fn(
        this: *mut IPluginItemRaw,
        key: i32,
        ctrl: u8,
        shift: u8,
        alt: u8,
        hwnd: *mut c_void,
        flag: i32,
    ) -> i32,
    pub on_item_info: unsafe extern "C" fn(
        this: *mut IPluginItemRaw,
        info_type: i32,
        para1: *mut c_void,
        para2: *mut c_void,
    ) -> *mut c_void,
    pub is_draw_resource_usage_graph: unsafe extern "C" fn(this: *const IPluginItemRaw) -> i32,
    pub get_resource_usage_graph_value: unsafe extern "C" fn(this: *const IPluginItemRaw) -> f32,
    pub draw_item_ex: unsafe extern "C" fn(
        this: *mut IPluginItemRaw,
        drawer: *mut IPluginDrawerRaw,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        dark_mode: u8,
    ) -> u8,
    pub is_double_line_exclusive: unsafe extern "C" fn(this: *const IPluginItemRaw) -> i32,
}

#[repr(C)]
pub struct ITMPluginRaw {
    pub vptr: *const ITMPluginVTable,
}

#[repr(C)]
pub struct ITMPluginVTable {
    pub get_api_version: unsafe extern "C" fn(this: *const ITMPluginRaw) -> i32,
    pub get_item: unsafe extern "C" fn(this: *mut ITMPluginRaw, index: i32) -> *mut IPluginItemRaw,
    pub data_required: unsafe extern "C" fn(this: *mut ITMPluginRaw),
    pub show_options_dialog:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, h_parent: *mut c_void) -> i32,
    pub get_info: unsafe extern "C" fn(this: *mut ITMPluginRaw, index: i32) -> *const u16,
    pub on_monitor_info:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, monitor_info: *const MonitorInfoRaw),
    pub get_tooltip_info: unsafe extern "C" fn(this: *mut ITMPluginRaw) -> *const u16,
    pub on_extended_info:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, index: i32, data: *const u16),
    pub get_plugin_icon: unsafe extern "C" fn(this: *mut ITMPluginRaw) -> *mut c_void,
    pub get_command_count: unsafe extern "C" fn(this: *mut ITMPluginRaw) -> i32,
    pub get_command_name:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, command_index: i32) -> *const u16,
    pub get_command_icon:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, command_index: i32) -> *mut c_void,
    pub on_plugin_command: unsafe extern "C" fn(
        this: *mut ITMPluginRaw,
        command_index: i32,
        hwnd: *mut c_void,
        para: *mut c_void,
    ),
    pub is_command_checked: unsafe extern "C" fn(this: *mut ITMPluginRaw, command_index: i32) -> i32,
    pub on_initialize:
        unsafe extern "C" fn(this: *mut ITMPluginRaw, app: *mut ITrafficMonitorRaw),
}

#[repr(C)]
pub struct ITrafficMonitorRaw {
    pub vptr: *const ITrafficMonitorVTable,
}

#[repr(C)]
pub struct ITrafficMonitorVTable {
    pub get_api_version: unsafe extern "C" fn(this: *mut ITrafficMonitorRaw) -> i32,
    pub get_version: unsafe extern "C" fn(this: *mut ITrafficMonitorRaw) -> *const u16,
    pub get_monitor_value:
        unsafe extern "C" fn(this: *mut ITrafficMonitorRaw, item: i32) -> f64,
    pub get_monitor_value_string: unsafe extern "C" fn(
        this: *mut ITrafficMonitorRaw,
        item: i32,
        is_main_window: i32,
    ) -> *const u16,
    pub show_notify_message:
        unsafe extern "C" fn(this: *mut ITrafficMonitorRaw, str_msg: *const u16),
    pub get_language_id: unsafe extern "C" fn(this: *const ITrafficMonitorRaw) -> u16,
    pub get_plugin_config_dir:
        unsafe extern "C" fn(this: *const ITrafficMonitorRaw) -> *const u16,
    pub get_dpi: unsafe extern "C" fn(this: *const ITrafficMonitorRaw, dpi_type: i32) -> i32,
    pub get_theme_color: unsafe extern "C" fn(this: *const ITrafficMonitorRaw) -> u32,
    pub get_string_res: unsafe extern "C" fn(
        this: *mut ITrafficMonitorRaw,
        key: *const u16,
        section: *const u16,
    ) -> *const u16,
    pub get_main_window_hwnd: unsafe extern "C" fn(this: *mut ITrafficMonitorRaw) -> *mut c_void,
    pub get_taskbar_window_hwnd:
        unsafe extern "C" fn(this: *mut ITrafficMonitorRaw) -> *mut c_void,
}

#[repr(C)]
pub struct IPluginDrawerRaw {
    pub vptr: *const IPluginDrawerVTable,
}

#[repr(C)]
pub struct IPluginDrawerVTable {
    pub get_api_version: unsafe extern "C" fn(this: *mut IPluginDrawerRaw) -> i32,
    pub draw_window_text: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        text: *const u16,
        color: u32,
        align: i32,
        multi_line: u8,
        alpha: u8,
    ),
    pub set_draw_rect:
        unsafe extern "C" fn(this: *mut IPluginDrawerRaw, x: i32, y: i32, w: i32, h: i32),
    pub fill_rect: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: u32,
        alpha: u8,
    ),
    pub draw_rect_outline: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: u32,
        width: i32,
        dot_line: u8,
        alpha: u8,
        radius: i32,
    ),
    pub draw_bitmap: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        hbitmap: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        stretch_mode: i32,
        alpha: u8,
    ),
    pub draw_icon: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        hicon: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ),
    pub get_text_extent: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        text: *const u16,
        out_w: *mut i32,
        out_h: *mut i32,
    ),
    pub draw_line: unsafe extern "C" fn(
        this: *mut IPluginDrawerRaw,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: u32,
        width: i32,
        dot_line: u8,
        alpha: u8,
    ),
    pub get_hdc: unsafe extern "C" fn(this: *mut IPluginDrawerRaw) -> *mut c_void,
}

// Compile-time ABI layout assertions.
const _: () = {
    assert!(size_of::<MonitorInfoRaw>() == 56);
    assert!(std::mem::align_of::<MonitorInfoRaw>() == 8);
    assert!(offset_of!(MonitorInfoRaw, up_speed) == 0);
    assert!(offset_of!(MonitorInfoRaw, down_speed) == 8);
    assert!(offset_of!(MonitorInfoRaw, cpu_usage) == 16);
    assert!(offset_of!(MonitorInfoRaw, memory_usage) == 20);
    assert!(offset_of!(MonitorInfoRaw, gpu_usage) == 24);
    assert!(offset_of!(MonitorInfoRaw, hdd_usage) == 28);
    assert!(offset_of!(MonitorInfoRaw, cpu_temperature) == 32);
    assert!(offset_of!(MonitorInfoRaw, gpu_temperature) == 36);
    assert!(offset_of!(MonitorInfoRaw, hdd_temperature) == 40);
    assert!(offset_of!(MonitorInfoRaw, main_board_temperature) == 44);
    assert!(offset_of!(MonitorInfoRaw, cpu_freq) == 48);

    assert!(size_of::<IPluginItemVTable>() == 16 * size_of::<usize>());
    assert!(size_of::<ITMPluginVTable>() == 15 * size_of::<usize>());
    assert!(size_of::<ITrafficMonitorVTable>() == 12 * size_of::<usize>());
    assert!(size_of::<IPluginDrawerVTable>() == 10 * size_of::<usize>());
};

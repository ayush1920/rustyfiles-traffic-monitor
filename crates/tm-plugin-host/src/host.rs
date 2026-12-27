use crate::abi::{
    DpiType, ITrafficMonitorRaw, ITrafficMonitorVTable, MonitorItem,
};
use crate::wide::{read_wide_ptr, to_wide_null, write_wide_scratch};
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use tm_core::{
    DisplayItem, MonitorSnapshot, PublicFormatSettings, format_item_value, kbytes_to_string,
};

pub type NotifyCallback = Arc<dyn Fn(&str) + Send + Sync>;
pub type StringResCallback = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

thread_local! {
    static TL_VALUE_STR: RefCell<Vec<u16>> = RefCell::new(Vec::with_capacity(64));
    static TL_STRING_RES: RefCell<Vec<u16>> = RefCell::new(Vec::with_capacity(128));
}

#[derive(Clone)]
pub struct PluginHostConfig {
    pub config_dir: PathBuf,
    pub app_version: String,
    pub language_id: u16,
    pub main_dpi: i32,
    pub taskbar_dpi: i32,
    pub theme_color: u32,
    pub main_hwnd: isize,
    pub taskbar_hwnd: isize,
    pub main_format: PublicFormatSettings,
    pub taskbar_format: PublicFormatSettings,
    pub swap_up_down: bool,
    pub on_notify: Option<NotifyCallback>,
    pub on_string_res: Option<StringResCallback>,
}

impl Default for PluginHostConfig {
    fn default() -> Self {
        Self {
            config_dir: PathBuf::from("."),
            app_version: "1.85.1".to_string(),
            language_id: 0x0409,
            main_dpi: 96,
            taskbar_dpi: 96,
            theme_color: 0x00D7_7800,
            main_hwnd: 0,
            taskbar_hwnd: 0,
            main_format: PublicFormatSettings::default(),
            taskbar_format: PublicFormatSettings::default(),
            swap_up_down: false,
            on_notify: None,
            on_string_res: None,
        }
    }
}

pub fn normalize_plugins_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("plugins")
}

/// Formats `<config_dir>\plugins\` with a guaranteed trailing backslash (`\`)
/// for `ITrafficMonitor::GetPluginConfigDir()` and `EI_CONFIG_DIR`.
pub fn format_plugins_dir_with_trailing_sep(plugins_dir: &Path) -> String {
    let mut s = plugins_dir.to_string_lossy().into_owned();
    while s.ends_with('/') {
        s.pop();
    }
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

pub struct PluginHostShared {
    pub snapshot: RwLock<MonitorSnapshot>,
    pub main_format: RwLock<PublicFormatSettings>,
    pub taskbar_format: RwLock<PublicFormatSettings>,
    pub swap_up_down: AtomicBool,
    pub language_id: AtomicU16,
    pub main_dpi: AtomicI32,
    pub taskbar_dpi: AtomicI32,
    pub theme_color: AtomicU32,
    pub main_hwnd: AtomicIsize,
    pub taskbar_hwnd: AtomicIsize,
    pub on_notify: RwLock<Option<NotifyCallback>>,
    pub on_string_res: RwLock<Option<StringResCallback>>,
    pub plugins_dir: PathBuf,
    pub plugins_dir_str: String,
    pub plugins_dir_w: Vec<u16>,
    pub version_w: Vec<u16>,
}

impl PluginHostShared {
    pub fn new(cfg: PluginHostConfig) -> Self {
        let plugins_dir = normalize_plugins_dir(&cfg.config_dir);
        let plugins_dir_str = format_plugins_dir_with_trailing_sep(&plugins_dir);
        let plugins_dir_w = to_wide_null(&plugins_dir_str);
        let version_w = to_wide_null(&cfg.app_version);

        Self {
            snapshot: RwLock::new(MonitorSnapshot::default()),
            main_format: RwLock::new(cfg.main_format),
            taskbar_format: RwLock::new(cfg.taskbar_format),
            swap_up_down: AtomicBool::new(cfg.swap_up_down),
            language_id: AtomicU16::new(cfg.language_id),
            main_dpi: AtomicI32::new(cfg.main_dpi.max(96)),
            taskbar_dpi: AtomicI32::new(cfg.taskbar_dpi.max(96)),
            theme_color: AtomicU32::new(cfg.theme_color),
            main_hwnd: AtomicIsize::new(cfg.main_hwnd),
            taskbar_hwnd: AtomicIsize::new(cfg.taskbar_hwnd),
            on_notify: RwLock::new(cfg.on_notify),
            on_string_res: RwLock::new(cfg.on_string_res),
            plugins_dir,
            plugins_dir_str,
            plugins_dir_w,
            version_w,
        }
    }

    pub fn update_snapshot(&self, snap: MonitorSnapshot) {
        if let Ok(mut guard) = self.snapshot.write() {
            *guard = snap;
        }
    }

    pub fn set_formats(
        &self,
        main_fmt: PublicFormatSettings,
        taskbar_fmt: PublicFormatSettings,
        swap_up_down: bool,
    ) {
        if let Ok(mut g) = self.main_format.write() {
            *g = main_fmt;
        }
        if let Ok(mut g) = self.taskbar_format.write() {
            *g = taskbar_fmt;
        }
        self.swap_up_down.store(swap_up_down, Ordering::Release);
    }

    pub fn set_dpi(&self, main_dpi: i32, taskbar_dpi: i32) {
        self.main_dpi.store(main_dpi.max(96), Ordering::Release);
        self.taskbar_dpi
            .store(taskbar_dpi.max(96), Ordering::Release);
    }

    pub fn set_hwnds(&self, main_hwnd: isize, taskbar_hwnd: isize) {
        self.main_hwnd.store(main_hwnd, Ordering::Release);
        self.taskbar_hwnd.store(taskbar_hwnd, Ordering::Release);
    }

    pub fn set_theme_color(&self, colorref: u32) {
        self.theme_color.store(colorref, Ordering::Release);
    }

    pub fn set_language_id(&self, lang_id: u16) {
        self.language_id.store(lang_id, Ordering::Release);
    }

    pub fn set_notify_callback(&self, cb: Option<NotifyCallback>) {
        if let Ok(mut g) = self.on_notify.write() {
            *g = cb;
        }
    }

    pub fn set_string_res_callback(&self, cb: Option<StringResCallback>) {
        if let Ok(mut g) = self.on_string_res.write() {
            *g = cb;
        }
    }

    fn get_monitor_value(&self, item: i32) -> f64 {
        let Some(mi) = MonitorItem::from_i32(item) else {
            return 0.0;
        };
        let Ok(snap) = self.snapshot.read() else {
            return 0.0;
        };
        match mi {
            MonitorItem::Up => snap.up_speed_bps as f64,
            MonitorItem::Down => snap.down_speed_bps as f64,
            MonitorItem::Cpu => snap.cpu_usage as f64,
            MonitorItem::Memory => snap.memory_usage as f64,
            MonitorItem::GpuUsage => snap.gpu_usage as f64,
            MonitorItem::CpuTemp => snap.cpu_temperature as f64,
            MonitorItem::GpuTemp => snap.gpu_temperature as f64,
            MonitorItem::HddTemp => snap.hdd_temperature as f64,
            MonitorItem::MainBoardTemp => snap.main_board_temperature as f64,
            MonitorItem::HddUsage => snap.hdd_usage as f64,
            MonitorItem::CpuFreq => snap.cpu_freq_ghz as f64,
            MonitorItem::TodayUpTraffic => snap.today_up_bytes as f64,
            MonitorItem::TodayDownTraffic => snap.today_down_bytes as f64,
        }
    }

    fn get_monitor_value_string(&self, item: i32, is_main_window: i32) -> String {
        let Some(mi) = MonitorItem::from_i32(item) else {
            return String::new();
        };
        let Ok(snap) = self.snapshot.read() else {
            return String::new();
        };
        match mi {
            MonitorItem::TodayUpTraffic => kbytes_to_string(snap.today_up_bytes / 1024),
            MonitorItem::TodayDownTraffic => kbytes_to_string(snap.today_down_bytes / 1024),
            _ => {
                let display_item = match mi {
                    MonitorItem::Up => DisplayItem::Up,
                    MonitorItem::Down => DisplayItem::Down,
                    MonitorItem::Cpu => DisplayItem::Cpu,
                    MonitorItem::Memory => DisplayItem::Memory,
                    MonitorItem::GpuUsage => DisplayItem::GpuUsage,
                    MonitorItem::CpuTemp => DisplayItem::CpuTemp,
                    MonitorItem::GpuTemp => DisplayItem::GpuTemp,
                    MonitorItem::HddTemp => DisplayItem::HddTemp,
                    MonitorItem::MainBoardTemp => DisplayItem::MainBoardTemp,
                    MonitorItem::HddUsage => DisplayItem::HddUsage,
                    MonitorItem::CpuFreq => DisplayItem::CpuFreq,
                    MonitorItem::TodayUpTraffic | MonitorItem::TodayDownTraffic => unreachable!(),
                };
                let is_main = is_main_window != 0;
                let fmt = if is_main {
                    self.main_format
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default()
                } else {
                    self.taskbar_format
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default()
                };
                let swap = self.swap_up_down.load(Ordering::Acquire);
                format_item_value(display_item, &snap, &fmt, is_main, swap)
            }
        }
    }
}

/// C++-compatible `ITrafficMonitor` COM-like object allocated on the heap (`Box`).
#[repr(C)]
pub struct TrafficMonitorComObject {
    vptr: &'static ITrafficMonitorVTable,
    shared: Arc<PluginHostShared>,
}

impl TrafficMonitorComObject {
    pub fn new_boxed(shared: Arc<PluginHostShared>) -> Box<Self> {
        Box::new(Self {
            vptr: &ITRAFFIC_MONITOR_VTABLE,
            shared,
        })
    }

    pub fn as_raw_mut(&mut self) -> *mut ITrafficMonitorRaw {
        (self as *mut Self).cast::<ITrafficMonitorRaw>()
    }

    unsafe fn from_raw<'a>(this: *const ITrafficMonitorRaw) -> Option<&'a Self> {
        if this.is_null() {
            None
        } else {
            Some(unsafe { &*(this.cast::<Self>()) })
        }
    }
}

unsafe extern "C" fn tm_get_api_version(_this: *mut ITrafficMonitorRaw) -> i32 {
    1
}

unsafe extern "C" fn tm_get_version(this: *mut ITrafficMonitorRaw) -> *const u16 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null();
    };
    host.shared.version_w.as_ptr()
}

unsafe extern "C" fn tm_get_monitor_value(this: *mut ITrafficMonitorRaw, item: i32) -> f64 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return 0.0;
    };
    host.shared.get_monitor_value(item)
}

unsafe extern "C" fn tm_get_monitor_value_string(
    this: *mut ITrafficMonitorRaw,
    item: i32,
    is_main_window: i32,
) -> *const u16 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null();
    };
    let s = host.shared.get_monitor_value_string(item, is_main_window);
    TL_VALUE_STR.with(|cell| {
        let mut buf = cell.borrow_mut();
        write_wide_scratch(&mut buf, &s)
    })
}

unsafe extern "C" fn tm_show_notify_message(this: *mut ITrafficMonitorRaw, str_msg: *const u16) {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return;
    };
    let msg = unsafe { read_wide_ptr(str_msg) };
    let cb_opt = host
        .shared
        .on_notify
        .read()
        .ok()
        .and_then(|g| g.clone());
    if let Some(cb) = cb_opt {
        cb(&msg);
    }
}

unsafe extern "C" fn tm_get_language_id(this: *const ITrafficMonitorRaw) -> u16 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return 0x0409;
    };
    host.shared.language_id.load(Ordering::Acquire)
}

unsafe extern "C" fn tm_get_plugin_config_dir(this: *const ITrafficMonitorRaw) -> *const u16 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null();
    };
    host.shared.plugins_dir_w.as_ptr()
}

unsafe extern "C" fn tm_get_dpi(this: *const ITrafficMonitorRaw, dpi_type: i32) -> i32 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return 96;
    };
    match DpiType::from_i32(dpi_type) {
        Some(DpiType::MainWnd) => host.shared.main_dpi.load(Ordering::Acquire),
        Some(DpiType::Taskbar) => host.shared.taskbar_dpi.load(Ordering::Acquire),
        None => 0,
    }
}

unsafe extern "C" fn tm_get_theme_color(this: *const ITrafficMonitorRaw) -> u32 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return 0;
    };
    host.shared.theme_color.load(Ordering::Acquire)
}

unsafe extern "C" fn tm_get_string_res(
    this: *mut ITrafficMonitorRaw,
    key: *const u16,
    section: *const u16,
) -> *const u16 {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null();
    };
    let key_s = unsafe { read_wide_ptr(key) };
    let sec_s = unsafe { read_wide_ptr(section) };
    let cb_opt = host
        .shared
        .on_string_res
        .read()
        .ok()
        .and_then(|g| g.clone());
    let resolved = cb_opt
        .and_then(|cb| cb(&key_s, &sec_s))
        .unwrap_or(key_s);
    TL_STRING_RES.with(|cell| {
        let mut buf = cell.borrow_mut();
        write_wide_scratch(&mut buf, &resolved)
    })
}

unsafe extern "C" fn tm_get_main_window_hwnd(this: *mut ITrafficMonitorRaw) -> *mut c_void {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null_mut();
    };
    host.shared.main_hwnd.load(Ordering::Acquire) as *mut c_void
}

unsafe extern "C" fn tm_get_taskbar_window_hwnd(this: *mut ITrafficMonitorRaw) -> *mut c_void {
    let Some(host) = (unsafe { TrafficMonitorComObject::from_raw(this) }) else {
        return std::ptr::null_mut();
    };
    host.shared.taskbar_hwnd.load(Ordering::Acquire) as *mut c_void
}

static ITRAFFIC_MONITOR_VTABLE: ITrafficMonitorVTable = ITrafficMonitorVTable {
    get_api_version: tm_get_api_version,
    get_version: tm_get_version,
    get_monitor_value: tm_get_monitor_value,
    get_monitor_value_string: tm_get_monitor_value_string,
    show_notify_message: tm_show_notify_message,
    get_language_id: tm_get_language_id,
    get_plugin_config_dir: tm_get_plugin_config_dir,
    get_dpi: tm_get_dpi,
    get_theme_color: tm_get_theme_color,
    get_string_res: tm_get_string_res,
    get_main_window_hwnd: tm_get_main_window_hwnd,
    get_taskbar_window_hwnd: tm_get_taskbar_window_hwnd,
};

mod isolated;
pub use isolated::helper;
use isolated::{Remote, Request, WireItem};

use crate::abi::{
    ExtendedInfoIndex, IPluginItemRaw, ITMPluginRaw, ITrafficMonitorRaw, KeyboardEventFlag,
    MonitorInfoRaw, MouseEventFlag, MouseEventType, OptionReturn, PluginInfoIndex,
    TMPluginGetInstanceFn,
};
use crate::drawer::PluginDrawerComObject;
use crate::error::PluginError;
use crate::host::{
    NotifyCallback, PluginHostConfig, PluginHostShared, StringResCallback, TrafficMonitorComObject,
};
use crate::renderer::{RenderedBitmap, measure_item_width, render_custom_item};
use crate::wide::{read_wide_ptr, to_wide_null};
use std::ffi::c_void;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tm_config::AppConfig;
use tm_core::{ColorRef, MonitorSnapshot, PublicFormatSettings};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, HWND};
use windows::Win32::Graphics::Gdi::{HDC, HFONT};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
use windows::core::{PCSTR, PCWSTR};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Loaded,
    Disabled,
    ModuleLoadFailed(String),
    FunctionGetFailed(String),
    VersionNotSupported(i32),
    UnsupportedArchitecture(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginMetadata {
    pub name: String,
    pub description: String,
    pub author: String,
    pub copyright: String,
    pub version: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExtendedInfoSettings {
    pub label_text_color: ColorRef,
    pub value_text_color: ColorRef,
    pub draw_taskbar_wnd: bool,
    pub main_wnd_net_speed_short_mode: bool,
    pub main_wnd_separate_with_space: bool,
    pub main_wnd_unit_byte: bool,
    pub main_wnd_unit_select: i32,
    pub main_wnd_not_show_unit: bool,
    pub main_wnd_not_show_percent: bool,
    pub taskbar_wnd_net_speed_short_mode: bool,
    pub taskbar_wnd_separate_with_space: bool,
    pub taskbar_wnd_value_right_align: bool,
    pub taskbar_wnd_net_speed_width: usize,
    pub taskbar_wnd_unit_byte: bool,
    pub taskbar_wnd_unit_select: i32,
    pub taskbar_wnd_not_show_unit: bool,
    pub taskbar_wnd_not_show_percent: bool,
}

impl Default for ExtendedInfoSettings {
    fn default() -> Self {
        Self {
            label_text_color: ColorRef::WHITE,
            value_text_color: ColorRef::WHITE,
            draw_taskbar_wnd: true,
            main_wnd_net_speed_short_mode: false,
            main_wnd_separate_with_space: true,
            main_wnd_unit_byte: true,
            main_wnd_unit_select: 0,
            main_wnd_not_show_unit: false,
            main_wnd_not_show_percent: false,
            taskbar_wnd_net_speed_short_mode: true,
            taskbar_wnd_separate_with_space: true,
            taskbar_wnd_value_right_align: false,
            taskbar_wnd_net_speed_width: 3,
            taskbar_wnd_unit_byte: true,
            taskbar_wnd_unit_select: 0,
            taskbar_wnd_not_show_unit: false,
            taskbar_wnd_not_show_percent: true,
        }
    }
}

impl ExtendedInfoSettings {
    pub fn from_app_config(cfg: &AppConfig) -> Self {
        Self {
            label_text_color: cfg.taskbar.default_text_color,
            value_text_color: cfg.taskbar.default_text_color,
            draw_taskbar_wnd: cfg.taskbar.show_taskbar_wnd,
            main_wnd_net_speed_short_mode: cfg.main_wnd.format.speed_short_mode,
            main_wnd_separate_with_space: cfg.main_wnd.format.separate_value_unit_with_space,
            main_wnd_unit_byte: cfg.main_wnd.format.unit_byte,
            main_wnd_unit_select: cfg.main_wnd.format.speed_unit.as_i32(),
            main_wnd_not_show_unit: cfg.main_wnd.format.hide_unit,
            main_wnd_not_show_percent: cfg.main_wnd.format.hide_percent,
            taskbar_wnd_net_speed_short_mode: cfg.taskbar.format.speed_short_mode,
            taskbar_wnd_separate_with_space: cfg.taskbar.format.separate_value_unit_with_space,
            taskbar_wnd_value_right_align: cfg.taskbar.value_right_align,
            taskbar_wnd_net_speed_width: cfg.taskbar.digits_number,
            taskbar_wnd_unit_byte: cfg.taskbar.format.unit_byte,
            taskbar_wnd_unit_select: cfg.taskbar.format.speed_unit.as_i32(),
            taskbar_wnd_not_show_unit: cfg.taskbar.format.hide_unit,
            taskbar_wnd_not_show_percent: cfg.taskbar.format.hide_percent,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PluginCommandInfo {
    pub index: usize,
    pub name: String,
    pub icon_handle: isize,
    pub checked: bool,
}

/// Non-owning handle to an `IPluginItem` owned by a `LoadedPlugin` inside `PluginManager`.
pub struct PluginItemRef<'a> {
    remote: Option<(&'a Remote, &'a WireItem)>,
    raw: *mut IPluginItemRaw,
    api_version: i32,
    id: String,
    name: String,
    _marker: std::marker::PhantomData<&'a LoadedPlugin>,
}

impl<'a> PluginItemRef<'a> {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn api_version(&self) -> i32 {
        self.api_version
    }

    pub fn label_text(&self) -> String {
        if let Some((_, item)) = self.remote {
            return item.label.clone();
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            read_wide_ptr((vtbl.get_item_lable_text)(self.raw))
        }
    }

    pub fn value_text(&self) -> String {
        if let Some((_, item)) = self.remote {
            return item.value.clone();
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            read_wide_ptr((vtbl.get_item_value_text)(self.raw))
        }
    }

    pub fn sample_text(&self) -> String {
        if let Some((_, item)) = self.remote {
            return item.sample.clone();
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            read_wide_ptr((vtbl.get_item_value_sample_text)(self.raw))
        }
    }

    pub fn is_custom_draw(&self) -> bool {
        if let Some((_, item)) = self.remote {
            return item.custom;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.is_custom_draw)(self.raw) != 0
        }
    }

    pub fn item_width(&self) -> i32 {
        if let Some((_, item)) = self.remote {
            return item.width;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.get_item_width)(self.raw)
        }
    }

    pub fn item_width_ex(&self, hdc: isize) -> i32 {
        if let Some((_, item)) = self.remote {
            return item.width;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.get_item_width_ex)(self.raw, hdc as *mut c_void)
        }
    }

    pub fn measure_width(
        &self,
        hdc: Option<isize>,
        font_handle: Option<isize>,
        value_color: ColorRef,
        dpi: i32,
    ) -> i32 {
        if let Some((_, item)) = self.remote {
            return (item.width * dpi / 96).clamp(12, 1536);
        }
        let dc = hdc.map(|h| HDC(h as *mut c_void));
        let font = font_handle.map(|f| HFONT(f as *mut c_void));
        unsafe { measure_item_width(self.raw, self.api_version, dc, font, value_color.0, dpi) }
    }

    pub fn draw_item(&self, hdc: isize, x: i32, y: i32, w: i32, h: i32, dark_mode: bool) {
        if self.remote.is_some() {
            return;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.draw_item)(
                self.raw,
                hdc as *mut c_void,
                x,
                y,
                w,
                h,
                if dark_mode { 1 } else { 0 },
            );
        }
    }

    pub fn draw_item_ex(
        &self,
        hdc: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        dark_mode: bool,
    ) -> bool {
        if self.remote.is_some() || self.api_version < 8 {
            return false;
        }
        let mut drawer = PluginDrawerComObject::new(HDC(hdc as *mut c_void));
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.draw_item_ex)(
                self.raw,
                drawer.as_raw_mut(),
                x,
                y,
                w,
                h,
                if dark_mode { 1 } else { 0 },
            ) != 0
        }
    }

    pub fn render_custom(
        &self,
        width: i32,
        height: i32,
        dark_mode: bool,
        font_handle: Option<isize>,
        value_color: ColorRef,
    ) -> Result<RenderedBitmap, PluginError> {
        if let Some((_, item)) = self.remote {
            return item.bitmap(width, height);
        }
        let font = font_handle.map(|f| HFONT(f as *mut c_void));
        unsafe {
            render_custom_item(
                self.raw,
                self.api_version,
                width,
                height,
                dark_mode,
                font,
                value_color.0,
            )
        }
    }

    pub fn on_mouse_event(
        &self,
        event_type: MouseEventType,
        x: i32,
        y: i32,
        hwnd: isize,
        flag: MouseEventFlag,
    ) -> i32 {
        if let Some((r, item)) = self.remote {
            r.send(Request::Mouse(
                item.id.clone(),
                event_type as i32,
                x,
                y,
                flag == MouseEventFlag::TaskbarWnd,
            ));
            return i32::from(event_type != MouseEventType::RightClick);
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.on_mouse_event)(
                self.raw,
                event_type as i32,
                x,
                y,
                hwnd as *mut c_void,
                flag as i32,
            )
        }
    }

    pub fn on_keyboard_event(
        &self,
        key: i32,
        ctrl: bool,
        shift: bool,
        alt: bool,
        hwnd: isize,
        flag: KeyboardEventFlag,
    ) -> i32 {
        if let Some((r, item)) = self.remote {
            r.send(Request::Key(
                item.id.clone(),
                key,
                ctrl,
                shift,
                alt,
                flag == KeyboardEventFlag::TaskbarWnd,
            ));
            return 0;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.on_keyboard_event)(
                self.raw,
                key,
                ctrl as u8,
                shift as u8,
                alt as u8,
                hwnd as *mut c_void,
                flag as i32,
            )
        }
    }

    pub fn on_item_info(&self, info_type: i32, para1: isize, para2: isize) -> isize {
        if self.remote.is_some() {
            return 0;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.on_item_info)(
                self.raw,
                info_type,
                para1 as *mut c_void,
                para2 as *mut c_void,
            ) as isize
        }
    }

    pub fn is_draw_resource_usage_graph(&self) -> bool {
        if let Some((_, item)) = self.remote {
            return item.graph.is_some();
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.is_draw_resource_usage_graph)(self.raw) != 0
        }
    }

    pub fn resource_usage_graph_value(&self) -> f32 {
        if let Some((_, item)) = self.remote {
            return item.graph.unwrap_or_default();
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.get_resource_usage_graph_value)(self.raw)
        }
    }

    pub fn is_double_line_exclusive(&self) -> bool {
        if let Some((_, item)) = self.remote {
            return item.double;
        }
        unsafe {
            let vtbl = &*(*self.raw).vptr;
            (vtbl.is_double_line_exclusive)(self.raw) != 0
        }
    }
}

#[derive(Clone, Debug)]
struct CachedItemEntry {
    raw: *mut IPluginItemRaw,
    id: String,
    name: String,
}

pub struct LoadedPlugin {
    remote: Option<Remote>,
    pub file_path: PathBuf,
    pub file_name: String,
    pub state: PluginState,
    pub api_version: i32,
    pub metadata: PluginMetadata,
    hmodule: Option<HMODULE>,
    raw_plugin: *mut ITMPluginRaw,
    items: Vec<CachedItemEntry>,
}

impl LoadedPlugin {
    pub fn is_loaded(&self) -> bool {
        self.state == PluginState::Loaded && (!self.raw_plugin.is_null() || self.remote.is_some())
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    pub fn item(&self, index: usize) -> Option<PluginItemRef<'_>> {
        let entry = self.items.get(index)?;
        Some(PluginItemRef {
            raw: entry.raw,
            remote: self.remote.as_ref().map(|r| (r, &r.items[&entry.id])),
            api_version: self.api_version,
            id: entry.id.clone(),
            name: entry.name.clone(),
            _marker: std::marker::PhantomData,
        })
    }

    pub fn items(&self) -> impl Iterator<Item = PluginItemRef<'_>> {
        self.items.iter().map(|entry| PluginItemRef {
            raw: entry.raw,
            remote: self.remote.as_ref().map(|r| (r, &r.items[&entry.id])),
            api_version: self.api_version,
            id: entry.id.clone(),
            name: entry.name.clone(),
            _marker: std::marker::PhantomData,
        })
    }

    pub fn data_required(&self) {
        if self.remote.is_some() {
            return;
        }
        if !self.is_loaded() {
            return;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.data_required)(self.raw_plugin);
        }
    }

    pub fn on_monitor_info(&self, info: &MonitorInfoRaw) {
        if self.remote.is_some() {
            return;
        }
        if !self.is_loaded() {
            return;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.on_monitor_info)(self.raw_plugin, info as *const MonitorInfoRaw);
        }
    }

    pub fn tooltip_info(&self) -> String {
        if let Some(r) = &self.remote {
            return r.tip.clone();
        }
        if !self.is_loaded() || self.api_version < 2 {
            return String::new();
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            read_wide_ptr((vtbl.get_tooltip_info)(self.raw_plugin))
        }
    }

    pub fn plugin_icon(&self) -> isize {
        if self.remote.is_some() {
            return 0;
        }
        if !self.is_loaded() {
            return 0;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.get_plugin_icon)(self.raw_plugin) as isize
        }
    }

    pub fn command_count(&self) -> usize {
        if let Some(r) = &self.remote {
            return r.commands.len();
        }
        if !self.is_loaded() || self.api_version < 5 {
            return 0;
        }
        let count = unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.get_command_count)(self.raw_plugin)
        };
        count.max(0) as usize
    }

    pub fn command_name(&self, index: usize) -> Option<String> {
        if let Some(r) = &self.remote {
            return r.commands.get(index).map(|c| c.0.clone());
        }
        if !self.is_loaded() || self.api_version < 5 || index >= self.command_count() {
            return None;
        }
        let ptr = unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.get_command_name)(self.raw_plugin, index as i32)
        };
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { read_wide_ptr(ptr) })
        }
    }

    pub fn command_icon(&self, index: usize) -> isize {
        if self.remote.is_some() {
            return 0;
        }
        if !self.is_loaded() || self.api_version < 5 || index >= self.command_count() {
            return 0;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.get_command_icon)(self.raw_plugin, index as i32) as isize
        }
    }

    pub fn is_command_checked(&self, index: usize) -> bool {
        if let Some(r) = &self.remote {
            return r.commands.get(index).is_some_and(|c| c.1);
        }
        if !self.is_loaded() || self.api_version < 5 || index >= self.command_count() {
            return false;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.is_command_checked)(self.raw_plugin, index as i32) != 0
        }
    }

    pub fn commands(&self) -> Vec<PluginCommandInfo> {
        let count = self.command_count();
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(name) = self.command_name(i) {
                out.push(PluginCommandInfo {
                    index: i,
                    name,
                    icon_handle: self.command_icon(i),
                    checked: self.is_command_checked(i),
                });
            }
        }
        out
    }

    pub fn on_plugin_command(&self, index: usize, hwnd: isize, para: isize) {
        if let Some(r) = &self.remote {
            r.send(Request::Command(index));
            return;
        }
        if !self.is_loaded() || self.api_version < 5 || index >= self.command_count() {
            return;
        }
        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.on_plugin_command)(
                self.raw_plugin,
                index as i32,
                hwnd as *mut c_void,
                para as *mut c_void,
            );
        }
    }

    /// Invokes `ITMPlugin::ShowOptionsDialog(hParent)` on the caller's thread.
    ///
    /// To prevent Win32 cross-thread `EnableWindow` deadlocks, `parent_hwnd` is only passed
    /// to the plugin if it is a valid window owned by the current thread; otherwise `null` is used.
    pub fn show_options_dialog(&self, parent_hwnd: isize) -> OptionReturn {
        if let Some(r) = &self.remote {
            r.send(Request::Options);
            return OptionReturn::OptionUnchanged;
        }
        if !self.is_loaded() {
            return OptionReturn::OptionNotProvided;
        }
        let safe_parent = sanitize_ui_parent_hwnd(parent_hwnd);
        let ret = unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.show_options_dialog)(self.raw_plugin, safe_parent)
        };
        OptionReturn::from_i32(ret)
    }

    pub fn push_extended_info(&self, settings: &ExtendedInfoSettings, plugins_dir_w: &[u16]) {
        if self.remote.is_some() {
            return;
        }
        if !self.is_loaded() || self.api_version < 2 {
            return;
        }
        let send = |idx: ExtendedInfoIndex, val: &str| {
            let w = to_wide_null(val);
            unsafe {
                let vtbl = &*(*self.raw_plugin).vptr;
                (vtbl.on_extended_info)(self.raw_plugin, idx as i32, w.as_ptr());
            }
        };

        unsafe {
            let vtbl = &*(*self.raw_plugin).vptr;
            (vtbl.on_extended_info)(
                self.raw_plugin,
                ExtendedInfoIndex::ConfigDir as i32,
                plugins_dir_w.as_ptr(),
            );
        }

        let b = |flag: bool| if flag { "1" } else { "0" };

        send(
            ExtendedInfoIndex::LabelTextColor,
            &settings.label_text_color.0.to_string(),
        );
        send(
            ExtendedInfoIndex::ValueTextColor,
            &settings.value_text_color.0.to_string(),
        );
        send(
            ExtendedInfoIndex::DrawTaskbarWnd,
            b(settings.draw_taskbar_wnd),
        );
        send(
            ExtendedInfoIndex::MainWndNetSpeedShortMode,
            b(settings.main_wnd_net_speed_short_mode),
        );
        send(
            ExtendedInfoIndex::MainWndSeparateWithSpace,
            b(settings.main_wnd_separate_with_space),
        );
        send(
            ExtendedInfoIndex::MainWndUnitByte,
            b(settings.main_wnd_unit_byte),
        );
        send(
            ExtendedInfoIndex::MainWndUnitSelect,
            &settings.main_wnd_unit_select.to_string(),
        );
        send(
            ExtendedInfoIndex::MainWndNotShowUnit,
            b(settings.main_wnd_not_show_unit),
        );
        send(
            ExtendedInfoIndex::MainWndNotShowPercent,
            b(settings.main_wnd_not_show_percent),
        );
        send(
            ExtendedInfoIndex::TaskbarWndNetSpeedShortMode,
            b(settings.taskbar_wnd_net_speed_short_mode),
        );
        send(
            ExtendedInfoIndex::TaskbarWndSeparateWithSpace,
            b(settings.taskbar_wnd_separate_with_space),
        );
        send(
            ExtendedInfoIndex::TaskbarWndValueRightAlign,
            b(settings.taskbar_wnd_value_right_align),
        );
        send(
            ExtendedInfoIndex::TaskbarWndNetSpeedWidth,
            &settings.taskbar_wnd_net_speed_width.to_string(),
        );
        send(
            ExtendedInfoIndex::TaskbarWndUnitByte,
            b(settings.taskbar_wnd_unit_byte),
        );
        send(
            ExtendedInfoIndex::TaskbarWndUnitSelect,
            &settings.taskbar_wnd_unit_select.to_string(),
        );
        send(
            ExtendedInfoIndex::TaskbarWndNotShowUnit,
            b(settings.taskbar_wnd_not_show_unit),
        );
        send(
            ExtendedInfoIndex::TaskbarWndNotShowPercent,
            b(settings.taskbar_wnd_not_show_percent),
        );
    }
}

impl Drop for LoadedPlugin {
    /// Clears cached item and plugin pointers without unmapping initialized DLLs.
    ///
    /// Once an `ITMPlugin` DLL passes `TMPluginGetInstance` / `GetAPIVersion() > 0` and
    /// enters `OnInitialize`, `ITMPlugin` provides no pre-unload `Shutdown()` API. Calling
    /// `FreeLibrary` runs the C++ plugin destructor inside `DllMain(DLL_PROCESS_DETACH)`
    /// under the Windows Loader Lock; if the plugin spawned background worker threads (e.g.
    /// WinHTTP requests) whose wait times out, unmapping the DLL crashes when the worker
    /// thread resumes. Matching C++ `TrafficMonitor`, initialized `HMODULE`s remain
    /// intentionally pinned until `ExitProcess` terminates worker threads.
    fn drop(&mut self) {
        self.items.clear();
        self.raw_plugin = std::ptr::null_mut();
        let _ = self.hmodule.take();
    }
}

fn sanitize_ui_parent_hwnd(parent_hwnd: isize) -> *mut c_void {
    if parent_hwnd == 0 {
        return std::ptr::null_mut();
    }
    let hwnd = HWND(parent_hwnd as *mut c_void);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return std::ptr::null_mut();
        }
        let owner_tid = GetWindowThreadProcessId(hwnd, None);
        let current_tid = GetCurrentThreadId();
        if owner_tid != 0 && owner_tid == current_tid {
            parent_hwnd as *mut c_void
        } else {
            std::ptr::null_mut()
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PeArch {
    X64,
    Other(u16),
}

fn inspect_pe_arch(path: &Path) -> std::io::Result<PeArch> {
    let mut file = std::fs::File::open(path)?;
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos)?;
    if &dos[0..2] != b"MZ" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "missing MZ header",
        ));
    }
    let e_lfanew = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
    use std::io::Seek;
    file.seek(std::io::SeekFrom::Start(e_lfanew))?;
    let mut pe_hdr = [0u8; 6];
    file.read_exact(&mut pe_hdr)?;
    if &pe_hdr[0..4] != b"PE\0\0" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "missing PE signature",
        ));
    }
    let machine = u16::from_le_bytes([pe_hdr[4], pe_hdr[5]]);
    if machine == 0x8664 {
        Ok(PeArch::X64)
    } else {
        Ok(PeArch::Other(machine))
    }
}

/// Process-wide store of `ITrafficMonitor` host COM objects whose `m_pApp` pointers were
/// handed to initialized plugin DLLs. Because initialized `ITMPlugin` DLLs are kept pinned
/// until `ExitProcess`, their background worker threads can continue calling `ITrafficMonitor`
/// methods after `PluginManager` is dropped.
static PINNED_HOSTS: Mutex<Vec<Box<TrafficMonitorComObject>>> = Mutex::new(Vec::new());

/// Manages loaded TrafficMonitor C++ plugins (`ITMPlugin` / `IPluginItem`) and the shared
/// `ITrafficMonitor` host interface.
///
/// When any real DLL (`HMODULE`) plugin is initialized (`has_pinned_dlls == true`), both the
/// plugin `HMODULE`s and `host_obj` (`ITrafficMonitor*`) remain intentionally pinned for the
/// lifetime of the process (moving `host_obj` into `PINNED_HOSTS` on `Drop`) so lingering
/// plugin background threads never dereference freed `m_pApp` memory. Mock-only managers
/// (`has_pinned_dlls == false`) drop `host_obj` normally.
pub struct PluginManager {
    plugins: Vec<LoadedPlugin>,
    extended_info: ExtendedInfoSettings,
    shared: Arc<PluginHostShared>,
    host_obj: Option<Box<TrafficMonitorComObject>>,
    has_pinned_dlls: bool,
}

impl PluginManager {
    pub fn new(config: PluginHostConfig, extended_info: ExtendedInfoSettings) -> Self {
        let shared = Arc::new(PluginHostShared::new(config));
        let host_obj = Some(TrafficMonitorComObject::new_boxed(Arc::clone(&shared)));
        Self {
            plugins: Vec::new(),
            extended_info,
            shared,
            host_obj,
            has_pinned_dlls: false,
        }
    }

    pub fn from_app_config(
        config_dir: &Path,
        app_cfg: &AppConfig,
        on_notify: Option<NotifyCallback>,
        on_string_res: Option<StringResCallback>,
    ) -> Self {
        let host_cfg = PluginHostConfig {
            config_dir: config_dir.to_path_buf(),
            main_format: app_cfg.main_wnd.format.clone(),
            taskbar_format: app_cfg.taskbar.format.clone(),
            swap_up_down: app_cfg.main_wnd.swap_up_down,
            on_notify,
            on_string_res,
            ..Default::default()
        };
        let ext = ExtendedInfoSettings::from_app_config(app_cfg);
        Self::new(host_cfg, ext)
    }

    pub fn plugins_dir(&self) -> &Path {
        &self.shared.plugins_dir
    }

    pub fn shared_state(&self) -> &Arc<PluginHostShared> {
        &self.shared
    }

    pub fn host_raw_ptr(&mut self) -> *mut ITrafficMonitorRaw {
        self.host_obj
            .as_deref_mut()
            .expect("PluginManager host_obj is only taken in Drop")
            .as_raw_mut()
    }

    pub fn ensure_plugins_dir(&self) -> Result<(), PluginError> {
        std::fs::create_dir_all(&self.shared.plugins_dir)?;
        Ok(())
    }

    /// Discovers and loads all `*.dll` plugins inside `<config_dir>\plugins\`, skipping
    /// any file names listed in `disabled_file_names`.
    pub fn load_plugins(&mut self, disabled_file_names: &[String]) -> Result<(), PluginError> {
        self.discover(disabled_file_names, false)
    }

    pub fn discover(
        &mut self,
        disabled_file_names: &[String],
        isolated: bool,
    ) -> Result<(), PluginError> {
        self.ensure_plugins_dir()?;
        let entries = std::fs::read_dir(&self.shared.plugins_dir)?;
        let mut dll_paths: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
            {
                dll_paths.push(path);
            }
        }
        dll_paths.sort();

        for path in dll_paths {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            if disabled_file_names
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&file_name))
            {
                self.plugins.push(LoadedPlugin {
                    file_path: path,
                    file_name,
                    state: PluginState::Disabled,
                    api_version: 0,
                    metadata: PluginMetadata::default(),
                    hmodule: None,
                    raw_plugin: std::ptr::null_mut(),
                    items: Vec::new(),
                    remote: None,
                });
                continue;
            }
            if isolated {
                let remote = Remote::spawn(&path);
                self.plugins.push(LoadedPlugin {
                    file_path: path,
                    file_name,
                    state: PluginState::ModuleLoadFailed("Starting helper".into()),
                    api_version: 0,
                    metadata: PluginMetadata::default(),
                    hmodule: None,
                    raw_plugin: std::ptr::null_mut(),
                    items: vec![],
                    remote: Some(remote),
                });
            } else {
                let _ = self.load_plugin_file(&path);
            }
        }

        Ok(())
    }

    /// Loads a single plugin DLL from `path` (useful for tests or explicit paths) while still
    /// initializing `<config_dir>\plugins\` on disk before `OnInitialize`.
    pub fn load_plugin_file(&mut self, path: &Path) -> Result<usize, PluginError> {
        self.ensure_plugins_dir()?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();

        #[cfg(not(target_arch = "x86_64"))]
        {
            let msg = format!(
                "x64 TrafficMonitor plugin DLL '{}' is unsupported on '{}' architecture",
                file_name,
                std::env::consts::ARCH
            );
            self.plugins.push(LoadedPlugin {
                file_path: path.to_path_buf(),
                file_name,
                state: PluginState::UnsupportedArchitecture(msg),
                api_version: 0,
                metadata: PluginMetadata::default(),
                hmodule: None,
                raw_plugin: std::ptr::null_mut(),
                items: Vec::new(),
                remote: None,
            });
            return Err(PluginError::UnsupportedArchitecture);
        }

        #[cfg(target_arch = "x86_64")]
        {
            match inspect_pe_arch(path) {
                Ok(PeArch::X64) => {}
                Ok(PeArch::Other(machine)) => {
                    let msg = format!(
                        "plugin DLL '{file_name}' has PE machine 0x{machine:04X}; expected x64 (0x8664)"
                    );
                    self.plugins.push(LoadedPlugin {
                        file_path: path.to_path_buf(),
                        file_name,
                        state: PluginState::UnsupportedArchitecture(msg),
                        api_version: 0,
                        metadata: PluginMetadata::default(),
                        hmodule: None,
                        raw_plugin: std::ptr::null_mut(),
                        items: Vec::new(),
                        remote: None,
                    });
                    return Err(PluginError::UnsupportedArchitecture);
                }
                Err(err) => {
                    self.plugins.push(LoadedPlugin {
                        file_path: path.to_path_buf(),
                        file_name,
                        state: PluginState::ModuleLoadFailed(err.to_string()),
                        api_version: 0,
                        metadata: PluginMetadata::default(),
                        hmodule: None,
                        raw_plugin: std::ptr::null_mut(),
                        items: Vec::new(),
                        remote: None,
                    });
                    return Err(PluginError::Io(err));
                }
            }

            let wide_path = to_wide_null(&path.to_string_lossy());
            let hmodule = match unsafe { LoadLibraryW(PCWSTR(wide_path.as_ptr())) } {
                Ok(m) => m,
                Err(err) => {
                    self.plugins.push(LoadedPlugin {
                        file_path: path.to_path_buf(),
                        file_name,
                        state: PluginState::ModuleLoadFailed(err.to_string()),
                        api_version: 0,
                        metadata: PluginMetadata::default(),
                        hmodule: None,
                        raw_plugin: std::ptr::null_mut(),
                        items: Vec::new(),
                        remote: None,
                    });
                    return Err(PluginError::LoadLibraryFailed {
                        path: path.to_path_buf(),
                        source: err,
                    });
                }
            };

            let proc_addr = unsafe {
                GetProcAddress(hmodule, PCSTR(c"TMPluginGetInstance".as_ptr().cast::<u8>()))
            };
            let Some(proc_fn) = proc_addr else {
                unsafe {
                    let _ = FreeLibrary(hmodule);
                }
                self.plugins.push(LoadedPlugin {
                    file_path: path.to_path_buf(),
                    file_name,
                    state: PluginState::FunctionGetFailed(
                        "missing export TMPluginGetInstance".to_string(),
                    ),
                    api_version: 0,
                    metadata: PluginMetadata::default(),
                    hmodule: None,
                    raw_plugin: std::ptr::null_mut(),
                    items: Vec::new(),
                    remote: None,
                });
                return Err(PluginError::MissingEntrypoint {
                    path: path.to_path_buf(),
                });
            };

            let get_instance: TMPluginGetInstanceFn = unsafe { std::mem::transmute(proc_fn) };
            let raw_plugin = unsafe { get_instance() };
            if raw_plugin.is_null() {
                unsafe {
                    let _ = FreeLibrary(hmodule);
                }
                self.plugins.push(LoadedPlugin {
                    file_path: path.to_path_buf(),
                    file_name,
                    state: PluginState::FunctionGetFailed(
                        "TMPluginGetInstance returned null".to_string(),
                    ),
                    api_version: 0,
                    metadata: PluginMetadata::default(),
                    hmodule: None,
                    raw_plugin: std::ptr::null_mut(),
                    items: Vec::new(),
                    remote: None,
                });
                return Err(PluginError::NullPluginInstance {
                    path: path.to_path_buf(),
                });
            }

            let idx =
                self.register_raw_plugin(path.to_path_buf(), file_name, Some(hmodule), raw_plugin)?;
            Ok(idx)
        }
    }

    /// Registers an already-instantiated raw `ITMPlugin` pointer (also used by mock ABI tests).
    ///
    /// # Safety
    /// `raw_plugin` must remain valid until `PluginManager` is dropped (or `unload_all` is called).
    pub unsafe fn register_mock_plugin(
        &mut self,
        file_name: impl Into<String>,
        raw_plugin: *mut ITMPluginRaw,
    ) -> Result<usize, PluginError> {
        self.ensure_plugins_dir()?;
        let name = file_name.into();
        let path = self.shared.plugins_dir.join(&name);
        self.register_raw_plugin(path, name, None, raw_plugin)
    }

    fn register_raw_plugin(
        &mut self,
        file_path: PathBuf,
        file_name: String,
        hmodule: Option<HMODULE>,
        raw_plugin: *mut ITMPluginRaw,
    ) -> Result<usize, PluginError> {
        let api_version = unsafe {
            let vtbl = &*(*raw_plugin).vptr;
            (vtbl.get_api_version)(raw_plugin)
        };
        if api_version <= 0 {
            if let Some(hmod) = hmodule {
                unsafe {
                    let _ = FreeLibrary(hmod);
                }
            }
            self.plugins.push(LoadedPlugin {
                file_path: file_path.clone(),
                file_name,
                state: PluginState::VersionNotSupported(api_version),
                api_version,
                metadata: PluginMetadata::default(),
                hmodule: None,
                raw_plugin: std::ptr::null_mut(),
                items: Vec::new(),
                remote: None,
            });
            return Err(PluginError::UnsupportedApiVersion {
                path: file_path,
                version: api_version,
            });
        }

        // Order requirement: `<config_dir>\plugins\` MUST exist on disk BEFORE OnInitialize(pApp).
        self.ensure_plugins_dir()?;
        if hmodule.is_some() {
            // Once an initialized DLL is registered (api_version > 0), keep both its HMODULE
            // and this manager's ITrafficMonitor host object pinned until ExitProcess.
            self.has_pinned_dlls = true;
        }
        if api_version >= 7 {
            let app_ptr = self.host_raw_ptr();
            unsafe {
                let vtbl = &*(*raw_plugin).vptr;
                (vtbl.on_initialize)(raw_plugin, app_ptr);
            }
        }

        let mut plugin = LoadedPlugin {
            file_path,
            file_name,
            state: PluginState::Loaded,
            api_version,
            metadata: PluginMetadata::default(),
            hmodule,
            raw_plugin,
            items: Vec::new(),
            remote: None,
        };

        if api_version >= 2 {
            plugin.push_extended_info(&self.extended_info, &self.shared.plugins_dir_w);
        }

        plugin.metadata = unsafe {
            let vtbl = &*(*raw_plugin).vptr;
            PluginMetadata {
                name: read_wide_ptr((vtbl.get_info)(raw_plugin, PluginInfoIndex::Name as i32)),
                description: read_wide_ptr((vtbl.get_info)(
                    raw_plugin,
                    PluginInfoIndex::Description as i32,
                )),
                author: read_wide_ptr((vtbl.get_info)(raw_plugin, PluginInfoIndex::Author as i32)),
                copyright: read_wide_ptr((vtbl.get_info)(
                    raw_plugin,
                    PluginInfoIndex::Copyright as i32,
                )),
                version: read_wide_ptr((vtbl.get_info)(
                    raw_plugin,
                    PluginInfoIndex::Version as i32,
                )),
                url: read_wide_ptr((vtbl.get_info)(raw_plugin, PluginInfoIndex::Url as i32)),
            }
        };

        let mut item_idx = 0i32;
        loop {
            let item_ptr = unsafe {
                let vtbl = &*(*raw_plugin).vptr;
                (vtbl.get_item)(raw_plugin, item_idx)
            };
            if item_ptr.is_null() {
                break;
            }
            let (id, name) = unsafe {
                let item_vtbl = &*(*item_ptr).vptr;
                (
                    read_wide_ptr((item_vtbl.get_item_id)(item_ptr)),
                    read_wide_ptr((item_vtbl.get_item_name)(item_ptr)),
                )
            };
            plugin.items.push(CachedItemEntry {
                raw: item_ptr,
                id,
                name,
            });
            item_idx += 1;
        }

        self.plugins.push(plugin);
        Ok(self.plugins.len() - 1)
    }

    /// Clears all tracked plugin wrappers.
    ///
    /// Initialized DLL `HMODULE`s remain pinned in the process until `ExitProcess` rather
    /// than calling `FreeLibrary`, avoiding `DllMain` Loader Lock timeouts and lingering
    /// worker thread crashes.
    pub fn unload_all(&mut self) {
        self.plugins.clear();
    }

    pub fn plugins(&self) -> &[LoadedPlugin] {
        &self.plugins
    }

    pub fn plugin(&self, index: usize) -> Option<&LoadedPlugin> {
        self.plugins.get(index)
    }

    pub fn all_items(&self) -> Vec<(usize, usize, PluginItemRef<'_>)> {
        let mut out = Vec::new();
        for (p_idx, plugin) in self.plugins.iter().enumerate() {
            if !plugin.is_loaded() {
                continue;
            }
            for (i_idx, item) in plugin.items().enumerate() {
                out.push((p_idx, i_idx, item));
            }
        }
        out
    }

    pub fn item_ids(&self) -> Vec<String> {
        self.all_items()
            .into_iter()
            .map(|(_, _, item)| item.id().to_string())
            .collect()
    }

    pub fn item_by_id(&self, item_id: &str) -> Option<(usize, usize, PluginItemRef<'_>)> {
        for (p_idx, plugin) in self.plugins.iter().enumerate() {
            if !plugin.is_loaded() {
                continue;
            }
            for (i_idx, item) in plugin.items().enumerate() {
                if item.id() == item_id {
                    return Some((p_idx, i_idx, item));
                }
            }
        }
        None
    }

    pub fn update_host_formats(
        &self,
        main_fmt: PublicFormatSettings,
        taskbar_fmt: PublicFormatSettings,
        swap_up_down: bool,
    ) {
        self.shared.set_formats(main_fmt, taskbar_fmt, swap_up_down);
    }

    pub fn update_dpi(&self, main_dpi: i32, taskbar_dpi: i32) {
        self.shared.set_dpi(main_dpi, taskbar_dpi);
    }

    pub fn update_hwnds(&self, main_hwnd: isize, taskbar_hwnd: isize) {
        self.shared.set_hwnds(main_hwnd, taskbar_hwnd);
    }

    pub fn update_theme_color(&self, color: ColorRef) {
        self.shared.set_theme_color(color.0);
    }

    pub fn update_language_id(&self, lang_id: u16) {
        self.shared.set_language_id(lang_id);
    }

    pub fn push_extended_info(&mut self, settings: ExtendedInfoSettings) {
        self.extended_info = settings;
        for plugin in &self.plugins {
            plugin.push_extended_info(&self.extended_info, &self.shared.plugins_dir_w);
        }
    }

    /// Updates the shared snapshot and dispatches `DataRequired()` + `OnMonitorInfo(&MonitorInfoRaw)`
    /// to every loaded plugin.
    pub fn poll_all(&self, snapshot: &MonitorSnapshot) {
        self.shared.update_snapshot(snapshot.clone());
        let raw_info = MonitorInfoRaw::from(snapshot);
        for plugin in &self.plugins {
            if plugin.is_loaded() {
                plugin.data_required();
                plugin.on_monitor_info(&raw_info);
            }
        }
    }
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        self.plugins.clear();
        if self.has_pinned_dlls
            && let Some(host) = self.host_obj.take()
        {
            PINNED_HOSTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(host);
        }
    }
}

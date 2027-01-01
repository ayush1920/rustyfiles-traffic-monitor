//! Modular Windows 11 Direct2D + DirectWrite Fluent Settings Window for TrafficMonitor.
//!
//! 4 cohesive tabs:
//! - Tab 0 (`appearance`): Live WYSIWYG preview, DeskKeep-aligned Surface & Theme, Typography, Frame.
//! - Tab 1 (`hud_dock`): Independent RustyFiles Dock, Standalone HUD, and Taskbar Window toggles, merged Floating
//!   capabilities (custom TrafficMonitor skins, click-through, lock, fullscreen hide, expanded skin),
//!   multi-monitor Free-Flow / Edge Snap with reset-on-toggle safety, Display Items, Layout, Interaction.
//! - Tab 2 (`plugins`): Capability-driven AI Quota Providers (Auto/Manual creds), Legacy DLLs, Portable.
//! - Tab 3 (`system`): Network Adapter, Hardware & Thermal Sensors, Storage Drives, Alerts, Startup.

mod appearance;
mod hud_dock;
mod plugins;
mod system;

use crate::dcomp::DCompPresenter;
use crate::events::{UiEvent, push_ui_event};
use crate::fluent_ui::{
    BtnVariant, D2dPainter, FluentPalette, FluentUi, FrameInput, RectF, TextAlign, TextStyle,
    UiState, blit_surface_to_hdc, handle_text_char,
};
use crate::gdi_util::LayeredSurface;
use crate::ipc::to_wide_null;
use crate::skin_render::list_available_skins;
use crate::ui_theme::{apply_window_appearance, handle_borderless_frame_msg};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use tm_config::{
    AcrylicBlur, AppConfig, CredentialMode, LookConfig, PLATFORMS, WindowLayer, WindowMaterial,
    provider_capability,
};
use tm_core::{ColorRef, DisplayItem, DoubleClickAction, MonitorSnapshot, format_speed};
use tm_engine::plugins::Extension;
use tm_engine::{Cell, ProviderLiveStatus, inspect_credentials};
use tm_plugin_host::{PluginManager, PluginState};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HWND_TOP, IsWindow,
    PostMessageW, RegisterClassW, SW_SHOW, SWP_NOMOVE, SetForegroundWindow, SetWindowPos,
    ShowWindow, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW, WS_POPUP,
    WS_THICKFRAME,
};
use windows::core::PCWSTR;

pub use crate::ui_dialogs_sub::{
    open_or_focus_connection_details, open_or_focus_history, open_plugin_details_dialog,
    refresh_secondary_appearance, update_connection_details, update_history_window,
};

const SETTINGS_CLASS: &str = "TrafficMonitorFluentSettingsWnd";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
pub(super) const EDGES: [&str; 4] = ["bottom", "top", "left", "right"];
pub(super) const ALIGNMENTS: [&str; 3] = ["left", "center", "right"];

// Text input IDs
pub(super) const INP_CUSTOM_LABEL: u32 = 1001;
pub(super) const INP_DBL_EXE: u32 = 1002;
pub(super) const INP_PROV_CREDS: u32 = 1010;
pub(super) const INP_PROV_ACCOUNT: u32 = 1011;
pub(super) const INP_PROV_HUB: u32 = 1012;
pub(super) const INP_PROV_PROXY: u32 = 1013;
pub(super) const INP_PROV_LABELS: u32 = 1015;
pub(super) const INP_PORTABLE_JSON: u32 = 1020;

// Dropdown IDs
pub(super) const DD_PANEL_DBL: u32 = 2002;
pub(super) const DD_HUD_SKIN: u32 = 2004;
pub(super) const DD_HUD_SKIN_DARK: u32 = 2005;
pub(super) const DD_HUD_SKIN_LIGHT: u32 = 2006;
pub(super) const DD_SYS_NET: u32 = 2007;
pub(super) const DD_SYS_CPU_SENSOR: u32 = 2008;
pub(super) const DD_SYS_HDD: u32 = 2009;
pub(super) const DD_PROV_PROFILE: u32 = 2010;

// Slider IDs
pub(super) const SLD_TINT: u32 = 3001;
pub(super) const SLD_RADIUS: u32 = 3002;
pub(super) const SLD_ITEM_SPACE: u32 = 3004;

#[derive(Clone, Debug)]
pub struct SettingsItemEntry {
    pub order_idx: usize,
    pub builtin: Option<DisplayItem>,
    pub plugin_id: Option<String>,
    pub title: String,
    pub enabled: bool,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct DllEntry {
    pub index: usize,
    pub name: String,
    pub file_name: String,
    pub state_label: String,
    pub loaded: bool,
    pub disabled_in_cfg: bool,
    pub item_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSelection {
    Builtin(usize),
    Dll(usize),
    Portable(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredAction {
    None,
    Close,
    Apply,
    Revert,
    ChooseFont,
    ChooseTextColor,
    ChooseBarColor,
    BrowsePanelApp,
    BrowseProviderCreds(usize),
    RefreshProviders,
    OpenHistory,
    OpenDetails,
    OpenPluginsFolder,
    OpenSkinsFolder,
    OpenConfigFolder,
    ImportLegacy,
    DllOptions(usize),
    DllDetails(usize),
    ToggleDllEnabled(usize),
}

pub struct SettingsState {
    pub hwnd: HWND,
    pub dpi: i32,
    pub config_dir: PathBuf,
    pub base_look: LookConfig,
    pub saved_cfg: AppConfig,
    pub draft: AppConfig,
    pub active_tab: usize,
    pub status_text: String,
    pub live_snap: MonitorSnapshot,
    pub provider_statuses: Vec<ProviderLiveStatus>,
    pub provider_cells: Vec<(Vec<Cell>, String)>,
    pub networks: Vec<String>,
    pub cpu_sensors: Vec<String>,
    pub disks: Vec<String>,
    pub sensor_backend: String,
    pub skins: Vec<String>,
    pub item_entries: Vec<SettingsItemEntry>,
    pub selected_item: usize,
    pub custom_label_buf: String,
    pub dlls: Vec<DllEntry>,
    pub extensions: Vec<Extension>,
    pub plugin_sel: PluginSelection,
    pub prov_labels_buf: String,
    pub portable_json_buf: String,
    pub ui: UiState,
}

thread_local! {
    static SETTINGS_STATE: RefCell<Option<SettingsState>> = const { RefCell::new(None) };
    static LAST_APPLIED_DRAFT: RefCell<Option<AppConfig>> = const { RefCell::new(None) };
    static LAST_SETTINGS_DWM: RefCell<Option<(bool, WindowMaterial, AcrylicBlur)>> = const { RefCell::new(None) };
    static SETTINGS_DCOMP: RefCell<Option<DCompPresenter>> = const { RefCell::new(None) };
}

fn sync_settings_dwm(hwnd: HWND, dark: bool, app: &tm_config::AppearanceConfig, force: bool) {
    let key = (dark, app.material, app.acrylic_blur);
    let needs = force
        || LAST_SETTINGS_DWM.with(|c| c.try_borrow().ok().and_then(|g| *g) != Some(key));
    if needs {
        apply_window_appearance(hwnd, dark, app);
        LAST_SETTINGS_DWM.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(key);
            }
        });
    }
}

fn signed_lo_hi(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn invalidate(hwnd: HWND) {
    if !hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

pub(super) fn dbl_action_names() -> Vec<String> {
    vec![
        "Connection Details".into(),
        "Traffic History".into(),
        "Show / Hide More Info".into(),
        "Open Options".into(),
        "Task Manager".into(),
        "Open Specified App".into(),
        "Change Skin".into(),
        "None".into(),
    ]
}

pub(super) fn dbl_action_to_idx(a: DoubleClickAction) -> usize {
    match a {
        DoubleClickAction::ConnectionInfo => 0,
        DoubleClickAction::HistoryTraffic => 1,
        DoubleClickAction::ShowMoreInfo => 2,
        DoubleClickAction::Options => 3,
        DoubleClickAction::TaskManager => 4,
        DoubleClickAction::SpecificApp => 5,
        DoubleClickAction::ChangeSkin => 6,
        DoubleClickAction::None => 7,
    }
}

pub(super) fn idx_to_dbl_action(i: usize) -> DoubleClickAction {
    match i {
        0 => DoubleClickAction::ConnectionInfo,
        1 => DoubleClickAction::HistoryTraffic,
        2 => DoubleClickAction::ShowMoreInfo,
        3 => DoubleClickAction::Options,
        4 => DoubleClickAction::TaskManager,
        5 => DoubleClickAction::SpecificApp,
        6 => DoubleClickAction::ChangeSkin,
        _ => DoubleClickAction::None,
    }
}

pub(super) fn layer_to_idx(layer: WindowLayer) -> usize {
    match layer {
        WindowLayer::AlwaysOnTop => 0,
        WindowLayer::Normal => 1,
        WindowLayer::Desktop => 2,
    }
}

pub(super) fn idx_to_layer(idx: usize) -> WindowLayer {
    match idx {
        1 => WindowLayer::Normal,
        2 => WindowLayer::Desktop,
        _ => WindowLayer::AlwaysOnTop,
    }
}

fn build_item_entries(cfg: &AppConfig, plugins: &PluginManager) -> Vec<SettingsItemEntry> {
    let p_items = plugins.all_items();
    let plugin_ids: Vec<String> = p_items.iter().map(|(_, _, it)| it.id().to_string()).collect();
    let order = cfg.taskbar_item_order(&plugin_ids);
    let set = cfg.display_item_set();
    let mut entries = Vec::new();
    for idx in order.order {
        if let Some(bi) = DisplayItem::from_index(idx) {
            entries.push(SettingsItemEntry {
                order_idx: idx,
                builtin: Some(bi),
                plugin_id: None,
                title: bi.display_name().to_string(),
                enabled: set.contains(bi),
                label: cfg.taskbar_label(bi),
            });
        } else {
            let p_pos = idx - DisplayItem::COUNT;
            if let Some((_, _, it)) = p_items.get(p_pos) {
                let pid = it.id().to_string();
                let label = cfg
                    .taskbar
                    .plugin_display_strings
                    .get(&pid)
                    .cloned()
                    .unwrap_or_else(|| it.label_text());
                entries.push(SettingsItemEntry {
                    order_idx: idx,
                    builtin: None,
                    plugin_id: Some(pid.clone()),
                    title: format!("{} (Plugin)", it.name()),
                    enabled: cfg.taskbar.plugin_display_items.iter().any(|x| x == &pid),
                    label,
                });
            }
        }
    }
    entries
}

fn build_dll_entries(cfg: &AppConfig, plugins: &PluginManager) -> Vec<DllEntry> {
    plugins
        .plugins()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let disabled_in_cfg = cfg
                .plugins
                .disabled
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&p.file_name));
            let name = if p.metadata.name.is_empty() {
                p.file_name.clone()
            } else {
                p.metadata.name.clone()
            };
            let state_label = match p.state {
                PluginState::Loaded => "Loaded".into(),
                PluginState::Disabled => "Disabled".into(),
                _ => format!("{:?}", p.state),
            };
            DllEntry {
                index: i,
                name,
                file_name: p.file_name.clone(),
                state_label,
                loaded: p.is_loaded(),
                disabled_in_cfg,
                item_count: p.item_count(),
            }
        })
        .collect()
}

fn default_provider_statuses(cfg: &AppConfig) -> Vec<ProviderLiveStatus> {
    (0..PLATFORMS.len())
        .map(|i| {
            let src = &cfg.providers.sources[i];
            let creds = inspect_credentials(i, src, &cfg.providers.hub_url);
            ProviderLiveStatus {
                index: i,
                enabled: src.enabled,
                title: String::new(),
                status: if src.enabled {
                    "Ready".into()
                } else if creds.detected {
                    "Detected".into()
                } else {
                    "Not Linked".into()
                },
                updated: 0,
                bucket_count: 0,
                credentials: creds,
            }
        })
        .collect()
}

pub(super) fn sync_provider_buffers(st: &mut SettingsState) {
    if let PluginSelection::Builtin(i) = st.plugin_sel {
        let opt = &st.draft.providers.options[i];
        st.prov_labels_buf = opt
            .labels
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
    } else if let PluginSelection::Portable(idx) = st.plugin_sel
        && let Some(Extension::Process { path, .. }) = st.extensions.get(idx)
    {
        st.portable_json_buf = st
            .draft
            .providers
            .plugin_options
            .get(path)
            .cloned()
            .unwrap_or_else(|| "{}".to_string());
    }
}

pub(super) fn commit_provider_buffers(st: &mut SettingsState) {
    if let PluginSelection::Builtin(i) = st.plugin_sel {
        st.draft.providers.options[i].labels = st
            .prov_labels_buf
            .split(',')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect();
    }
}

pub(super) fn sync_items_to_draft(st: &mut SettingsState) {
    let mut set = tm_core::DisplayItemSet::empty();
    let mut plugin_items = Vec::new();
    let mut order = Vec::with_capacity(st.item_entries.len());
    for entry in &st.item_entries {
        order.push(entry.order_idx);
        if let Some(bi) = entry.builtin {
            if entry.enabled {
                set.add(bi);
            }
            st.draft
                .taskbar
                .display_strings
                .insert(bi.ini_key_name().to_string(), entry.label.clone());
        } else if let Some(ref pid) = entry.plugin_id {
            if entry.enabled {
                plugin_items.push(pid.clone());
            }
            st.draft
                .taskbar
                .plugin_display_strings
                .insert(pid.clone(), entry.label.clone());
        }
    }
    st.draft.set_display_item_set(&set);
    st.draft.taskbar.plugin_display_items = plugin_items;
    st.draft.taskbar.item_order = order;
}

fn open_folder_explorer(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

fn adapter_dropdown_label(a: &tm_core::AdapterInfo) -> String {
    if !a.description.is_empty() {
        a.description.clone()
    } else if !a.friendly_name.is_empty() {
        a.friendly_name.clone()
    } else {
        a.name.clone()
    }
}

fn build_network_dropdown_items(cfg: &AppConfig, adapters: &[tm_core::AdapterInfo]) -> Vec<String> {
    let mut networks = vec!["Auto Select".to_string(), "Select All".to_string()];
    let target = cfg.connection.connection_name.trim();
    let mut matched_target_in_list = false;

    for a in adapters {
        if !cfg.general.show_all_interface && a.is_loopback {
            continue;
        }
        let label = adapter_dropdown_label(a);
        if label.is_empty() {
            continue;
        }
        if !target.is_empty()
            && (a.description.eq_ignore_ascii_case(target)
                || a.friendly_name.eq_ignore_ascii_case(target)
                || a.name.eq_ignore_ascii_case(target))
        {
            matched_target_in_list = true;
        }
        if !networks
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&label))
        {
            networks.push(label);
        }
    }

    if !target.is_empty()
        && !matched_target_in_list
        && !networks.iter().any(|n| n.eq_ignore_ascii_case(target))
    {
        networks.push(target.to_string());
    }
    networks
}

pub(super) fn refresh_networks_from_os(st: &mut SettingsState) {
    let raw = tm_metrics::discover_adapters();
    let visible = tm_metrics::filter_visible_adapters(
        &raw,
        st.draft.general.show_all_interface,
        &st.draft.general.connections_hide,
    );
    let infos: Vec<tm_core::AdapterInfo> =
        visible.into_iter().map(|a| a.to_adapter_info()).collect();
    st.networks = build_network_dropdown_items(&st.draft, &infos);
}

pub(super) fn resolve_selected_network_dropdown_idx(st: &SettingsState) -> usize {
    if st.draft.connection.select_all {
        return 1;
    }
    let target = st.draft.connection.connection_name.trim();
    if st.draft.connection.auto_select || target.is_empty() {
        return 0;
    }
    if let Some(pos) = st
        .networks
        .iter()
        .skip(2)
        .position(|n| n.eq_ignore_ascii_case(target))
    {
        return pos + 2;
    }
    if let Some(adapter) = st.live_snap.adapters.iter().find(|a| {
        a.description.eq_ignore_ascii_case(target)
            || a.friendly_name.eq_ignore_ascii_case(target)
            || a.name.eq_ignore_ascii_case(target)
    }) {
        let lbl = adapter_dropdown_label(adapter);
        if let Some(pos) = st
            .networks
            .iter()
            .skip(2)
            .position(|n| n.eq_ignore_ascii_case(&lbl))
        {
            return pos + 2;
        }
    }
    0
}

fn build_cpu_sensor_dropdown_items(cfg: &AppConfig, discovered: &[String]) -> Vec<String> {
    let mut out = vec![tm_metrics::AVERAGE_TEMPERATURE_LABEL.to_string()];
    for s in discovered {
        let t = s.trim();
        if !t.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    let cur = cfg.general.cpu_core_name.trim();
    if !cur.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(cur)) {
        out.push(cur.to_string());
    }
    out
}

fn build_disk_dropdown_items(cfg: &AppConfig, discovered: &[String]) -> Vec<String> {
    let mut out = vec!["_Total".to_string()];
    for d in discovered {
        let t = d.trim();
        if !t.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    let cur = cfg.general.hard_disk_name.trim();
    if !cur.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(cur)) {
        out.push(cur.to_string());
    }
    out
}

pub fn open_or_focus_settings(
    config_dir: &Path,
    cfg: &AppConfig,
    look: &LookConfig,
    plugins: &PluginManager,
    adapters: &[tm_core::AdapterInfo],
) -> HWND {
    let existing = SETTINGS_STATE.with(|s| {
        s.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.hwnd))
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        if !cfg!(test) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return hwnd;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return HWND::default();
        };
        let cls_w = to_wide_null(SETTINGS_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(settings_wnd_proc),
            hInstance: hinst.into(),
            hIcon: crate::gdi_util::load_app_icon(32, true).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("TrafficMonitor Settings");
        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_THICKFRAME,
            120,
            72,
            764,
            660,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return HWND::default();
        }
        crate::gdi_util::apply_window_app_icon(hwnd);

        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(764), s(660), SWP_NOMOVE);
        let presenter = DCompPresenter::create(hwnd, s(764), s(660));
        SETTINGS_DCOMP.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = presenter;
            }
        });
        let eff = cfg.effective_look(look);
        sync_settings_dwm(hwnd, eff.is_dark(), &cfg.appearance, true);

        let networks = build_network_dropdown_items(cfg, adapters);
        let mut skins = vec!["(Built-in Card)".to_string()];
        skins.extend(list_available_skins(config_dir));

        let item_entries = build_item_entries(cfg, plugins);
        let custom_label_buf = item_entries
            .first()
            .map(|e| e.label.clone())
            .unwrap_or_default();
        let dlls = build_dll_entries(cfg, plugins);
        let extensions = tm_engine::plugins::extensions(
            &config_dir.join("plugins"),
            &cfg.providers.plugins,
            dlls.len(),
        )
        .into_iter()
        .filter(|e| matches!(e, Extension::Process { .. }))
        .collect();
        let provider_statuses = default_provider_statuses(cfg);

        let mut st = SettingsState {
            hwnd,
            dpi,
            config_dir: config_dir.to_path_buf(),
            base_look: look.clone(),
            saved_cfg: cfg.clone(),
            draft: cfg.clone(),
            active_tab: 0,
            status_text: format!("Saved · {}", cfg.panel.slot_label()),
            live_snap: MonitorSnapshot::default(),
            provider_statuses,
            provider_cells: Vec::new(),
            networks,
            cpu_sensors: build_cpu_sensor_dropdown_items(cfg, &[]),
            disks: build_disk_dropdown_items(cfg, &[]),
            sensor_backend: String::new(),
            skins,
            item_entries,
            selected_item: 0,
            custom_label_buf,
            dlls,
            extensions,
            plugin_sel: PluginSelection::Builtin(0),
            prov_labels_buf: String::new(),
            portable_json_buf: "{}".into(),
            ui: UiState::default(),
        };
        sync_provider_buffers(&mut st);

        SETTINGS_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(st);
            }
        });
        invalidate(hwnd);
        if !cfg!(test) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        hwnd
    }
}

pub fn settings_hwnd_if_open() -> isize {
    SETTINGS_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.hwnd))
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
            .map(|h| h.0 as isize)
            .unwrap_or(0)
    })
}

pub fn close_all_dialogs() {
    let hwnd = SETTINGS_STATE.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd)));
    if let Some(h) = hwnd {
        unsafe {
            if !h.0.is_null() && IsWindow(Some(h)).as_bool() {
                let _ = DestroyWindow(h);
            }
        }
    }
    SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = None;
        }
    });
    crate::ui_dialogs_sub::close_sub_dialogs();
}

pub fn set_settings_status(msg: &str) {
    let hwnd = SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.status_text = msg.to_string();
            return Some(st.hwnd);
        }
        None
    });
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

pub fn update_settings_live_snapshot(snap: &MonitorSnapshot) {
    let hwnd = SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.live_snap = snap.clone();
            return Some(st.hwnd);
        }
        None
    });
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

pub fn update_settings_sensor_metadata(cpu_sensors: &[String], disks: &[String], backend: &str) {
    let hwnd = SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.cpu_sensors = build_cpu_sensor_dropdown_items(&st.draft, cpu_sensors);
            st.disks = build_disk_dropdown_items(&st.draft, disks);
            st.sensor_backend = backend.to_string();
            return Some(st.hwnd);
        }
        None
    });
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

pub fn update_settings_provider_state(
    statuses: &[ProviderLiveStatus],
    cells: &[(Vec<Cell>, String)],
) {
    let hwnd = SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.provider_statuses = statuses.to_vec();
            st.provider_cells = cells.to_vec();
            return Some(st.hwnd);
        }
        None
    });
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

pub fn refresh_settings_from_config(cfg: &AppConfig, plugins: &PluginManager) {
    let info = SETTINGS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.saved_cfg = cfg.clone();
            st.draft = cfg.clone();
            st.status_text = format!("Saved · {}", cfg.panel.slot_label());
            st.item_entries = build_item_entries(cfg, plugins);
            st.dlls = build_dll_entries(cfg, plugins);
            st.provider_statuses = default_provider_statuses(cfg);
            if let Some(e) = st.item_entries.get(st.selected_item) {
                st.custom_label_buf = e.label.clone();
            }
            refresh_networks_from_os(st);
            sync_provider_buffers(st);
            let eff = st.draft.effective_look(&st.base_look);
            return Some((st.hwnd, eff.is_dark(), st.draft.appearance.clone()));
        }
        None
    });
    if let Some((h, dark, app)) = info {
        sync_settings_dwm(h, dark, &app, false);
        invalidate(h);
    }
}

pub fn take_settings_draft() -> Option<AppConfig> {
    LAST_APPLIED_DRAFT.with(|c| c.try_borrow_mut().ok()?.take())
}

fn run_open_file_dialog(hwnd: HWND, title: &str, filter_pairs: &[(&str, &str)]) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut filter_w: Vec<u16> = Vec::new();
    for (desc, pat) in filter_pairs {
        filter_w.extend(desc.encode_utf16());
        filter_w.push(0);
        filter_w.extend(pat.encode_utf16());
        filter_w.push(0);
    }
    filter_w.push(0);
    let title_w = to_wide_null(title);
    let mut file_buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        let nul = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..nul]);
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

fn run_choose_font(hwnd: HWND) {
    use windows::Win32::{Graphics::Gdi::LOGFONTW, UI::Controls::Dialogs::*};
    let current = SETTINGS_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.draft.taskbar.font.clone()))
    });
    let Some(current) = current else {
        return;
    };
    let mut face = LOGFONTW::default();
    for (d, ch) in face
        .lfFaceName
        .iter_mut()
        .take(31)
        .zip(current.name.encode_utf16())
    {
        *d = ch;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as i32 };
    face.lfHeight = -(current.size * dpi) / 72;
    let mut dlg = CHOOSEFONTW {
        lStructSize: std::mem::size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: hwnd,
        lpLogFont: &mut face,
        Flags: CF_SCREENFONTS
            | CF_INITTOLOGFONTSTRUCT
            | CF_LIMITSIZE
            | CF_NOSTYLESEL
            | CF_FORCEFONTEXIST,
        nSizeMin: 7,
        nSizeMax: 16,
        ..Default::default()
    };
    if unsafe { ChooseFontW(&mut dlg) }.as_bool() {
        let name = String::from_utf16_lossy(&face.lfFaceName)
            .trim_end_matches('\0')
            .to_string();
        let size = (dlg.iPointSize / 10).clamp(7, 16);
        SETTINGS_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut()
                && let Some(st) = g.as_mut()
            {
                st.draft.taskbar.font.name = name.clone();
                st.draft.taskbar.font.size = size;
                st.draft.main_wnd.font.name = name;
                st.draft.main_wnd.font.size = size;
            }
        });
        invalidate(hwnd);
    }
}

fn run_choose_color(hwnd: HWND, is_bar: bool) {
    use windows::Win32::UI::Controls::Dialogs::*;
    let initial = SETTINGS_STATE.with(|c| {
        c.try_borrow().ok().and_then(|g| {
            g.as_ref().map(|st| {
                if is_bar {
                    st.draft.taskbar.status_bar_color
                } else {
                    st.draft.taskbar.default_text_color
                }
            })
        })
    });
    let Some(initial) = initial else {
        return;
    };
    let mut custom = [COLORREF(0x00404040); 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: COLORREF(initial.0),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut cc) }.as_bool() {
        let chosen = ColorRef(cc.rgbResult.0 & 0x00FF_FFFF);
        SETTINGS_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut()
                && let Some(st) = g.as_mut()
            {
                if is_bar {
                    st.draft.taskbar.status_bar_color = chosen;
                } else {
                    st.draft.taskbar.default_text_color = chosen;
                    st.draft.taskbar.auto_adapt_light_theme = false;
                }
            }
        });
        invalidate(hwnd);
    }
}

/// Renders the entire 4-tab Settings window frame to `surf` and returns any deferred OS/App action.
pub fn render_settings_frame(
    st: &mut SettingsState,
    surf: &mut LayeredSurface,
    input: FrameInput,
) -> (DeferredAction, bool) {
    let scale = st.dpi.max(96) as f32 / 96.0;
    let w = surf.width as f32 / scale;
    let h = surf.height as f32 / scale;
    let eff = st.draft.effective_look(&st.base_look);
    let pal = FluentPalette::resolve(eff.is_dark(), &st.draft.appearance);
    let mut action = DeferredAction::None;
    let mut appearance_changed = false;

    let mut ui_state = std::mem::take(&mut st.ui);
    D2dPainter::with_surface(surf, st.dpi, pal.window_bg, |p| {
        let mut ui = FluentUi::new(p, &pal, &mut ui_state, input);
        ui.process_dropdown_hit(h);

        let pad = 18.0;
        let header_h = 50.0;
        let tab_h = 36.0;
        let footer_h = 50.0;

        // ---- Header Band ----
        ui.p.fill_rect(RectF::new(0.0, 0.0, w, header_h), pal.header_bg);
        ui.divider(0.0, header_h, w);

        let ico = RectF::new(pad, 12.0, 26.0, 26.0);
        ui.p.fill_rounded(ico, 6.0, pal.control_active);
        ui.p.stroke_rounded(ico, 6.0, 1.0, pal.accent.with_alpha(0.65));
        ui.p.line(ico.x + 5.0, ico.y + 16.0, ico.x + 10.0, ico.y + 11.0, 1.6, pal.accent_hi);
        ui.p.line(ico.x + 10.0, ico.y + 11.0, ico.x + 14.0, ico.y + 15.0, 1.6, pal.accent_hi);
        ui.p.line(ico.x + 14.0, ico.y + 15.0, ico.x + 21.0, ico.y + 8.0, 1.6, pal.green);

        ui.p.draw_text(
            "TrafficMonitor",
            RectF::new(pad + 34.0, 10.0, 118.0, 30.0),
            TextStyle::Title,
            TextAlign::Left,
            pal.text,
        );

        let live_fmt = &st.draft.taskbar.format;
        let pill_txt = format!(
            "{}  ·  ↑ {}  ↓ {}",
            st.draft.panel.slot_label(),
            format_speed(st.live_snap.up_speed_bps, live_fmt),
            format_speed(st.live_snap.down_speed_bps, live_fmt),
        );
        let pill_r = RectF::new(pad + 156.0, 13.0, (w - pad * 2.0 - 368.0).max(140.0), 24.0);
        ui.p.fill_rounded(pill_r, 6.0, pal.control);
        ui.p.stroke_rounded(pill_r, 6.0, 1.0, pal.border);
        ui.p.fill_circle(pill_r.x + 10.0, pill_r.y + 12.0, 3.0, pal.green);
        ui.p.draw_text(
            &pill_txt,
            RectF::new(pill_r.x + 18.0, pill_r.y, (pill_r.w - 24.0).max(40.0), pill_r.h),
            TextStyle::MonoSmall,
            TextAlign::Left,
            pal.text_muted,
        );

        if ui.button(
            RectF::new(w - pad - 202.0, 12.0, 72.0, 26.0),
            "History",
            BtnVariant::Secondary,
        ) {
            action = DeferredAction::OpenHistory;
        }
        if ui.button(
            RectF::new(w - pad - 124.0, 12.0, 88.0, 26.0),
            "Link Details",
            BtnVariant::Secondary,
        ) {
            action = DeferredAction::OpenDetails;
        }
        let close_r = RectF::new(w - pad - 28.0, 12.0, 28.0, 26.0);
        let close_hov = ui.hovered(close_r);
        if close_hov {
            ui.p.fill_rounded(close_r, 5.0, pal.red.with_alpha(0.22));
            ui.p.stroke_rounded(close_r, 5.0, 1.0, pal.red.with_alpha(0.55));
        }
        let cx = close_r.x + close_r.w * 0.5;
        let cy = close_r.y + close_r.h * 0.5;
        let xcol = if close_hov { pal.red } else { pal.text_muted };
        ui.p.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.5, xcol);
        ui.p.line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.5, xcol);
        if ui.clicked_in(close_r) {
            action = DeferredAction::Close;
        }

        // ---- Navigation Tabs (Unified 4-tab layout) ----
        let tabs = ["Appearance", "HUD & Dock", "Plugins", "System"];
        let tab_y = header_h;
        ui.p.fill_rect(
            RectF::new(0.0, tab_y, w, tab_h),
            pal.header_bg.with_alpha(pal.header_bg.a * 0.72),
        );
        ui.divider(0.0, tab_y + tab_h, w);
        let mut tx = pad;
        for (i, name) in tabs.iter().enumerate() {
            let tw = match i {
                0 | 1 => 92.0,
                _ => 72.0,
            };
            let tr = RectF::new(tx, tab_y, tw, tab_h);
            let active = st.active_tab == i;
            let hov = ui.hovered(tr);
            ui.p.draw_text(
                name,
                tr,
                if active {
                    TextStyle::ControlBold
                } else {
                    TextStyle::Control
                },
                TextAlign::Center,
                if active {
                    pal.text
                } else if hov {
                    pal.text.with_alpha(0.85)
                } else {
                    pal.text_muted
                },
            );
            if active {
                ui.p.fill_rounded(
                    RectF::new(tr.x + 6.0, tr.bottom() - 2.5, tr.w - 12.0, 2.5),
                    1.2,
                    pal.accent_hi,
                );
            }
            if ui.clicked_in(tr) && st.active_tab != i {
                commit_provider_buffers(st);
                st.active_tab = i;
                ui.ui.scroll_y = 0.0;
                ui.ui.focused_input = None;
                ui.ui.open_dropdown = None;
            }
            tx += tw + 8.0;
        }

        // ---- Scrollable Content Viewport ----
        let vp = RectF::new(
            0.0,
            header_h + tab_h + 1.0,
            w,
            (h - header_h - tab_h - footer_h - 2.0).max(120.0),
        );
        ui.clip_rect = Some(vp);
        ui.p.push_clip(vp);

        let content_h = match st.active_tab {
            0 => appearance::draw_tab_appearance(
                &mut ui,
                st,
                vp,
                pad,
                &mut action,
                &mut appearance_changed,
            ),
            1 => hud_dock::draw_tab_hud_dock(&mut ui, st, vp, pad, &mut action),
            2 => plugins::draw_tab_plugins(&mut ui, st, vp, pad, &mut action),
            _ => system::draw_tab_system(&mut ui, st, vp, pad, &mut action),
        };
        ui.ui.max_scroll = (content_h - vp.h).max(0.0);
        ui.ui.scroll_y = ui.ui.scroll_y.clamp(0.0, ui.ui.max_scroll);

        ui.p.pop_clip();
        ui.clip_rect = None;
        ui.draw_scrollbar(vp, content_h, ui.ui.scroll_y);

        // ---- Sticky Footer Bar ----
        let fy = h - footer_h;
        ui.p.fill_rect(RectF::new(0.0, fy, w, footer_h), pal.header_bg);
        ui.divider(0.0, fy, w);
        let dirty = st.draft != st.saved_cfg;
        ui.p.fill_circle(
            pad + 4.0,
            fy + footer_h * 0.5,
            3.2,
            if dirty { pal.amber } else { pal.green },
        );
        let foot_msg = if dirty {
            format!("Unsaved changes · {}", st.draft.panel.slot_label())
        } else {
            st.status_text.clone()
        };
        let right_reserve = if dirty { 268.0 } else { 200.0 };
        ui.p.draw_text(
            &foot_msg,
            RectF::new(pad + 14.0, fy, (w - pad * 2.0 - right_reserve).max(80.0), footer_h),
            TextStyle::Small,
            TextAlign::Left,
            pal.text_muted,
        );
        if dirty
            && ui.button(
                RectF::new(w - pad - 258.0, fy + 10.0, 64.0, 30.0),
                "Revert",
                BtnVariant::Ghost,
            )
        {
            action = DeferredAction::Revert;
        }
        if ui.button(
            RectF::new(w - pad - 186.0, fy + 10.0, 108.0, 30.0),
            "Apply & Save",
            BtnVariant::Primary,
        ) {
            action = DeferredAction::Apply;
        }
        if ui.button(
            RectF::new(w - pad - 70.0, fy + 10.0, 70.0, 30.0),
            "Close",
            BtnVariant::Secondary,
        ) {
            action = DeferredAction::Close;
        }

        ui.render_dropdown_overlay(h);
    });
    st.ui = ui_state;

    (action, appearance_changed)
}

fn dispatch_settings_interaction(hwnd: HWND, input: FrameInput) {
    let outcome = SETTINGS_STATE.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else {
            return None;
        };
        let Some(st) = g.as_mut() else {
            return None;
        };
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut r);
        }
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);
        let mut surf = LayeredSurface::new(w, h)?;
        let (act, mut app_changed) = render_settings_frame(st, &mut surf, input);
        if matches!(act, DeferredAction::Revert) {
            st.draft = st.saved_cfg.clone();
            for e in &mut st.item_entries {
                if let Some(bi) = e.builtin {
                    e.enabled = st.draft.display_item_set().contains(bi);
                    e.label = st.draft.taskbar_label(bi);
                }
            }
            if let Some(e) = st.item_entries.get(st.selected_item) {
                st.custom_label_buf = e.label.clone();
            }
            sync_provider_buffers(st);
            st.status_text = "Reverted unsaved changes".into();
            app_changed = true;
        }
        let eff_dark = st.draft.effective_look(&st.base_look).is_dark();
        let app_cfg = st.draft.appearance.clone();
        let corner_radius = st.draft.panel.corner_radius;
        let cfg_dir = st.config_dir.clone();
        let apply_draft = if matches!(act, DeferredAction::Apply) {
            commit_provider_buffers(st);
            sync_items_to_draft(st);
            st.draft.normalize();
            st.saved_cfg = st.draft.clone();
            st.status_text = format!("Saved · {}", st.draft.panel.slot_label());
            Some(st.draft.clone())
        } else {
            None
        };
        Some((act, app_changed, eff_dark, app_cfg, corner_radius, cfg_dir, apply_draft))
    });

    let Some((act, app_changed, eff_dark, app_cfg, corner_radius, cfg_dir, apply_draft)) = outcome
    else {
        return;
    };
    if app_changed {
        sync_settings_dwm(hwnd, eff_dark, &app_cfg, false);
        if matches!(act, DeferredAction::Revert) {
            push_ui_event(UiEvent::ClearAppearancePreview);
        } else if apply_draft.is_none() {
            push_ui_event(UiEvent::PreviewAppearance {
                appearance: app_cfg.clone(),
                corner_radius,
            });
        }
    }
    if let Some(draft) = apply_draft {
        LAST_APPLIED_DRAFT.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(draft);
            }
        });
        push_ui_event(UiEvent::ConfigUpdatedFromUi);
    }
    match act {
        DeferredAction::None | DeferredAction::Apply | DeferredAction::Revert => {}
        DeferredAction::Close => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        DeferredAction::ChooseFont => run_choose_font(hwnd),
        DeferredAction::ChooseTextColor => run_choose_color(hwnd, false),
        DeferredAction::ChooseBarColor => run_choose_color(hwnd, true),
        DeferredAction::BrowsePanelApp => {
            if let Some(p) = run_open_file_dialog(
                hwnd,
                "Choose Double-Click Application",
                &[("Executables (*.exe)", "*.exe"), ("All Files (*.*)", "*.*")],
            ) {
                SETTINGS_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut()
                        && let Some(st) = g.as_mut()
                    {
                        st.draft.taskbar.double_click_exe = p;
                    }
                });
            }
        }
        DeferredAction::BrowseProviderCreds(i) => {
            let cap = provider_capability(i);
            let title = format!(
                "Select {} Credentials or Snapshot",
                cap.map_or("Provider", |c| c.name)
            );
            let filters: Vec<(&str, &str)> = match i {
                0 => vec![
                    ("Snapshot / Vault (*.json;*.dat)", "*.json;*.dat"),
                    ("All Files (*.*)", "*.*"),
                ],
                3 => vec![
                    ("GitHub CLI / Snapshot (*.yml;*.yaml;*.json)", "*.yml;*.yaml;*.json"),
                    ("All Files (*.*)", "*.*"),
                ],
                _ => vec![
                    ("Credentials / Snapshot (*.json)", "*.json"),
                    ("All Files (*.*)", "*.*"),
                ],
            };
            if let Some(p) = run_open_file_dialog(hwnd, &title, &filters) {
                SETTINGS_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut()
                        && let Some(st) = g.as_mut()
                    {
                        let src = &mut st.draft.providers.sources[i];
                        src.credential_mode = CredentialMode::Manual;
                        src.credentials_path = p;
                        src.snapshot.clear();
                    }
                });
            }
        }
        DeferredAction::RefreshProviders => {
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.status_text = "Refreshing provider quotas...".into();
                }
            });
            push_ui_event(UiEvent::RefreshProvidersNow);
        }
        DeferredAction::OpenHistory => push_ui_event(UiEvent::OpenHistoryDialog),
        DeferredAction::OpenDetails => push_ui_event(UiEvent::OpenConnectionDialog),
        DeferredAction::OpenPluginsFolder => open_folder_explorer(&cfg_dir.join("plugins")),
        DeferredAction::OpenSkinsFolder => open_folder_explorer(&cfg_dir.join("skins")),
        DeferredAction::OpenConfigFolder => open_folder_explorer(&cfg_dir),
        DeferredAction::ImportLegacy => push_ui_event(UiEvent::ImportLegacyConfigRequested),
        DeferredAction::DllOptions(i) => push_ui_event(UiEvent::InvokePluginOptions(i)),
        DeferredAction::DllDetails(i) => push_ui_event(UiEvent::OpenPluginDetailsDialog(i)),
        DeferredAction::ToggleDllEnabled(i) => push_ui_event(UiEvent::TogglePluginEnabled(i)),
    }
    invalidate(hwnd);
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let cur_dpi = SETTINGS_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.dpi))
            .unwrap_or(96)
    });
    if let Some(res) = handle_borderless_frame_msg(hwnd, msg, wparam, lparam, cur_dpi, 50.0, 224.0)
    {
        return res;
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let w = (r.right - r.left).max(1);
            let h = (r.bottom - r.top).max(1);
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && let Some(mut surf) = LayeredSurface::new(w, h)
                {
                    let _ = render_settings_frame(st, &mut surf, FrameInput::default());
                    let presented = SETTINGS_DCOMP.with(|dc| {
                        dc.try_borrow_mut()
                            .ok()
                            .and_then(|mut p| p.as_mut().map(|pr| pr.present(&surf)))
                            .unwrap_or(false)
                    });
                    if !presented {
                        blit_surface_to_hdc(&surf, hdc);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            let (px, py) = signed_lo_hi(lparam);
            let dragging_slider = SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    return st.ui.active_slider.is_some();
                }
                false
            });
            if dragging_slider {
                dispatch_settings_interaction(hwnd, FrameInput::default());
            } else {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && st.ui.active_slider.is_none()
                {
                    st.ui.mouse_x = -1000.0;
                    st.ui.mouse_y = -1000.0;
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (px, py) = signed_lo_hi(lparam);
            unsafe {
                let _ = SetCapture(hwnd);
            }
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = true;
                }
            });
            dispatch_settings_interaction(
                hwnd,
                FrameInput {
                    pressed: true,
                    ..Default::default()
                },
            );
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (px, py) = signed_lo_hi(lparam);
            unsafe {
                let _ = ReleaseCapture();
            }
            let was_slider = SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = false;
                    return st.ui.active_slider.take().is_some();
                }
                false
            });
            if !was_slider {
                dispatch_settings_interaction(
                    hwnd,
                    FrameInput {
                        clicked: true,
                        ..Default::default()
                    },
                );
            } else {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && st.ui.open_dropdown.is_none()
                {
                    st.ui.scroll_y = (st.ui.scroll_y - (delta as f32 / 120.0) * 52.0)
                        .clamp(0.0, st.ui.max_scroll);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_CHAR => {
            let ch = wparam.0 as u32;
            let changed = SETTINGS_STATE.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else {
                    return false;
                };
                let Some(st) = g.as_mut() else {
                    return false;
                };
                let Some(fid) = st.ui.focused_input else {
                    return false;
                };
                match fid {
                    INP_CUSTOM_LABEL => {
                        let ok = handle_text_char(&mut st.custom_label_buf, ch, false);
                        if ok && let Some(e) = st.item_entries.get_mut(st.selected_item) {
                            e.label = st.custom_label_buf.clone();
                            sync_items_to_draft(st);
                        }
                        ok
                    }
                    INP_DBL_EXE => {
                        handle_text_char(&mut st.draft.taskbar.double_click_exe, ch, false)
                    }
                    INP_PROV_CREDS => {
                        if let PluginSelection::Builtin(i) = st.plugin_sel {
                            let src = &mut st.draft.providers.sources[i];
                            if src.credentials_path.is_empty() && !src.snapshot.is_empty() {
                                src.credentials_path = std::mem::take(&mut src.snapshot);
                            }
                            src.credential_mode = CredentialMode::Manual;
                            handle_text_char(&mut src.credentials_path, ch, false)
                        } else {
                            false
                        }
                    }
                    INP_PROV_ACCOUNT => {
                        if let PluginSelection::Builtin(i) = st.plugin_sel {
                            handle_text_char(&mut st.draft.providers.sources[i].account, ch, false)
                        } else {
                            false
                        }
                    }
                    INP_PROV_HUB => handle_text_char(&mut st.draft.providers.hub_url, ch, false),
                    INP_PROV_PROXY => {
                        if let PluginSelection::Builtin(i) = st.plugin_sel {
                            handle_text_char(&mut st.draft.providers.sources[i].proxy, ch, false)
                        } else {
                            false
                        }
                    }
                    INP_PROV_LABELS => handle_text_char(&mut st.prov_labels_buf, ch, false),
                    INP_PORTABLE_JSON => handle_text_char(&mut st.portable_json_buf, ch, false),
                    _ => false,
                }
            });
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                let closed_popup = SETTINGS_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut()
                        && let Some(st) = g.as_mut()
                    {
                        if st.ui.open_dropdown.take().is_some() {
                            return true;
                        }
                        if st.ui.focused_input.take().is_some() {
                            return true;
                        }
                    }
                    false
                });
                if closed_popup {
                    invalidate(hwnd);
                } else {
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as i32;
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.dpi = dpi.max(96);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            SETTINGS_DCOMP.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            LAST_SETTINGS_DWM.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            push_ui_event(UiEvent::ClearAppearancePreview);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_config::ThemeMode;

    #[test]
    fn settings_all_four_tabs_render_cleanly_in_dark_and_light() {
        let dir = std::env::temp_dir().join("tm_fluent_settings_test");
        let _ = std::fs::create_dir_all(&dir);
        let mut cfg = AppConfig::default();
        cfg.panel.set_dock_enabled(true);
        cfg.panel.set_standalone_enabled(true);
        let look = LookConfig::default();
        let plugins = PluginManager::from_app_config(&dir, &cfg, None, None);

        let hwnd = open_or_focus_settings(&dir, &cfg, &look, &plugins, &[]);
        assert!(!hwnd.0.is_null());
        update_settings_sensor_metadata(
            &[
                "Average Temperature".into(),
                "Core Average".into(),
                "CPU Package".into(),
                "CPU Core #1".into(),
            ],
            &[
                "_Total".into(),
                "0 C: D:".into(),
                "NVMe Micron MTFDKCD512TFK".into(),
            ],
            "LibreHardwareMonitor 0.9.4 + Storage WMI",
        );

        for (dark, mat) in [
            (true, WindowMaterial::Acrylic),
            (false, WindowMaterial::Mica),
            (false, WindowMaterial::Plain),
        ] {
            for tab in 0..4 {
                SETTINGS_STATE.with(|c| {
                    let mut g = c.borrow_mut();
                    let st = g.as_mut().unwrap();
                    st.active_tab = tab;
                    st.draft.appearance.theme = if dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    };
                    st.draft.appearance.material = mat;
                    let mut surf = LayeredSurface::new(764, 660).unwrap();
                    let _ = render_settings_frame(st, &mut surf, FrameInput::default());
                    let filled = surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count();
                    assert!(
                        filled > 40_000,
                        "tab={tab} dark={dark} mat={mat:?} pixels={filled}"
                    );
                });
            }
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cpu_and_disk_dropdown_builders_preserve_saved_preferences() {
        let mut cfg = AppConfig::default();
        cfg.general.cpu_core_name = "CPU Core #3".into();
        cfg.general.hard_disk_name = "NVMe Micron MTFDKCD512TFK".into();

        let cpus = build_cpu_sensor_dropdown_items(
            &cfg,
            &[
                "Average Temperature".into(),
                "Core Average".into(),
                "CPU Package".into(),
            ],
        );
        assert_eq!(cpus[0], "Average Temperature");
        assert!(cpus.iter().any(|s| s == "CPU Core #3"));

        let disks = build_disk_dropdown_items(&cfg, &["_Total".into(), "0 C: D:".into()]);
        assert_eq!(disks[0], "_Total");
        assert!(disks.iter().any(|d| d == "NVMe Micron MTFDKCD512TFK"));
    }
}

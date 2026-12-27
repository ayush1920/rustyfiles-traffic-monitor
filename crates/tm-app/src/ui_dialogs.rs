use crate::events::{UiEvent, push_ui_event};
use crate::floating_wnd::list_available_skins;
use crate::ipc::to_wide_null;
use crate::ui_theme::{
    ThemeGdiResources, apply_dialog_dwm_theme, get_window_text_str, set_control_font,
    set_window_text_str,
};
use chrono::Datelike;
use std::cell::RefCell;
use std::path::Path;
use tm_config::{AppConfig, DockAnchor, LookConfig};
use tm_core::{
    CpuMethod, DisplayItem, DoubleClickAction, HardwareItems, HistoryTrafficFile,
    HistoryTrafficViewType, SpeedUnit, TrafficTipUnit, format_speed, kbytes_to_string,
};
use tm_metrics::AdapterConnectionDetail;
use tm_plugin_host::{PluginManager, PluginState};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{FillRect, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL,
    CB_RESETCONTENT, CB_SETCURSEL, CBN_SELCHANGE, CreateWindowExW, DefWindowProcW, DestroyWindow,
    ES_AUTOHSCROLL, ES_MULTILINE, ES_NUMBER, ES_READONLY, GetClientRect, HWND_TOP, IsWindow,
    LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, LBN_SELCHANGE, PostMessageW,
    RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOMOVE, SetForegroundWindow, SetWindowPos, ShowWindow,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_EX_CONTROLPARENT, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

const SETTINGS_CLASS: &str = "TrafficMonitorSettingsWnd";
const CONN_CLASS: &str = "TrafficMonitorConnDetailsWnd";
const HISTORY_CLASS: &str = "TrafficMonitorHistoryWnd";
const PLUGIN_DETAILS_CLASS: &str = "TrafficMonitorPluginDetailsWnd";

const BST_CHECKED: usize = 1;
const BST_UNCHECKED: usize = 0;

// Settings control IDs
const IDC_TAB_GENERAL: u16 = 101;
const IDC_TAB_PANEL: u16 = 102;
const IDC_TAB_FLOATING: u16 = 103;
const IDC_TAB_PLUGINS: u16 = 104;
const IDC_BTN_APPLY: u16 = 110;
const IDC_BTN_CLOSE: u16 = 111;

// General tab
const IDC_GEN_INTERVAL: u16 = 201;
const IDC_GEN_CPU_METHOD: u16 = 202;
const IDC_GEN_HW_CPU: u16 = 203;
const IDC_GEN_HW_GPU: u16 = 204;
const IDC_GEN_HW_HDD: u16 = 205;
const IDC_GEN_HW_MBD: u16 = 206;
const IDC_GEN_TRAY: u16 = 207;
const IDC_GEN_AUTORUN: u16 = 208;
const IDC_GEN_TASK_SCHED: u16 = 209;
const IDC_GEN_ALERT_TRAFFIC_EN: u16 = 210;
const IDC_GEN_ALERT_TRAFFIC_VAL: u16 = 211;
const IDC_GEN_ALERT_TRAFFIC_UNIT: u16 = 212;
const IDC_GEN_ALERT_MEM_EN: u16 = 213;
const IDC_GEN_ALERT_MEM_VAL: u16 = 214;
const IDC_GEN_ALERT_CPU_EN: u16 = 215;
const IDC_GEN_ALERT_CPU_VAL: u16 = 216;
const IDC_GEN_ALERT_GPU_EN: u16 = 217;
const IDC_GEN_ALERT_GPU_VAL: u16 = 218;
const IDC_GEN_ALERT_COOLDOWN: u16 = 219;
const IDC_GEN_IMPORT_INI: u16 = 220;

// Panel tab
const IDC_PAN_SHOW: u16 = 301;
const IDC_PAN_ANCHOR: u16 = 302;
const IDC_PAN_LEFT_GAP: u16 = 303;
const IDC_PAN_ISLAND_GAP: u16 = 304;
const IDC_PAN_RADIUS: u16 = 305;
const IDC_PAN_OPACITY: u16 = 306;
const IDC_PAN_HORIZ: u16 = 307;
const IDC_PAN_RIGHT_ALIGN: u16 = 308;
const IDC_PAN_SHORT_MODE: u16 = 309;
const IDC_PAN_SPEED_UNIT: u16 = 310;
const IDC_PAN_HIDE_UNIT: u16 = 311;
const IDC_PAN_HIDE_PCT: u16 = 312;
const IDC_PAN_STATUS_BAR: u16 = 313;
const IDC_PAN_NET_GRAPH: u16 = 314;
const IDC_PAN_DBL_ACTION: u16 = 315;
const IDC_PAN_ITEMS_LIST: u16 = 316;
const IDC_PAN_ITEM_TOGGLE: u16 = 317;
const IDC_PAN_ITEM_UP: u16 = 318;
const IDC_PAN_ITEM_DOWN: u16 = 319;
const IDC_PAN_ITEM_LABEL: u16 = 320;
const IDC_PAN_ITEM_LABEL_SET: u16 = 321;

// Floating tab
const IDC_FLT_SHOW: u16 = 401;
const IDC_FLT_MORE_INFO: u16 = 402;
const IDC_FLT_TRANSPARENCY: u16 = 403;
const IDC_FLT_TOP: u16 = 404;
const IDC_FLT_LOCK: u16 = 405;
const IDC_FLT_PENETRATE: u16 = 406;
const IDC_FLT_HIDE_FS: u16 = 407;
const IDC_FLT_SKIN_COMBO: u16 = 408;
const IDC_FLT_SKIN_ADAPT: u16 = 409;

// Plugins tab
const IDC_PLG_LIST: u16 = 501;
const IDC_PLG_TOGGLE: u16 = 502;
const IDC_PLG_OPTIONS: u16 = 503;
const IDC_PLG_DETAILS: u16 = 504;

// Connection Details controls
const IDC_CONN_COMBO: u16 = 601;
const IDC_CONN_TEXT: u16 = 602;
const IDC_CONN_CLOSE: u16 = 603;

// History controls
const IDC_HIST_VIEW: u16 = 701;
const IDC_HIST_CALENDAR: u16 = 702;
const IDC_HIST_SUNDAY: u16 = 703;
const IDC_HIST_PREV: u16 = 704;
const IDC_HIST_NEXT: u16 = 705;
const IDC_HIST_LIST: u16 = 706;
const IDC_HIST_CLOSE: u16 = 707;

// Plugin details controls
const IDC_PDET_TEXT: u16 = 801;
const IDC_PDET_CLOSE: u16 = 802;

#[derive(Clone)]
struct SettingsItemEntry {
    order_idx: usize,
    builtin: Option<DisplayItem>,
    plugin_id: Option<String>,
    title: String,
    enabled: bool,
    label: String,
}

struct SettingsState {
    hwnd: HWND,
    theme: ThemeGdiResources,
    active_tab: usize,
    draft: AppConfig,
    tab_controls: [Vec<HWND>; 4],
    item_entries: Vec<SettingsItemEntry>,
    skins: Vec<String>,
    plugin_names: Vec<String>,
    status_label: HWND,
    // Control handles
    c_interval: HWND,
    c_cpu_method: HWND,
    c_hw_cpu: HWND,
    c_hw_gpu: HWND,
    c_hw_hdd: HWND,
    c_hw_mbd: HWND,
    c_tray: HWND,
    c_autorun: HWND,
    c_task_sched: HWND,
    c_alert_tr_en: HWND,
    c_alert_tr_val: HWND,
    c_alert_tr_unit: HWND,
    c_alert_mem_en: HWND,
    c_alert_mem_val: HWND,
    c_alert_cpu_en: HWND,
    c_alert_cpu_val: HWND,
    c_alert_gpu_en: HWND,
    c_alert_gpu_val: HWND,
    c_alert_cooldown: HWND,

    c_pan_show: HWND,
    c_pan_anchor: HWND,
    c_pan_left_gap: HWND,
    c_pan_island_gap: HWND,
    c_pan_radius: HWND,
    c_pan_opacity: HWND,
    c_pan_horiz: HWND,
    c_pan_right_align: HWND,
    c_pan_short_mode: HWND,
    c_pan_speed_unit: HWND,
    c_pan_hide_unit: HWND,
    c_pan_hide_pct: HWND,
    c_pan_status_bar: HWND,
    c_pan_net_graph: HWND,
    c_pan_dbl_action: HWND,
    c_pan_items: HWND,
    c_pan_item_label: HWND,

    c_flt_show: HWND,
    c_flt_more: HWND,
    c_flt_trans: HWND,
    c_flt_top: HWND,
    c_flt_lock: HWND,
    c_flt_pen: HWND,
    c_flt_hide_fs: HWND,
    c_flt_skin: HWND,
    c_flt_adapt: HWND,

    c_plg_list: HWND,
}

struct ConnDetailsState {
    hwnd: HWND,
    theme: ThemeGdiResources,
    combo: HWND,
    text: HWND,
    details: Vec<AdapterConnectionDetail>,
    selected_idx: usize,
}

struct HistoryState {
    hwnd: HWND,
    theme: ThemeGdiResources,
    view_combo: HWND,
    chk_calendar: HWND,
    chk_sunday: HWND,
    btn_prev: HWND,
    btn_next: HWND,
    list: HWND,
    calendar_mode: bool,
    sunday_first: bool,
    view_type: HistoryTrafficViewType,
    cal_year: i32,
    cal_month: u32,
    history_cache: HistoryTrafficFile,
}

struct PluginDetailsState {
    hwnd: HWND,
    theme: ThemeGdiResources,
}

thread_local! {
    static SETTINGS_STATE: RefCell<Option<SettingsState>> = const { RefCell::new(None) };
    static CONN_STATE: RefCell<Option<ConnDetailsState>> = const { RefCell::new(None) };
    static HISTORY_STATE: RefCell<Option<HistoryState>> = const { RefCell::new(None) };
    static PLUGIN_DETAILS_STATE: RefCell<Option<PluginDetailsState>> = const { RefCell::new(None) };
}

fn create_ctrl(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: u16,
    font: windows::Win32::Graphics::Gdi::HFONT,
) -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls_w = to_wide_null(class);
        let txt_w = to_wide_null(text);
        let hw = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(ex_style),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(txt_w.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style | WS_CHILD.0 | WS_VISIBLE.0),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as usize as *mut _)),
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        set_control_font(hw, font);
        hw
    }
}

fn combo_add(combo: HWND, text: &str) {
    let w = to_wide_null(text);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            combo,
            CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(w.as_ptr() as isize)),
        );
    }
}

fn combo_set_sel(combo: HWND, idx: usize) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            combo,
            CB_SETCURSEL,
            Some(WPARAM(idx)),
            Some(LPARAM(0)),
        );
    }
}

fn combo_get_sel(combo: HWND) -> usize {
    let res = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(combo, CB_GETCURSEL, None, None)
    };
    res.0.max(0) as usize
}

fn list_add(lb: HWND, text: &str) {
    let w = to_wide_null(text);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            lb,
            LB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(w.as_ptr() as isize)),
        );
    }
}

fn list_reset(lb: HWND) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(lb, LB_RESETCONTENT, None, None);
    }
}

fn list_get_sel(lb: HWND) -> Option<usize> {
    let res = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(lb, LB_GETCURSEL, None, None)
    };
    if res.0 < 0 { None } else { Some(res.0 as usize) }
}

fn list_set_sel(lb: HWND, idx: usize) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            lb,
            LB_SETCURSEL,
            Some(WPARAM(idx)),
            Some(LPARAM(0)),
        );
    }
}

fn set_check(chk: HWND, checked: bool) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            chk,
            BM_SETCHECK,
            Some(WPARAM(if checked { BST_CHECKED } else { BST_UNCHECKED })),
            Some(LPARAM(0)),
        );
    }
}

fn get_check(chk: HWND) -> bool {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(chk, BM_GETCHECK, None, None).0
            == BST_CHECKED as isize
    }
}

// ======================= SETTINGS WINDOW =======================

pub fn open_or_focus_settings(
    config_dir: &Path,
    cfg: &AppConfig,
    look: &LookConfig,
    plugins: &PluginManager,
) -> HWND {
    let existing = SETTINGS_STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|st| st.hwnd)
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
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
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("TrafficMonitor Settings");
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            140,
            100,
            660,
            560,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return HWND::default();
        }

        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            s(660),
            s(560),
            SWP_NOMOVE,
        );
        apply_dialog_dwm_theme(hwnd, look);

        let theme = ThemeGdiResources::new(look, dpi);
        let f = theme.font;
        let bf = theme.bold_font;

        // Top tab bar
        let _t0 = create_ctrl(hwnd, "BUTTON", "General", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(12), s(10), s(110), s(28), IDC_TAB_GENERAL, bf);
        let _t1 = create_ctrl(hwnd, "BUTTON", "Detached Panel", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(128), s(10), s(130), s(28), IDC_TAB_PANEL, bf);
        let _t2 = create_ctrl(hwnd, "BUTTON", "Floating && Skins", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(264), s(10), s(130), s(28), IDC_TAB_FLOATING, bf);
        let _t3 = create_ctrl(hwnd, "BUTTON", "Plugins", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(400), s(10), s(110), s(28), IDC_TAB_PLUGINS, bf);

        // Bottom buttons + status
        let status_label = create_ctrl(hwnd, "STATIC", "", 0, 0, s(14), s(486), s(420), s(22), 0, f);
        let _btn_apply = create_ctrl(hwnd, "BUTTON", "Apply && Save", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(446), s(482), s(100), s(28), IDC_BTN_APPLY, bf);
        let _btn_close = create_ctrl(hwnd, "BUTTON", "Close", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(554), s(482), s(84), s(28), IDC_BTN_CLOSE, f);

        // ---- Tab 0: General ----
        let mut t0_ctrls = Vec::new();
        t0_ctrls.push(create_ctrl(hwnd, "STATIC", "Polling interval (ms):", 0, 0, s(16), s(56), s(160), s(22), 0, f));
        let c_interval = create_ctrl(hwnd, "EDIT", &cfg.general.monitor_time_span_ms.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(184), s(54), s(90), s(24), IDC_GEN_INTERVAL, f);
        t0_ctrls.push(c_interval);

        t0_ctrls.push(create_ctrl(hwnd, "STATIC", "CPU calculation method:", 0, 0, s(16), s(88), s(160), s(22), 0, f));
        let c_cpu_method = create_ctrl(hwnd, "COMBOBOX", "", 0x0003 | WS_TABSTOP.0, 0, s(184), s(86), s(180), s(120), IDC_GEN_CPU_METHOD, f);
        combo_add(c_cpu_method, "GetSystemTimes (CPU Time)");
        combo_add(c_cpu_method, "PDH Performance Counter");
        combo_set_sel(c_cpu_method, cfg.general.cpu_method.as_i32() as usize);
        t0_ctrls.push(c_cpu_method);

        t0_ctrls.push(create_ctrl(hwnd, "STATIC", "Hardware temperature sensors:", 0, 0, s(16), s(124), s(220), s(20), 0, bf));
        let c_hw_cpu = create_ctrl(hwnd, "BUTTON", "CPU Temp", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(148), s(110), s(22), IDC_GEN_HW_CPU, f);
        let c_hw_gpu = create_ctrl(hwnd, "BUTTON", "GPU Temp", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(134), s(148), s(110), s(22), IDC_GEN_HW_GPU, f);
        let c_hw_hdd = create_ctrl(hwnd, "BUTTON", "HDD Temp", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(252), s(148), s(110), s(22), IDC_GEN_HW_HDD, f);
        let c_hw_mbd = create_ctrl(hwnd, "BUTTON", "Mainboard Temp", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(370), s(148), s(140), s(22), IDC_GEN_HW_MBD, f);
        let hw = cfg.hardware_items();
        set_check(c_hw_cpu, hw.is_enabled(HardwareItems::CPU));
        set_check(c_hw_gpu, hw.is_enabled(HardwareItems::GPU));
        set_check(c_hw_hdd, hw.is_enabled(HardwareItems::HDD));
        set_check(c_hw_mbd, hw.is_enabled(HardwareItems::MAINBOARD));
        t0_ctrls.extend([c_hw_cpu, c_hw_gpu, c_hw_hdd, c_hw_mbd]);

        let c_tray = create_ctrl(hwnd, "BUTTON", "Show System Tray Icon", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(184), s(190), s(22), IDC_GEN_TRAY, f);
        let c_autorun = create_ctrl(hwnd, "BUTTON", "Run at Windows startup (HKCU Run)", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(212), s(260), s(22), IDC_GEN_AUTORUN, f);
        let c_task_sched = create_ctrl(hwnd, "BUTTON", "Use Task Scheduler for startup", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(290), s(212), s(240), s(22), IDC_GEN_TASK_SCHED, f);
        set_check(c_tray, cfg.general.show_notify_icon);
        set_check(c_autorun, cfg.general.auto_run);
        set_check(c_task_sched, cfg.general.auto_run_by_task_scheduler);
        t0_ctrls.extend([c_tray, c_autorun, c_task_sched]);

        t0_ctrls.push(create_ctrl(hwnd, "STATIC", "Threshold Notifications:", 0, 0, s(16), s(250), s(220), s(20), 0, bf));
        let c_alert_tr_en = create_ctrl(hwnd, "BUTTON", "Today traffic exceeds:", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(276), s(170), s(22), IDC_GEN_ALERT_TRAFFIC_EN, f);
        let c_alert_tr_val = create_ctrl(hwnd, "EDIT", &cfg.alerts.traffic_tip_value.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(194), s(274), s(72), s(24), IDC_GEN_ALERT_TRAFFIC_VAL, f);
        let c_alert_tr_unit = create_ctrl(hwnd, "COMBOBOX", "", 0x0003 | WS_TABSTOP.0, 0, s(274), s(274), s(72), s(90), IDC_GEN_ALERT_TRAFFIC_UNIT, f);
        combo_add(c_alert_tr_unit, "MB");
        combo_add(c_alert_tr_unit, "GB");
        combo_set_sel(c_alert_tr_unit, cfg.alerts.traffic_tip_unit.as_i32() as usize);
        set_check(c_alert_tr_en, cfg.alerts.traffic_tip_enable);

        let c_alert_mem_en = create_ctrl(hwnd, "BUTTON", "Memory usage >= (%):", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(308), s(170), s(22), IDC_GEN_ALERT_MEM_EN, f);
        let c_alert_mem_val = create_ctrl(hwnd, "EDIT", &cfg.alerts.memory_usage_tip.tip_value.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(194), s(306), s(72), s(24), IDC_GEN_ALERT_MEM_VAL, f);
        set_check(c_alert_mem_en, cfg.alerts.memory_usage_tip.enable);

        let c_alert_cpu_en = create_ctrl(hwnd, "BUTTON", "CPU temp >= (°C):", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(340), s(170), s(22), IDC_GEN_ALERT_CPU_EN, f);
        let c_alert_cpu_val = create_ctrl(hwnd, "EDIT", &cfg.alerts.cpu_temp_tip.tip_value.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(194), s(338), s(72), s(24), IDC_GEN_ALERT_CPU_VAL, f);
        set_check(c_alert_cpu_en, cfg.alerts.cpu_temp_tip.enable);

        let c_alert_gpu_en = create_ctrl(hwnd, "BUTTON", "GPU temp >= (°C):", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(290), s(340), s(150), s(22), IDC_GEN_ALERT_GPU_EN, f);
        let c_alert_gpu_val = create_ctrl(hwnd, "EDIT", &cfg.alerts.gpu_temp_tip.tip_value.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(446), s(338), s(72), s(24), IDC_GEN_ALERT_GPU_VAL, f);
        set_check(c_alert_gpu_en, cfg.alerts.gpu_temp_tip.enable);

        t0_ctrls.push(create_ctrl(hwnd, "STATIC", "Notify cooldown (sec):", 0, 0, s(16), s(374), s(160), s(22), 0, f));
        let c_alert_cooldown = create_ctrl(hwnd, "EDIT", &cfg.alerts.notify_interval_secs.to_string(), ES_NUMBER as u32 | WS_BORDER.0 | WS_TABSTOP.0, 0, s(194), s(372), s(72), s(24), IDC_GEN_ALERT_COOLDOWN, f);

        let c_import_btn = create_ctrl(hwnd, "BUTTON", "Import TrafficMonitor config.ini && history_traffic.dat", BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, s(16), s(418), s(360), s(30), IDC_GEN_IMPORT_INI, bf);
        t0_ctrls.extend([
            c_alert_tr_en, c_alert_tr_val, c_alert_tr_unit, c_alert_mem_en, c_alert_mem_val,
            c_alert_cpu_en, c_alert_cpu_val, c_alert_gpu_en, c_alert_gpu_val, c_alert_cooldown,
            c_import_btn,
        ]);

        // ---- Tab 1: Detached Panel ----
        let mut t1_ctrls = Vec::new();
        let c_pan_show = create_ctrl(hwnd, "BUTTON", "Show Detached Taskbar / Dock Panel", BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 0, s(16), s(52), s(270), s(22), IDC_PAN_SHOW, f);
        set_check(c_pan_show, cfg.taskbar.show_taskbar_wnd);
        t1_ctrls.push(c_pan_show);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Dock Anchor:", 0, 0, s(16), s(84), s(100), s(22), 0, f));
        let c_pan_anchor = create_ctrl(hwnd, "COMBOBOX", "", 0x0003 | WS_TABSTOP.0, 0, s(120), s(82), s(170), s(120), IDC_PAN_ANCHOR, f);
        combo_add(c_pan_anchor, "Auto");
        combo_add(c_pan_anchor, "Left of Right Island");
        combo_add(c_pan_anchor, "Right of Left Island");
        combo_add(c_pan_anchor, "Screen Left Edge");
        combo_set_sel(
            c_pan_anchor,
            match cfg.panel.dock_anchor {
                DockAnchor::Auto => 0,
                DockAnchor::LeftOfRightIsland => 1,
                DockAnchor::RightOfLeftIsland => 2,
                DockAnchor::ScreenLeftEdge => 3,
            },
        );
        t1_ctrls.push(c_pan_anchor);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Left gap:", 0, 0, s(310), s(84), s(68), s(22), 0, f));
        let c_pan_left_gap = create_ctrl(hwnd, "EDIT", &cfg.panel.left_gap.to_string(), ES_NUMBER as u32 | WS_BORDER.0, 0, s(380), s(82), s(50), s(24), IDC_PAN_LEFT_GAP, f);
        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Island gap:", 0, 0, s(442), s(84), s(72), s(22), 0, f));
        let c_pan_island_gap = create_ctrl(hwnd, "EDIT", &cfg.panel.gap_from_island.to_string(), ES_NUMBER as u32 | WS_BORDER.0, 0, s(518), s(82), s(50), s(24), IDC_PAN_ISLAND_GAP, f);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Corner radius:", 0, 0, s(16), s(116), s(96), s(22), 0, f));
        let c_pan_radius = create_ctrl(hwnd, "EDIT", &cfg.panel.corner_radius.to_string(), ES_NUMBER as u32 | WS_BORDER.0, 0, s(120), s(114), s(60), s(24), IDC_PAN_RADIUS, f);
        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Opacity (32..240):", 0, 0, s(194), s(116), s(116), s(22), 0, f));
        let c_pan_opacity = create_ctrl(hwnd, "EDIT", &cfg.panel.opacity.to_string(), ES_NUMBER as u32 | WS_BORDER.0, 0, s(314), s(114), s(60), s(24), IDC_PAN_OPACITY, f);

        let c_pan_horiz = create_ctrl(hwnd, "BUTTON", "Horizontal row", BS_AUTOCHECKBOX as u32, 0, s(16), s(148), s(130), s(22), IDC_PAN_HORIZ, f);
        let c_pan_right_align = create_ctrl(hwnd, "BUTTON", "Right-align values", BS_AUTOCHECKBOX as u32, 0, s(154), s(148), s(140), s(22), IDC_PAN_RIGHT_ALIGN, f);
        let c_pan_short_mode = create_ctrl(hwnd, "BUTTON", "Short speed mode", BS_AUTOCHECKBOX as u32, 0, s(304), s(148), s(140), s(22), IDC_PAN_SHORT_MODE, f);
        set_check(c_pan_horiz, cfg.taskbar.horizontal_arrange);
        set_check(c_pan_right_align, cfg.taskbar.value_right_align);
        set_check(c_pan_short_mode, cfg.taskbar.format.speed_short_mode);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Unit:", 0, 0, s(454), s(148), s(38), s(22), 0, f));
        let c_pan_speed_unit = create_ctrl(hwnd, "COMBOBOX", "", 0x0003, 0, s(494), s(146), s(90), s(100), IDC_PAN_SPEED_UNIT, f);
        combo_add(c_pan_speed_unit, "Auto");
        combo_add(c_pan_speed_unit, "KB/s");
        combo_add(c_pan_speed_unit, "MB/s");
        combo_set_sel(c_pan_speed_unit, cfg.taskbar.format.speed_unit.as_i32() as usize);

        let c_pan_hide_unit = create_ctrl(hwnd, "BUTTON", "Hide unit", BS_AUTOCHECKBOX as u32, 0, s(16), s(178), s(100), s(22), IDC_PAN_HIDE_UNIT, f);
        let c_pan_hide_pct = create_ctrl(hwnd, "BUTTON", "Hide %", BS_AUTOCHECKBOX as u32, 0, s(124), s(178), s(90), s(22), IDC_PAN_HIDE_PCT, f);
        let c_pan_status_bar = create_ctrl(hwnd, "BUTTON", "Status bars", BS_AUTOCHECKBOX as u32, 0, s(222), s(178), s(110), s(22), IDC_PAN_STATUS_BAR, f);
        let c_pan_net_graph = create_ctrl(hwnd, "BUTTON", "Speed graph", BS_AUTOCHECKBOX as u32, 0, s(340), s(178), s(115), s(22), IDC_PAN_NET_GRAPH, f);
        set_check(c_pan_hide_unit, cfg.taskbar.format.hide_unit);
        set_check(c_pan_hide_pct, cfg.taskbar.format.hide_percent);
        set_check(c_pan_status_bar, cfg.taskbar.show_status_bar);
        set_check(c_pan_net_graph, cfg.taskbar.show_netspeed_figure);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Double-click:", 0, 0, s(16), s(210), s(96), s(22), 0, f));
        let c_pan_dbl_action = create_ctrl(hwnd, "COMBOBOX", "", 0x0003, 0, s(118), s(208), s(180), s(140), IDC_PAN_DBL_ACTION, f);
        for lbl in [
            "Connection Info",
            "History Traffic",
            "Show More Info",
            "Options",
            "Task Manager",
            "Specific App",
            "Change Skin",
            "None",
        ] {
            combo_add(c_pan_dbl_action, lbl);
        }
        combo_set_sel(c_pan_dbl_action, cfg.taskbar.double_click_action.as_i32() as usize);

        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Display Items & Order:", 0, 0, s(16), s(242), s(200), s(20), 0, bf));
        let c_pan_items = create_ctrl(hwnd, "LISTBOX", "", 0x0001 | WS_BORDER.0 | WS_VSCROLL.0 | WS_TABSTOP.0, 0, s(16), s(264), s(350), s(195), IDC_PAN_ITEMS_LIST, f);
        let btn_it_toggle = create_ctrl(hwnd, "BUTTON", "Enable / Disable", BS_PUSHBUTTON as u32, 0, s(380), s(264), s(130), s(28), IDC_PAN_ITEM_TOGGLE, f);
        let btn_it_up = create_ctrl(hwnd, "BUTTON", "Move Up", BS_PUSHBUTTON as u32, 0, s(380), s(298), s(130), s(28), IDC_PAN_ITEM_UP, f);
        let btn_it_down = create_ctrl(hwnd, "BUTTON", "Move Down", BS_PUSHBUTTON as u32, 0, s(380), s(332), s(130), s(28), IDC_PAN_ITEM_DOWN, f);
        t1_ctrls.push(create_ctrl(hwnd, "STATIC", "Custom label:", 0, 0, s(380), s(372), s(120), s(20), 0, f));
        let c_pan_item_label = create_ctrl(hwnd, "EDIT", "", ES_AUTOHSCROLL as u32 | WS_BORDER.0, 0, s(380), s(394), s(160), s(24), IDC_PAN_ITEM_LABEL, f);
        let btn_it_lbl = create_ctrl(hwnd, "BUTTON", "Set Label", BS_PUSHBUTTON as u32, 0, s(546), s(394), s(84), s(24), IDC_PAN_ITEM_LABEL_SET, f);

        t1_ctrls.extend([
            c_pan_left_gap, c_pan_island_gap, c_pan_radius, c_pan_opacity, c_pan_horiz,
            c_pan_right_align, c_pan_short_mode, c_pan_speed_unit, c_pan_hide_unit, c_pan_hide_pct,
            c_pan_status_bar, c_pan_net_graph, c_pan_dbl_action, c_pan_items, btn_it_toggle,
            btn_it_up, btn_it_down, c_pan_item_label, btn_it_lbl,
        ]);

        // ---- Tab 2: Floating & Skins ----
        let mut t2_ctrls = Vec::new();
        let c_flt_show = create_ctrl(hwnd, "BUTTON", "Show Floating Window", BS_AUTOCHECKBOX as u32, 0, s(16), s(56), s(210), s(22), IDC_FLT_SHOW, f);
        let c_flt_more = create_ctrl(hwnd, "BUTTON", "Show More Info (Expanded layout)", BS_AUTOCHECKBOX as u32, 0, s(16), s(86), s(260), s(22), IDC_FLT_MORE_INFO, f);
        set_check(c_flt_show, !cfg.main_wnd.hide_main_window);
        set_check(c_flt_more, cfg.main_wnd.show_more_info);

        t2_ctrls.push(create_ctrl(hwnd, "STATIC", "Transparency (10..100%):", 0, 0, s(16), s(120), s(165), s(22), 0, f));
        let c_flt_trans = create_ctrl(hwnd, "EDIT", &cfg.main_wnd.transparency.to_string(), ES_NUMBER as u32 | WS_BORDER.0, 0, s(188), s(118), s(64), s(24), IDC_FLT_TRANSPARENCY, f);

        let c_flt_top = create_ctrl(hwnd, "BUTTON", "Always on Top", BS_AUTOCHECKBOX as u32, 0, s(16), s(154), s(160), s(22), IDC_FLT_TOP, f);
        let c_flt_lock = create_ctrl(hwnd, "BUTTON", "Lock Window Position", BS_AUTOCHECKBOX as u32, 0, s(16), s(184), s(180), s(22), IDC_FLT_LOCK, f);
        let c_flt_pen = create_ctrl(hwnd, "BUTTON", "Mouse Penetrate (Click-through)", BS_AUTOCHECKBOX as u32, 0, s(16), s(214), s(240), s(22), IDC_FLT_PENETRATE, f);
        let c_flt_hide_fs = create_ctrl(hwnd, "BUTTON", "Hide when Fullscreen", BS_AUTOCHECKBOX as u32, 0, s(16), s(244), s(200), s(22), IDC_FLT_HIDE_FS, f);
        set_check(c_flt_top, cfg.main_wnd.always_on_top);
        set_check(c_flt_lock, cfg.main_wnd.lock_window_pos);
        set_check(c_flt_pen, cfg.main_wnd.mouse_penetrate);
        set_check(c_flt_hide_fs, cfg.main_wnd.hide_main_wnd_when_fullscreen);

        let skins = list_available_skins(config_dir);
        t2_ctrls.push(create_ctrl(hwnd, "STATIC", "Skin:", 0, 0, s(16), s(282), s(60), s(22), 0, f));
        let c_flt_skin = create_ctrl(hwnd, "COMBOBOX", "", 0x0003, 0, s(82), s(280), s(260), s(150), IDC_FLT_SKIN_COMBO, f);
        combo_add(c_flt_skin, "(Built-in Card)");
        let mut selected_skin_idx = 0usize;
        for (i, sk) in skins.iter().enumerate() {
            combo_add(c_flt_skin, sk);
            if sk == &cfg.main_wnd.skin_selected {
                selected_skin_idx = i + 1;
            }
        }
        combo_set_sel(c_flt_skin, selected_skin_idx);

        let c_flt_adapt = create_ctrl(hwnd, "BUTTON", "Auto-adapt skin to dark/light mode", BS_AUTOCHECKBOX as u32, 0, s(16), s(316), s(280), s(22), IDC_FLT_SKIN_ADAPT, f);
        set_check(c_flt_adapt, cfg.main_wnd.skin_auto_adapt);

        t2_ctrls.extend([
            c_flt_show, c_flt_more, c_flt_trans, c_flt_top, c_flt_lock, c_flt_pen, c_flt_hide_fs,
            c_flt_skin, c_flt_adapt,
        ]);

        // ---- Tab 3: Plugins ----
        let mut t3_ctrls = Vec::new();
        t3_ctrls.push(create_ctrl(
            hwnd,
            "STATIC",
            &format!("Plugins directory: {}", plugins.plugins_dir().display()),
            0,
            0,
            s(16),
            s(54),
            s(610),
            s(20),
            0,
            f,
        ));
        let c_plg_list = create_ctrl(hwnd, "LISTBOX", "", 0x0001 | WS_BORDER.0 | WS_VSCROLL.0 | WS_TABSTOP.0, 0, s(16), s(82), s(460), s(340), IDC_PLG_LIST, f);
        let btn_plg_toggle = create_ctrl(hwnd, "BUTTON", "Enable / Disable", BS_PUSHBUTTON as u32, 0, s(490), s(82), s(140), s(30), IDC_PLG_TOGGLE, f);
        let btn_plg_opt = create_ctrl(hwnd, "BUTTON", "Options...", BS_PUSHBUTTON as u32, 0, s(490), s(120), s(140), s(30), IDC_PLG_OPTIONS, bf);
        let btn_plg_det = create_ctrl(hwnd, "BUTTON", "Details...", BS_PUSHBUTTON as u32, 0, s(490), s(158), s(140), s(30), IDC_PLG_DETAILS, f);
        t3_ctrls.extend([c_plg_list, btn_plg_toggle, btn_plg_opt, btn_plg_det]);

        let mut plugin_names = Vec::new();
        for p in plugins.plugins() {
            plugin_names.push(p.file_name.clone());
            let state_tag = match &p.state {
                PluginState::Loaded => "Loaded".to_string(),
                PluginState::Disabled => "Disabled".to_string(),
                PluginState::UnsupportedArchitecture(msg) => format!("Unsupported ({msg})"),
                PluginState::VersionNotSupported(v) => format!("Unsupported API v{v}"),
                PluginState::ModuleLoadFailed(e) | PluginState::FunctionGetFailed(e) => {
                    format!("Failed ({e})")
                }
            };
            let title = if p.metadata.name.is_empty() {
                &p.file_name
            } else {
                &p.metadata.name
            };
            list_add(
                c_plg_list,
                &format!("{title}  [v{}]  —  {state_tag}", p.metadata.version),
            );
        }
        if !plugin_names.is_empty() {
            list_set_sel(c_plg_list, 0);
        }

        let item_entries = build_settings_item_entries(cfg, plugins);
        refresh_items_listbox(c_pan_items, &item_entries);
        if let Some(first) = item_entries.first() {
            set_window_text_str(c_pan_item_label, &first.label);
        }

        let mut state = SettingsState {
            hwnd,
            theme,
            active_tab: 0,
            draft: cfg.clone(),
            tab_controls: [t0_ctrls, t1_ctrls, t2_ctrls, t3_ctrls],
            item_entries,
            skins,
            plugin_names,
            status_label,
            c_interval,
            c_cpu_method,
            c_hw_cpu,
            c_hw_gpu,
            c_hw_hdd,
            c_hw_mbd,
            c_tray,
            c_autorun,
            c_task_sched,
            c_alert_tr_en,
            c_alert_tr_val,
            c_alert_tr_unit,
            c_alert_mem_en,
            c_alert_mem_val,
            c_alert_cpu_en,
            c_alert_cpu_val,
            c_alert_gpu_en,
            c_alert_gpu_val,
            c_alert_cooldown,
            c_pan_show,
            c_pan_anchor,
            c_pan_left_gap,
            c_pan_island_gap,
            c_pan_radius,
            c_pan_opacity,
            c_pan_horiz,
            c_pan_right_align,
            c_pan_short_mode,
            c_pan_speed_unit,
            c_pan_hide_unit,
            c_pan_hide_pct,
            c_pan_status_bar,
            c_pan_net_graph,
            c_pan_dbl_action,
            c_pan_items,
            c_pan_item_label,
            c_flt_show,
            c_flt_more,
            c_flt_trans,
            c_flt_top,
            c_flt_lock,
            c_flt_pen,
            c_flt_hide_fs,
            c_flt_skin,
            c_flt_adapt,
            c_plg_list,
        };
        switch_settings_tab(&mut state, 0);

        SETTINGS_STATE.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });
        let _ = SetForegroundWindow(hwnd);
        hwnd
    }
}

fn build_settings_item_entries(cfg: &AppConfig, plugins: &PluginManager) -> Vec<SettingsItemEntry> {
    let plugin_items = plugins.all_items();
    let plugin_ids: Vec<String> = plugin_items
        .iter()
        .map(|(_, _, it)| it.id().to_string())
        .collect();
    let order = cfg.taskbar_item_order(&plugin_ids);
    let enabled_builtins = cfg.display_item_set();

    let mut entries = Vec::new();
    for idx in order.order {
        if let Some(bi) = DisplayItem::from_index(idx) {
            entries.push(SettingsItemEntry {
                order_idx: idx,
                builtin: Some(bi),
                plugin_id: None,
                title: bi.display_name().to_string(),
                enabled: enabled_builtins.contains(bi),
                label: cfg.taskbar_label(bi),
            });
        } else if let Some(pid) = plugin_ids.get(idx - DisplayItem::COUNT) {
            let name = plugin_items
                .get(idx - DisplayItem::COUNT)
                .map(|(_, _, it)| it.name().to_string())
                .unwrap_or_else(|| pid.clone());
            let enabled = cfg.taskbar.plugin_display_items.iter().any(|x| x == pid);
            let label = cfg
                .taskbar
                .plugin_display_strings
                .get(pid)
                .cloned()
                .unwrap_or_else(|| {
                    plugin_items
                        .get(idx - DisplayItem::COUNT)
                        .map(|(_, _, it)| it.label_text())
                        .unwrap_or_default()
                });
            entries.push(SettingsItemEntry {
                order_idx: idx,
                builtin: None,
                plugin_id: Some(pid.clone()),
                title: format!("[Plugin] {name}"),
                enabled,
                label,
            });
        }
    }
    entries
}

fn refresh_items_listbox(lb: HWND, entries: &[SettingsItemEntry]) {
    let prev = list_get_sel(lb);
    list_reset(lb);
    for e in entries {
        let mark = if e.enabled { "[x]" } else { "[ ]" };
        list_add(lb, &format!("{mark}  {}   (\"{}\")", e.title, e.label));
    }
    if let Some(idx) = prev
        && idx < entries.len()
    {
        list_set_sel(lb, idx);
    } else if !entries.is_empty() {
        list_set_sel(lb, 0);
    }
}

fn switch_settings_tab(st: &mut SettingsState, tab: usize) {
    st.active_tab = tab;
    for (idx, ctrls) in st.tab_controls.iter().enumerate() {
        let cmd = if idx == tab { SW_SHOW } else { SW_HIDE };
        for &hw in ctrls {
            unsafe {
                let _ = ShowWindow(hw, cmd);
            }
        }
    }
}

fn read_settings_into_draft(st: &mut SettingsState) {
    let parse_i32 = |hw: HWND, def: i32| -> i32 {
        get_window_text_str(hw).trim().parse::<i32>().unwrap_or(def)
    };
    let parse_u32 = |hw: HWND, def: u32| -> u32 {
        get_window_text_str(hw).trim().parse::<u32>().unwrap_or(def)
    };

    st.draft.general.monitor_time_span_ms = parse_u32(st.c_interval, 1000).clamp(200, 30_000);
    st.draft.general.cpu_method = CpuMethod::from_i32(combo_get_sel(st.c_cpu_method) as i32);
    let mut hw = HardwareItems(0);
    hw.set_enabled(HardwareItems::CPU, get_check(st.c_hw_cpu));
    hw.set_enabled(HardwareItems::GPU, get_check(st.c_hw_gpu));
    hw.set_enabled(HardwareItems::HDD, get_check(st.c_hw_hdd));
    hw.set_enabled(HardwareItems::MAINBOARD, get_check(st.c_hw_mbd));
    st.draft.general.hardware_monitor_item = hw.0;
    st.draft.general.show_notify_icon = get_check(st.c_tray);
    st.draft.general.auto_run = get_check(st.c_autorun);
    st.draft.general.auto_run_by_task_scheduler = get_check(st.c_task_sched);

    st.draft.alerts.traffic_tip_enable = get_check(st.c_alert_tr_en);
    st.draft.alerts.traffic_tip_value = parse_i32(st.c_alert_tr_val, 200).max(1);
    st.draft.alerts.traffic_tip_unit =
        TrafficTipUnit::from_i32(combo_get_sel(st.c_alert_tr_unit) as i32);
    st.draft.alerts.memory_usage_tip.enable = get_check(st.c_alert_mem_en);
    st.draft.alerts.memory_usage_tip.tip_value = parse_i32(st.c_alert_mem_val, 80).clamp(1, 100);
    st.draft.alerts.cpu_temp_tip.enable = get_check(st.c_alert_cpu_en);
    st.draft.alerts.cpu_temp_tip.tip_value = parse_i32(st.c_alert_cpu_val, 80).clamp(20, 120);
    st.draft.alerts.gpu_temp_tip.enable = get_check(st.c_alert_gpu_en);
    st.draft.alerts.gpu_temp_tip.tip_value = parse_i32(st.c_alert_gpu_val, 80).clamp(20, 120);
    st.draft.alerts.notify_interval_secs = parse_u32(st.c_alert_cooldown, 60).max(1) as u64;

    st.draft.taskbar.show_taskbar_wnd = get_check(st.c_pan_show);
    st.draft.panel.dock_anchor = match combo_get_sel(st.c_pan_anchor) {
        1 => DockAnchor::LeftOfRightIsland,
        2 => DockAnchor::RightOfLeftIsland,
        3 => DockAnchor::ScreenLeftEdge,
        _ => DockAnchor::Auto,
    };
    st.draft.panel.left_gap = parse_i32(st.c_pan_left_gap, 12);
    st.draft.panel.gap_from_island = parse_i32(st.c_pan_island_gap, 8);
    st.draft.panel.corner_radius = parse_i32(st.c_pan_radius, 12);
    st.draft.panel.opacity = parse_i32(st.c_pan_opacity, 0xD0).clamp(32, 240) as u8;
    st.draft.taskbar.horizontal_arrange = get_check(st.c_pan_horiz);
    st.draft.taskbar.value_right_align = get_check(st.c_pan_right_align);
    st.draft.taskbar.format.speed_short_mode = get_check(st.c_pan_short_mode);
    st.draft.taskbar.format.speed_unit =
        SpeedUnit::from_i32(combo_get_sel(st.c_pan_speed_unit) as i32);
    st.draft.taskbar.format.hide_unit = get_check(st.c_pan_hide_unit);
    st.draft.taskbar.format.hide_percent = get_check(st.c_pan_hide_pct);
    st.draft.taskbar.show_status_bar = get_check(st.c_pan_status_bar);
    st.draft.taskbar.show_netspeed_figure = get_check(st.c_pan_net_graph);
    st.draft.taskbar.double_click_action =
        DoubleClickAction::from_i32(combo_get_sel(st.c_pan_dbl_action) as i32);

    // Sync item_order, display_item_mask, plugin_display_items, labels
    let mut new_order = Vec::with_capacity(st.item_entries.len());
    let mut new_mask = 0u32;
    let mut new_plugin_items = Vec::new();
    for entry in &st.item_entries {
        new_order.push(entry.order_idx);
        if let Some(bi) = entry.builtin {
            if entry.enabled {
                new_mask |= bi.bit();
            }
            st.draft
                .taskbar
                .display_strings
                .insert(bi.ini_key_name().to_string(), entry.label.clone());
        } else if let Some(ref pid) = entry.plugin_id {
            if entry.enabled {
                new_plugin_items.push(pid.clone());
            }
            st.draft
                .taskbar
                .plugin_display_strings
                .insert(pid.clone(), entry.label.clone());
        }
    }
    st.draft.taskbar.item_order = new_order;
    st.draft.taskbar.display_item_mask = new_mask;
    st.draft.taskbar.plugin_display_items = new_plugin_items;

    // Floating
    st.draft.main_wnd.hide_main_window = !get_check(st.c_flt_show);
    st.draft.main_wnd.show_more_info = get_check(st.c_flt_more);
    st.draft.main_wnd.transparency = parse_i32(st.c_flt_trans, 80).clamp(10, 100) as u8;
    st.draft.main_wnd.always_on_top = get_check(st.c_flt_top);
    st.draft.main_wnd.lock_window_pos = get_check(st.c_flt_lock);
    st.draft.main_wnd.mouse_penetrate = get_check(st.c_flt_pen);
    st.draft.main_wnd.hide_main_wnd_when_fullscreen = get_check(st.c_flt_hide_fs);
    let skin_idx = combo_get_sel(st.c_flt_skin);
    st.draft.main_wnd.skin_selected = if skin_idx == 0 {
        String::new()
    } else {
        st.skins.get(skin_idx - 1).cloned().unwrap_or_default()
    };
    st.draft.main_wnd.skin_auto_adapt = get_check(st.c_flt_adapt);
    st.draft.normalize();
}

pub fn take_settings_draft() -> Option<AppConfig> {
    SETTINGS_STATE.with(|cell| {
        cell.borrow_mut().as_mut().map(|st| {
            read_settings_into_draft(st);
            st.draft.clone()
        })
    })
}

pub fn set_settings_status(msg: &str) {
    SETTINGS_STATE.with(|cell| {
        if let Some(ref st) = *cell.borrow() {
            set_window_text_str(st.status_label, msg);
        }
    });
}

pub fn refresh_settings_from_config(cfg: &AppConfig, plugins: &PluginManager) {
    SETTINGS_STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return;
        };
        st.draft = cfg.clone();
        set_window_text_str(st.c_interval, &cfg.general.monitor_time_span_ms.to_string());
        set_check(st.c_pan_show, cfg.taskbar.show_taskbar_wnd);
        set_window_text_str(st.c_pan_opacity, &cfg.panel.opacity.to_string());
        set_check(st.c_flt_show, !cfg.main_wnd.hide_main_window);
        set_check(st.c_flt_more, cfg.main_wnd.show_more_info);
        st.item_entries = build_settings_item_entries(cfg, plugins);
        refresh_items_listbox(st.c_pan_items, &st.item_entries);

        list_reset(st.c_plg_list);
        st.plugin_names.clear();
        for p in plugins.plugins() {
            st.plugin_names.push(p.file_name.clone());
            let state_tag = match &p.state {
                PluginState::Loaded => "Loaded".to_string(),
                PluginState::Disabled => "Disabled (Restart to load)".to_string(),
                PluginState::UnsupportedArchitecture(m) => format!("Unsupported ({m})"),
                PluginState::VersionNotSupported(v) => format!("Unsupported API v{v}"),
                PluginState::ModuleLoadFailed(e) | PluginState::FunctionGetFailed(e) => {
                    format!("Failed ({e})")
                }
            };
            let title = if p.metadata.name.is_empty() {
                &p.file_name
            } else {
                &p.metadata.name
            };
            list_add(
                st.c_plg_list,
                &format!("{title}  [v{}]  —  {state_tag}", p.metadata.version),
            );
        }
    });
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let handled = SETTINGS_STATE.with(|c| {
                if let Some(ref st) = *c.borrow() {
                    unsafe {
                        let _ = FillRect(hdc, &r, st.theme.bg_brush);
                    }
                    true
                } else {
                    false
                }
            });
            if handled {
                return LRESULT(1);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            return SETTINGS_STATE.with(|c| {
                if let Some(ref st) = *c.borrow() {
                    st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), false)
                } else {
                    LRESULT(0)
                }
            });
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return SETTINGS_STATE.with(|c| {
                if let Some(ref st) = *c.borrow() {
                    st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), true)
                } else {
                    LRESULT(0)
                }
            });
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                IDC_TAB_GENERAL => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            switch_settings_tab(st, 0);
                        }
                    });
                }
                IDC_TAB_PANEL => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            switch_settings_tab(st, 1);
                        }
                    });
                }
                IDC_TAB_FLOATING => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            switch_settings_tab(st, 2);
                        }
                    });
                }
                IDC_TAB_PLUGINS => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            switch_settings_tab(st, 3);
                        }
                    });
                }
                IDC_BTN_APPLY => {
                    push_ui_event(UiEvent::ConfigUpdatedFromUi);
                    set_settings_status("Settings saved.");
                }
                IDC_BTN_CLOSE => unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                IDC_GEN_IMPORT_INI => {
                    push_ui_event(UiEvent::ImportLegacyConfigRequested);
                }
                IDC_PAN_ITEMS_LIST if code == LBN_SELCHANGE as u16 => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut()
                            && let Some(idx) = list_get_sel(st.c_pan_items)
                            && let Some(entry) = st.item_entries.get(idx)
                        {
                            set_window_text_str(st.c_pan_item_label, &entry.label);
                        }
                    });
                }
                IDC_PAN_ITEM_TOGGLE => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut()
                            && let Some(idx) = list_get_sel(st.c_pan_items)
                            && let Some(entry) = st.item_entries.get_mut(idx)
                        {
                            entry.enabled = !entry.enabled;
                            refresh_items_listbox(st.c_pan_items, &st.item_entries);
                        }
                    });
                }
                IDC_PAN_ITEM_UP => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut()
                            && let Some(idx) = list_get_sel(st.c_pan_items)
                            && idx > 0
                        {
                            st.item_entries.swap(idx, idx - 1);
                            refresh_items_listbox(st.c_pan_items, &st.item_entries);
                            list_set_sel(st.c_pan_items, idx - 1);
                        }
                    });
                }
                IDC_PAN_ITEM_DOWN => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut()
                            && let Some(idx) = list_get_sel(st.c_pan_items)
                            && idx + 1 < st.item_entries.len()
                        {
                            st.item_entries.swap(idx, idx + 1);
                            refresh_items_listbox(st.c_pan_items, &st.item_entries);
                            list_set_sel(st.c_pan_items, idx + 1);
                        }
                    });
                }
                IDC_PAN_ITEM_LABEL_SET => {
                    SETTINGS_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut()
                            && let Some(idx) = list_get_sel(st.c_pan_items)
                            && let Some(entry) = st.item_entries.get_mut(idx)
                        {
                            entry.label = get_window_text_str(st.c_pan_item_label);
                            refresh_items_listbox(st.c_pan_items, &st.item_entries);
                        }
                    });
                }
                IDC_PLG_TOGGLE => {
                    let sel = SETTINGS_STATE.with(|c| {
                        c.borrow()
                            .as_ref()
                            .and_then(|st| list_get_sel(st.c_plg_list))
                    });
                    if let Some(idx) = sel {
                        push_ui_event(UiEvent::TogglePluginEnabled(idx));
                    }
                }
                IDC_PLG_OPTIONS => {
                    let sel = SETTINGS_STATE.with(|c| {
                        c.borrow()
                            .as_ref()
                            .and_then(|st| list_get_sel(st.c_plg_list))
                    });
                    if let Some(idx) = sel {
                        push_ui_event(UiEvent::InvokePluginOptions(idx));
                    }
                }
                IDC_PLG_DETAILS => {
                    let sel = SETTINGS_STATE.with(|c| {
                        c.borrow()
                            .as_ref()
                            .and_then(|st| list_get_sel(st.c_plg_list))
                    });
                    if let Some(idx) = sel {
                        push_ui_event(UiEvent::OpenPluginDetailsDialog(idx));
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            SETTINGS_STATE.with(|c| {
                *c.borrow_mut() = None;
            });
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn settings_hwnd_if_open() -> isize {
    SETTINGS_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|st| st.hwnd.0 as isize)
            .filter(|&h| h != 0 && unsafe { IsWindow(Some(HWND(h as *mut _))).as_bool() })
            .unwrap_or(0)
    })
}

// ======================= CONNECTION DETAILS WINDOW =======================

pub fn open_or_focus_connection_details(
    details: &[AdapterConnectionDetail],
    look: &LookConfig,
) {
    let existing = CONN_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|st| st.hwnd)
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        update_connection_details(details);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(CONN_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(conn_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("Connection Details");
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            180,
            140,
            560,
            430,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(560), s(430), SWP_NOMOVE);
        apply_dialog_dwm_theme(hwnd, look);

        let theme = ThemeGdiResources::new(look, dpi);
        let _lbl = create_ctrl(hwnd, "STATIC", "Adapter:", 0, 0, s(14), s(16), s(65), s(22), 0, theme.bold_font);
        let combo = create_ctrl(hwnd, "COMBOBOX", "", 0x0003 | WS_TABSTOP.0, 0, s(86), s(14), s(446), s(160), IDC_CONN_COMBO, theme.font);
        let text = create_ctrl(
            hwnd,
            "EDIT",
            "",
            ES_MULTILINE as u32 | ES_READONLY as u32 | WS_BORDER.0 | WS_VSCROLL.0,
            0,
            s(14),
            s(48),
            s(518),
            s(298),
            IDC_CONN_TEXT,
            theme.mono_font,
        );
        let _btn = create_ctrl(hwnd, "BUTTON", "Close", BS_PUSHBUTTON as u32, 0, s(442), s(356), s(90), s(28), IDC_CONN_CLOSE, theme.font);

        let state = ConnDetailsState {
            hwnd,
            theme,
            combo,
            text,
            details: Vec::new(),
            selected_idx: 0,
        };
        CONN_STATE.with(|c| {
            *c.borrow_mut() = Some(state);
        });
        update_connection_details(details);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn update_connection_details(details: &[AdapterConnectionDetail]) {
    CONN_STATE.with(|c| {
        let mut borrow = c.borrow_mut();
        let Some(st) = borrow.as_mut() else {
            return;
        };
        if unsafe { !IsWindow(Some(st.hwnd)).as_bool() } {
            return;
        }
        let count_changed = st.details.len() != details.len();
        st.details = details.to_vec();
        if count_changed {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                    st.combo,
                    CB_RESETCONTENT,
                    None,
                    None,
                );
            }
            for d in &st.details {
                let label = if d.info.description.is_empty() {
                    &d.info.name
                } else {
                    &d.info.description
                };
                combo_add(st.combo, label);
            }
            if !st.details.is_empty() {
                st.selected_idx = st.selected_idx.min(st.details.len() - 1);
                combo_set_sel(st.combo, st.selected_idx);
            }
        }
        render_selected_connection(st);
    });
}

fn render_selected_connection(st: &ConnDetailsState) {
    let Some(d) = st.details.get(st.selected_idx) else {
        set_window_text_str(st.text, "No network adapters discovered.");
        return;
    };
    let fmt = tm_core::PublicFormatSettings::default();
    let link_mbps = d.info.link_speed_bps / 1_000_000;
    let body = format!(
        "Name:            {}\r\n\
         Friendly Name:   {}\r\n\
         Description:     {}\r\n\
         Status:          {}\r\n\
         Hardware:        {}\r\n\
         MAC Address:     {}\r\n\
         Link Speed:      {} Mbps\r\n\
         IPv4 Addresses:  {}\r\n\
         IPv6 Addresses:  {}\r\n\
         Gateways:        {}\r\n\
         Upload Speed:    {}\r\n\
         Download Speed:  {}\r\n\
         Session Sent:    {}\r\n\
         Session Recv:    {}\r\n\
         Total Sent:      {}\r\n\
         Total Recv:      {}\r\n\
         Uptime:          {} s",
        d.info.name,
        d.info.friendly_name,
        d.info.description,
        if d.info.is_up { "Connected" } else { "Disconnected" },
        if d.info.is_hardware { "Yes" } else { "Virtual/Other" },
        d.info.mac_address,
        link_mbps,
        if d.info.ipv4_addresses.is_empty() {
            "-".to_string()
        } else {
            d.info.ipv4_addresses.join(", ")
        },
        if d.info.ipv6_addresses.is_empty() {
            "-".to_string()
        } else {
            d.info.ipv6_addresses.join(", ")
        },
        if d.gateways.is_empty() {
            "-".to_string()
        } else {
            d.gateways.join(", ")
        },
        format_speed(d.up_speed_bps, &fmt),
        format_speed(d.down_speed_bps, &fmt),
        kbytes_to_string(d.bytes_sent_session / 1024),
        kbytes_to_string(d.bytes_recv_session / 1024),
        kbytes_to_string(d.info.bytes_sent_total / 1024),
        kbytes_to_string(d.info.bytes_recv_total / 1024),
        d.uptime_secs,
    );
    set_window_text_str(st.text, &body);
}

unsafe extern "system" fn conn_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let handled = CONN_STATE.with(|c| {
                c.borrow().as_ref().is_some_and(|st| {
                    unsafe {
                        let _ = FillRect(hdc, &r, st.theme.bg_brush);
                    }
                    true
                })
            });
            if handled {
                return LRESULT(1);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            return CONN_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), false))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return CONN_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), true))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if id == IDC_CONN_COMBO && code == CBN_SELCHANGE as u16 {
                CONN_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.selected_idx = combo_get_sel(st.combo);
                        render_selected_connection(st);
                    }
                });
            } else if id == IDC_CONN_CLOSE {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            CONN_STATE.with(|c| {
                *c.borrow_mut() = None;
            });
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// ======================= HISTORY TRAFFIC WINDOW =======================

pub fn open_or_focus_history(
    history: &HistoryTrafficFile,
    cfg: &AppConfig,
    look: &LookConfig,
) {
    let existing = HISTORY_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|st| st.hwnd)
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        update_history_window(history);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(HISTORY_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(history_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("History Traffic");
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            160,
            120,
            640,
            470,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(640), s(470), SWP_NOMOVE);
        apply_dialog_dwm_theme(hwnd, look);

        let theme = ThemeGdiResources::new(look, dpi);
        let _lbl = create_ctrl(hwnd, "STATIC", "View:", 0, 0, s(14), s(16), s(44), s(22), 0, theme.bold_font);
        let view_combo = create_ctrl(hwnd, "COMBOBOX", "", 0x0003 | WS_TABSTOP.0, 0, s(60), s(14), s(110), s(140), IDC_HIST_VIEW, theme.font);
        for v in ["Day", "Week", "Month", "Quarter", "Year"] {
            combo_add(view_combo, v);
        }
        combo_set_sel(view_combo, cfg.history.view_type.as_i32() as usize);

        let chk_calendar = create_ctrl(hwnd, "BUTTON", "Calendar", BS_AUTOCHECKBOX as u32, 0, s(184), s(16), s(90), s(22), IDC_HIST_CALENDAR, theme.font);
        let chk_sunday = create_ctrl(hwnd, "BUTTON", "Sunday first", BS_AUTOCHECKBOX as u32, 0, s(280), s(16), s(110), s(22), IDC_HIST_SUNDAY, theme.font);
        set_check(chk_sunday, cfg.history.sunday_first);

        let btn_prev = create_ctrl(hwnd, "BUTTON", "< Prev", BS_PUSHBUTTON as u32, 0, s(404), s(13), s(68), s(26), IDC_HIST_PREV, theme.font);
        let btn_next = create_ctrl(hwnd, "BUTTON", "Next >", BS_PUSHBUTTON as u32, 0, s(478), s(13), s(68), s(26), IDC_HIST_NEXT, theme.font);

        let list = create_ctrl(hwnd, "LISTBOX", "", 0x0001 | WS_BORDER.0 | WS_VSCROLL.0 | WS_TABSTOP.0, 0, s(14), s(48), s(596), s(340), IDC_HIST_LIST, theme.mono_font);
        let _btn_close = create_ctrl(hwnd, "BUTTON", "Close", BS_PUSHBUTTON as u32, 0, s(520), s(396), s(90), s(28), IDC_HIST_CLOSE, theme.font);

        let today = history.today_date();
        let mut st = HistoryState {
            hwnd,
            theme,
            view_combo,
            chk_calendar,
            chk_sunday,
            btn_prev,
            btn_next,
            list,
            calendar_mode: false,
            sunday_first: cfg.history.sunday_first,
            view_type: cfg.history.view_type,
            cal_year: today.year(),
            cal_month: today.month(),
            history_cache: history.clone(),
        };
        render_history_state(&mut st);

        HISTORY_STATE.with(|c| {
            *c.borrow_mut() = Some(st);
        });
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn update_history_window(history: &HistoryTrafficFile) {
    HISTORY_STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut()
            && unsafe { IsWindow(Some(st.hwnd)).as_bool() }
        {
            st.history_cache = history.clone();
            render_history_state(st);
        }
    });
}

fn render_history_state(st: &mut HistoryState) {
    list_reset(st.list);
    unsafe {
        let show_nav = if st.calendar_mode { SW_SHOW } else { SW_HIDE };
        let _ = ShowWindow(st.btn_prev, show_nav);
        let _ = ShowWindow(st.btn_next, show_nav);
    }

    if st.calendar_mode {
        list_add(
            st.list,
            &format!("Calendar: {:04}-{:02}", st.cal_year, st.cal_month),
        );
        let header = if st.sunday_first {
            "Sun        Mon        Tue        Wed        Thu        Fri        Sat"
        } else {
            "Mon        Tue        Wed        Thu        Fri        Sat        Sun"
        };
        list_add(st.list, header);
        let grid = st
            .history_cache
            .calendar_month(st.cal_year, st.cal_month, st.sunday_first);
        for row in grid {
            let mut line = String::new();
            for cell in row {
                if cell.day == 0 {
                    line.push_str("           ");
                } else if cell.total_kb > 0 {
                    let s = format!("{:02}:{}", cell.day, kbytes_to_string(cell.total_kb));
                    line.push_str(&format!("{s:<11}"));
                } else {
                    line.push_str(&format!("{:02}:--      ", cell.day));
                }
            }
            list_add(st.list, line.trim_end());
        }
    } else {
        list_add(
            st.list,
            &format!(
                "{:<14} {:>14} {:>14} {:>14}",
                "Period", "Upload", "Download", "Total"
            ),
        );
        let rows = st
            .history_cache
            .aggregate(st.view_type, st.sunday_first);
        for row in rows {
            let up = if row.mixed {
                "-".to_string()
            } else {
                kbytes_to_string(row.up_kb)
            };
            let dn = if row.mixed {
                "-".to_string()
            } else {
                kbytes_to_string(row.down_kb)
            };
            let tot = kbytes_to_string(row.total_kb);
            list_add(
                st.list,
                &format!("{:<14} {:>14} {:>14} {:>14}", row.label, up, dn, tot),
            );
        }
    }
}

unsafe extern "system" fn history_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let handled = HISTORY_STATE.with(|c| {
                c.borrow().as_ref().is_some_and(|st| {
                    unsafe {
                        let _ = FillRect(hdc, &r, st.theme.bg_brush);
                    }
                    true
                })
            });
            if handled {
                return LRESULT(1);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            return HISTORY_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), false))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return HISTORY_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), true))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                IDC_HIST_VIEW if code == CBN_SELCHANGE as u16 => {
                    HISTORY_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.view_type =
                                HistoryTrafficViewType::from_i32(combo_get_sel(st.view_combo) as i32);
                            render_history_state(st);
                        }
                    });
                }
                IDC_HIST_CALENDAR => {
                    HISTORY_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.calendar_mode = get_check(st.chk_calendar);
                            render_history_state(st);
                        }
                    });
                }
                IDC_HIST_SUNDAY => {
                    HISTORY_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.sunday_first = get_check(st.chk_sunday);
                            render_history_state(st);
                        }
                    });
                }
                IDC_HIST_PREV => {
                    HISTORY_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            if st.cal_month <= 1 {
                                st.cal_year -= 1;
                                st.cal_month = 12;
                            } else {
                                st.cal_month -= 1;
                            }
                            render_history_state(st);
                        }
                    });
                }
                IDC_HIST_NEXT => {
                    HISTORY_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            if st.cal_month >= 12 {
                                st.cal_year += 1;
                                st.cal_month = 1;
                            } else {
                                st.cal_month += 1;
                            }
                            render_history_state(st);
                        }
                    });
                }
                IDC_HIST_CLOSE => unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                _ => {}
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            HISTORY_STATE.with(|c| {
                *c.borrow_mut() = None;
            });
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// ======================= PLUGIN DETAILS WINDOW =======================

pub fn open_plugin_details_dialog(
    plugins: &PluginManager,
    plugin_idx: usize,
    look: &LookConfig,
) {
    let Some(plugin) = plugins.plugin(plugin_idx) else {
        return;
    };

    let existing = PLUGIN_DETAILS_STATE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|st| st.hwnd)
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(PLUGIN_DETAILS_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(plugin_details_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("Plugin Details");
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            220,
            180,
            500,
            380,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(500), s(380), SWP_NOMOVE);
        apply_dialog_dwm_theme(hwnd, look);

        let theme = ThemeGdiResources::new(look, dpi);
        let text = create_ctrl(
            hwnd,
            "EDIT",
            "",
            ES_MULTILINE as u32 | ES_READONLY as u32 | WS_BORDER.0 | WS_VSCROLL.0,
            0,
            s(14),
            s(14),
            s(456),
            s(280),
            IDC_PDET_TEXT,
            theme.mono_font,
        );
        let _close = create_ctrl(hwnd, "BUTTON", "Close", BS_PUSHBUTTON as u32, 0, s(380), s(304), s(90), s(28), IDC_PDET_CLOSE, theme.font);

        let mut item_lines = Vec::new();
        for it in plugin.items() {
            item_lines.push(format!(
                "  - {} ({}) [custom={}, dbl_excl={}]",
                it.name(),
                it.id(),
                it.is_custom_draw(),
                it.is_double_line_exclusive()
            ));
        }

        let body = format!(
            "File:        {}\r\n\
             Path:        {}\r\n\
             State:       {:?}\r\n\
             API Version: {}\r\n\
             Name:        {}\r\n\
             Version:     {}\r\n\
             Author:      {}\r\n\
             Copyright:   {}\r\n\
             URL:         {}\r\n\
             Description: {}\r\n\r\n\
             Items ({}):\r\n{}",
            plugin.file_name,
            plugin.file_path.display(),
            plugin.state,
            plugin.api_version,
            plugin.metadata.name,
            plugin.metadata.version,
            plugin.metadata.author,
            plugin.metadata.copyright,
            plugin.metadata.url,
            plugin.metadata.description,
            plugin.item_count(),
            if item_lines.is_empty() {
                "  (none)".to_string()
            } else {
                item_lines.join("\r\n")
            }
        );
        set_window_text_str(text, &body);

        PLUGIN_DETAILS_STATE.with(|c| {
            *c.borrow_mut() = Some(PluginDetailsState { hwnd, theme });
        });
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn plugin_details_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let handled = PLUGIN_DETAILS_STATE.with(|c| {
                c.borrow().as_ref().is_some_and(|st| {
                    unsafe {
                        let _ = FillRect(hdc, &r, st.theme.bg_brush);
                    }
                    true
                })
            });
            if handled {
                return LRESULT(1);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            return PLUGIN_DETAILS_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), false))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_CTLCOLOREDIT => {
            return PLUGIN_DETAILS_STATE.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|st| st.theme.handle_ctl_color(HDC(wparam.0 as *mut _), true))
                    .unwrap_or(LRESULT(0))
            });
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            if id == IDC_PDET_CLOSE {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            PLUGIN_DETAILS_STATE.with(|c| {
                *c.borrow_mut() = None;
            });
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

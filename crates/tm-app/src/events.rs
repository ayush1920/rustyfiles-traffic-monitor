use std::cell::RefCell;
use std::collections::VecDeque;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_UI_EVENT: u32 = WM_APP + 1;
pub const WM_APP_METRICS_UPDATE: u32 = WM_APP + 2;
pub const WM_APP_LOOK_CHANGED: u32 = WM_APP + 3;
pub const WM_APP_DOCK_CHANGED: u32 = WM_APP + 4;
pub const WM_APP_PLUGIN_NOTIFY: u32 = WM_APP + 5;
pub const WM_APP_IPC_COMMAND: u32 = WM_APP + 6;
pub const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 7;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MouseClickKind {
    LeftUp,
    DoubleClick,
    RightUp,
    Wheel(i16),
}

#[derive(Clone, Debug)]
pub enum UiEvent {
    PanelPaint,
    PanelDpiChanged(i32),
    PanelMoved {
        x: i32,
        y: i32,
        monitor_id: String,
        rel_x: i32,
        rel_y: i32,
        work_w: i32,
        work_h: i32,
        monitor_index: u32,
    },
    PanelHover(i32, i32),
    PanelLeave,
    PanelMouse {
        kind: MouseClickKind,
        x: i32,
        y: i32,
        ctrl: bool,
        shift: bool,
    },
    TaskbarHover(i32, i32),
    TaskbarLeave,
    TaskbarMouse {
        kind: MouseClickKind,
        x: i32,
        y: i32,
    },
    TaskbarDpiChanged(i32),
    DisplayConfigChanged,
    TrayLeftClick,
    TrayDoubleClick,
    TrayRightClick,
    OpenSettingsDialog,
    OpenConnectionDialog,
    OpenHistoryDialog,
    OpenPluginDetailsDialog(usize),
    InvokePluginOptions(usize),
    ConfigUpdatedFromUi,
    PreviewAppearance {
        appearance: tm_config::AppearanceConfig,
        corner_radius: i32,
    },
    ClearAppearancePreview,
    RefreshProvidersNow,
    ImportLegacyConfigRequested,
    TogglePluginEnabled(usize),
    RequestExit,
}

thread_local! {
    static COORDINATOR_HWND: RefCell<HWND> = RefCell::new(HWND::default());
    static UI_EVENT_QUEUE: RefCell<VecDeque<UiEvent>> = RefCell::new(VecDeque::with_capacity(32));
}

pub fn set_coordinator_hwnd(hwnd: HWND) {
    COORDINATOR_HWND.with(|cell| {
        *cell.borrow_mut() = hwnd;
    });
}

pub fn push_ui_event(ev: UiEvent) {
    UI_EVENT_QUEUE.with(|q| {
        q.borrow_mut().push_back(ev);
    });
    let hwnd = COORDINATOR_HWND.with(|c| *c.borrow());
    if !hwnd.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_UI_EVENT, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn drain_ui_events() -> Vec<UiEvent> {
    UI_EVENT_QUEUE.with(|q| q.borrow_mut().drain(..).collect())
}

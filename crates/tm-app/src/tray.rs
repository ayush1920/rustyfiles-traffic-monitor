use crate::events::WM_APP_TRAY_CALLBACK;
use crate::gdi_util::create_dynamic_tray_icon;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

const TRAY_ICON_ID: u32 = 1;

fn copy_wide_fixed<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (idx, unit) in text.encode_utf16().take(N - 1).enumerate() {
        dst[idx] = unit;
    }
}

pub struct TrayIcon {
    owner_hwnd: HWND,
    icon: Option<HICON>,
    added: bool,
    last_dark: bool,
}

impl TrayIcon {
    pub fn new(owner_hwnd: HWND) -> Self {
        Self {
            owner_hwnd,
            icon: None,
            added: false,
            last_dark: true,
        }
    }

    pub fn sync(&mut self, show: bool, dark_mode: bool, active_traffic: bool, tip: &str) {
        if self.owner_hwnd.0.is_null() {
            return;
        }
        if !show {
            self.remove();
            return;
        }
        if self.icon.is_none() || dark_mode != self.last_dark {
            if let Some(old) = self.icon.take() {
                unsafe {
                    let _ = DestroyIcon(old);
                }
            }
            self.icon = create_dynamic_tray_icon(dark_mode, active_traffic);
            self.last_dark = dark_mode;
        }

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.owner_hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_TIP | if self.icon.is_some() { NIF_ICON } else { Default::default() },
            uCallbackMessage: WM_APP_TRAY_CALLBACK,
            hIcon: self.icon.unwrap_or_default(),
            ..Default::default()
        };
        copy_wide_fixed(&mut nid.szTip, tip);

        unsafe {
            if !self.added {
                if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    self.added = true;
                }
            } else {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }

    pub fn show_balloon(&mut self, title: &str, message: &str) {
        if self.owner_hwnd.0.is_null() {
            return;
        }
        if !self.added {
            self.sync(true, self.last_dark, false, "TrafficMonitor");
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.owner_hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        copy_wide_fixed(&mut nid.szInfoTitle, title);
        copy_wide_fixed(&mut nid.szInfo, message);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn remove(&mut self) {
        if self.added && !self.owner_hwnd.0.is_null() {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.owner_hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
        if let Some(ic) = self.icon.take() {
            unsafe {
                let _ = DestroyIcon(ic);
            }
        }
    }
}

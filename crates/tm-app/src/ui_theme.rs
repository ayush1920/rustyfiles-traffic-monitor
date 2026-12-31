use crate::gdi_util::create_control_font;
use crate::ipc::to_wide_null;
use std::ffi::c_void;
use tm_config::{
    AcrylicBlur, AppearanceConfig, LookConfig, LookMaterial, WindowMaterial, parse_hex_rgba,
};
use tm_core::{ColorRef, FontInfo};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_BORDER_COLOR,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, HGDIOBJ, ScreenToClient,
    SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWL_STYLE, GetClientRect, HTCAPTION, HTCLIENT, STYLESTRUCT, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCPAINT, WM_SETFONT, WM_STYLECHANGING,
    WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::PCWSTR;

const DWMSBT_NONE: i32 = 1;
const DWMSBT_MAINWINDOW: i32 = 2; // Windows 11 Mica
const DWMWCP_DONOTROUND: u32 = 1;
const DWMWCP_ROUND: u32 = 2;
const DWMWCP_ROUNDSMALL: u32 = 3;

const WCA_ACCENT_POLICY: i32 = 19;
const ACCENT_DISABLED: i32 = 0;
const ACCENT_ENABLE_BLURBEHIND: i32 = 3;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: u32,
    color: u32,
    animation: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attribute: i32,
    data: *mut c_void,
    size: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;

pub fn set_composition_accent(hwnd: HWND, state: i32, flags: u32, color_abgr: u32) {
    unsafe {
        let user32_w = to_wide_null("user32.dll");
        let Ok(user32) = GetModuleHandleW(PCWSTR(user32_w.as_ptr())) else {
            return;
        };
        let proc_name = c"SetWindowCompositionAttribute";
        if let Some(addr) = GetProcAddress(user32, windows::core::PCSTR(proc_name.as_ptr().cast()))
        {
            let set_comp: SetWindowCompositionAttributeFn = std::mem::transmute(addr);
            let mut accent = AccentPolicy {
                state,
                flags,
                color: color_abgr,
                animation: 0,
            };
            let mut data = WindowCompositionAttribData {
                attribute: WCA_ACCENT_POLICY,
                data: (&mut accent as *mut AccentPolicy).cast::<c_void>(),
                size: std::mem::size_of::<AccentPolicy>(),
            };
            let _ = set_comp(hwnd, &mut data);
        }
    }
}

/// Maps a logical pixel corner radius to Windows 11 `DWM_WINDOW_CORNER_PREFERENCE`.
pub fn dwm_corner_preference_for_radius(radius: i32) -> u32 {
    if radius <= 0 {
        DWMWCP_DONOTROUND
    } else if radius <= 5 {
        DWMWCP_ROUNDSMALL
    } else {
        DWMWCP_ROUND
    }
}

/// Applies DeskKeep-aligned Windows 11 DWM Mica / Acrylic (Off, Light, Full blur) / Plain Solid
/// backdrop, rounded outer frame corners, subtle hairline frame border, and Dark/Light polarity.
///
/// Important (matches DeskKeep `platform.rs::apply_window_style`):
/// - `Acrylic + Off` leaves `ACCENT_DISABLED` + `DWMSBT_NONE` so the window's premultiplied
///   surface alpha (`window_bg`) gives crystal-clear 0%-blur tinted glass without double-tinting.
/// - `Acrylic + Light` applies `ACCENT_ENABLE_BLURBEHIND (0, 0)` (subtle frosted blur without
///   heavy Acrylic noise/luminosity) while `window_bg` alpha controls exact Tint Opacity.
/// - `Acrylic + Full` applies `ACCENT_ENABLE_ACRYLICBLURBEHIND (2, 0x0C...)` with ultra-low
///   5% internal alpha (`0x0C`) so `window_bg` alpha cleanly controls Tint Opacity (20%..95%).
/// - `Mica` sets `DWMSBT_MAINWINDOW` after resetting WCA and flipping immersive dark mode;
///   the surface clears to transparent alpha=0 so native Win11 Mica shines through unsmothered.
pub fn apply_window_appearance_with_corners(
    hwnd: HWND,
    dark: bool,
    appearance: &AppearanceConfig,
    corner_radius: Option<i32>,
) {
    if hwnd.0.is_null() {
        return;
    }
    let dark_val: i32 = if dark { 1 } else { 0 };
    let corner_pref: u32 = corner_radius
        .map(dwm_corner_preference_for_radius)
        .unwrap_or(DWMWCP_ROUND);
    let backdrop_val: i32 = match appearance.material {
        WindowMaterial::Acrylic | WindowMaterial::Plain => DWMSBT_NONE,
        WindowMaterial::Mica => DWMSBT_MAINWINDOW,
    };
    let border_color: u32 = if dark {
        0x0038_322E // BGR for #2E3238 (DeskKeep dark hairline)
    } else {
        0x00CE_C7C2 // BGR for #C2C7CE (DeskKeep light hairline)
    };
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        // Match DeskKeep (`winit` `.with_transparent(true)`): enable alpha transparency via
        // `DwmEnableBlurBehindWindow` with an empty region `CreateRectRgn(0, 0, -1, -1)` for
        // Acrylic modes (0% blur base so Off = pure clear glass, Light = BlurBehind, Full = Acrylic),
        // and disable it for Mica / Plain so DWM Mica owns the backdrop cleanly.
        if appearance.material == WindowMaterial::Acrylic {
            let empty_rgn = CreateRectRgn(0, 0, -1, -1);
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: true.into(),
                hRgnBlur: empty_rgn,
                fTransitionOnMaximized: false.into(),
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
            if !empty_rgn.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(empty_rgn.0));
            }
        } else {
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE,
                fEnable: false.into(),
                ..Default::default()
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
        }

        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        // Reset legacy WCA and system backdrop before flipping immersive dark mode so Windows 11
        // Mica immediately adopts Dark/Light polarity without sticking to the previous theme.
        set_composition_accent(hwnd, ACCENT_DISABLED, 0, 0);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&DWMSBT_NONE as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_val as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner_pref as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border_color as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop_val as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }

    if appearance.material == WindowMaterial::Acrylic {
        match appearance.acrylic_blur {
            AcrylicBlur::Off => {
                // Pure transparent tinted glass (0% blur); surface window_bg alpha controls tint.
            }
            AcrylicBlur::Light => {
                // Reduced frosted blur without heavy Acrylic noise/luminosity overlay.
                set_composition_accent(hwnd, ACCENT_ENABLE_BLURBEHIND, 0, 0);
            }
            AcrylicBlur::Full => {
                // Heavy Win11 Acrylic blur with ultra-low internal tint (0x0C ~= 5%)
                // so Tint Opacity smoothly controls transparency via surface window_bg.
                let abgr = if dark { 0x0C1A_1816 } else { 0x0CFC_F9F9 };
                set_composition_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, 2, abgr);
            }
        }
    }

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Applies DeskKeep-aligned Windows 11 DWM Mica / Acrylic / Plain backdrop to standard windows.
pub fn apply_window_appearance(hwnd: HWND, dark: bool, appearance: &AppearanceConfig) {
    apply_window_appearance_with_corners(hwnd, dark, appearance, None);
}

const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
const BORDERLESS_STRIP: u32 =
    WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;

/// Handles DeskKeep-style borderless non-client messages (`WS_POPUP | WS_THICKFRAME` +
/// `WM_NCCALCSIZE(0)` + draggable `HTCAPTION` header bar) so Windows 11 DWM Acrylic/Mica,
/// rounded corners, and drop shadow render edge-to-edge without Win32 caption chrome artifacts.
pub fn handle_borderless_frame_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    dpi: i32,
    drag_bar_logical_h: f32,
    right_buttons_logical_w: f32,
) -> Option<LRESULT> {
    match msg {
        WM_STYLECHANGING if wparam.0 as i32 == GWL_STYLE.0 && lparam.0 != 0 => {
            let ss = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
            ss.styleNew = (ss.styleNew & !BORDERLESS_STRIP) | WS_POPUP.0 | WS_THICKFRAME.0;
            Some(LRESULT(0))
        }
        WM_NCCALCSIZE if wparam.0 != 0 => Some(LRESULT(0)),
        WM_NCACTIVATE => {
            unsafe {
                let _ = DefWindowProcW(hwnd, msg, wparam, LPARAM(-1));
            }
            Some(LRESULT(1))
        }
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => Some(LRESULT(0)),
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let mut cr = RECT::default();
            unsafe {
                if ScreenToClient(hwnd, &mut pt).as_bool() && GetClientRect(hwnd, &mut cr).is_ok() {
                    let scale = dpi.max(96) as f32 / 96.0;
                    let tb_h = (drag_bar_logical_h * scale).round() as i32;
                    let btn_w = (right_buttons_logical_w * scale).round() as i32;
                    if pt.y >= 0 && pt.y < tb_h && pt.x >= 0 && pt.x < (cr.right - btn_w) {
                        return Some(LRESULT(HTCAPTION as isize));
                    }
                }
            }
            Some(LRESULT(HTCLIENT as isize))
        }
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct UiThemePalette {
    pub is_dark: bool,
    pub bg: ColorRef,
    pub card: ColorRef,
    pub edit_bg: ColorRef,
    pub text: ColorRef,
    pub text_secondary: ColorRef,
    pub accent: ColorRef,
    pub border: ColorRef,
    pub font_info: FontInfo,
}

impl UiThemePalette {
    pub fn from_look(look: &LookConfig) -> Self {
        let is_dark = look.is_dark();
        let hex_or = |s: &str, dark_def: ColorRef, light_def: ColorRef| -> ColorRef {
            parse_hex_rgba(s)
                .map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
                .unwrap_or(if is_dark { dark_def } else { light_def })
        };
        let bg = hex_or(
            &look.colors.window,
            ColorRef::from_rgb(24, 26, 31),
            ColorRef::from_rgb(248, 249, 251),
        );
        let card = hex_or(
            &look.colors.card,
            ColorRef::from_rgb(30, 32, 37),
            ColorRef::from_rgb(255, 255, 255),
        );
        let edit_bg = hex_or(
            &look.colors.content,
            ColorRef::from_rgb(36, 39, 46),
            ColorRef::from_rgb(238, 241, 245),
        );
        let text = look.text_color_ref().unwrap_or(if is_dark {
            ColorRef::from_rgb(230, 232, 236)
        } else {
            ColorRef::from_rgb(24, 26, 31)
        });
        let text_secondary = look.secondary_text_color_ref().unwrap_or(if is_dark {
            ColorRef::from_rgb(148, 155, 164)
        } else {
            ColorRef::from_rgb(89, 95, 101)
        });
        let accent = look.accent_color_ref().unwrap_or(if is_dark {
            ColorRef::from_rgb(110, 149, 184)
        } else {
            ColorRef::from_rgb(58, 98, 130)
        });
        let border = hex_or(
            &look.colors.border,
            ColorRef::from_rgb(43, 47, 54),
            ColorRef::from_rgb(220, 224, 230),
        );
        let pt = ((9 * look.text_percent.clamp(75, 140)) / 100).max(8) as i32;
        let font_info = FontInfo {
            name: if look.font.is_empty() {
                "Segoe UI Variable".to_string()
            } else {
                look.font.clone()
            },
            size: pt,
            ..Default::default()
        };
        Self {
            is_dark,
            bg,
            card,
            edit_bg,
            text,
            text_secondary,
            accent,
            border,
            font_info,
        }
    }
}

pub struct ThemeGdiResources {
    pub palette: UiThemePalette,
    pub bg_brush: HBRUSH,
    pub card_brush: HBRUSH,
    pub edit_brush: HBRUSH,
    pub font: HFONT,
    pub bold_font: HFONT,
    pub mono_font: HFONT,
}

impl ThemeGdiResources {
    pub fn new(look: &LookConfig, dpi: i32) -> Self {
        let palette = UiThemePalette::from_look(look);
        let bg_brush = unsafe { CreateSolidBrush(COLORREF(palette.bg.0)) };
        let card_brush = unsafe { CreateSolidBrush(COLORREF(palette.card.0)) };
        let edit_brush = unsafe { CreateSolidBrush(COLORREF(palette.edit_bg.0)) };
        let font = create_control_font(&palette.font_info, dpi);
        let mut bold_info = palette.font_info.clone();
        bold_info.bold = true;
        let bold_font = create_control_font(&bold_info, dpi);
        let mono_info = FontInfo {
            name: "Consolas".to_string(),
            size: palette.font_info.size,
            ..Default::default()
        };
        let mono_font = create_control_font(&mono_info, dpi);
        Self {
            palette,
            bg_brush,
            card_brush,
            edit_brush,
            font,
            bold_font,
            mono_font,
        }
    }

    pub fn handle_ctl_color(&self, hdc: HDC, is_edit: bool) -> LRESULT {
        unsafe {
            SetTextColor(hdc, COLORREF(self.palette.text.0));
            if is_edit {
                SetBkColor(hdc, COLORREF(self.palette.edit_bg.0));
                LRESULT(self.edit_brush.0 as isize)
            } else {
                SetBkMode(hdc, TRANSPARENT);
                SetBkColor(hdc, COLORREF(self.palette.bg.0));
                LRESULT(self.bg_brush.0 as isize)
            }
        }
    }
}

impl Drop for ThemeGdiResources {
    fn drop(&mut self) {
        unsafe {
            if !self.bg_brush.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bg_brush.0));
            }
            if !self.card_brush.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.card_brush.0));
            }
            if !self.edit_brush.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.edit_brush.0));
            }
            if !self.font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.font.0));
            }
            if !self.bold_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bold_font.0));
            }
            if !self.mono_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.mono_font.0));
            }
        }
    }
}

pub fn apply_dialog_dwm_theme(hwnd: HWND, look: &LookConfig) {
    let app = AppearanceConfig {
        material: match look.material {
            LookMaterial::Mica | LookMaterial::MicaAlt => WindowMaterial::Mica,
            LookMaterial::Solid => WindowMaterial::Plain,
            LookMaterial::Acrylic | LookMaterial::Glass => WindowMaterial::Acrylic,
        },
        ..AppearanceConfig::default()
    };
    apply_window_appearance(hwnd, look.is_dark(), &app);
}

pub fn set_control_font(hwnd: HWND, font: HFONT) {
    unsafe {
        let _ = SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
    }
}

pub fn set_window_text_str(hwnd: HWND, text: &str) {
    let w = to_wide_null(text);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(
            hwnd,
            windows::core::PCWSTR(w.as_ptr()),
        );
    }
}

pub fn get_window_text_str(hwnd: HWND) -> String {
    unsafe {
        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }
}

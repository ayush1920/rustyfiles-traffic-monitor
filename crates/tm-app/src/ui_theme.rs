use crate::gdi_util::create_font_for_dpi;
use crate::ipc::to_wide_null;
use std::ffi::c_void;
use tm_config::{LookConfig, LookMaterial, parse_hex_rgba};
use tm_core::{ColorRef, FontInfo};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, HGDIOBJ, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETFONT};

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
            ColorRef::from_rgb(28, 30, 35),
            ColorRef::from_rgb(243, 244, 248),
        );
        let card = hex_or(
            &look.colors.card,
            ColorRef::from_rgb(40, 43, 50),
            ColorRef::from_rgb(255, 255, 255),
        );
        let edit_bg = hex_or(
            &look.colors.content,
            ColorRef::from_rgb(36, 39, 46),
            ColorRef::from_rgb(255, 255, 255),
        );
        let text = look
            .text_color_ref()
            .unwrap_or(if is_dark { ColorRef::WHITE } else { ColorRef::from_rgb(20, 22, 26) });
        let text_secondary = look.secondary_text_color_ref().unwrap_or(if is_dark {
            ColorRef::from_rgb(190, 196, 206)
        } else {
            ColorRef::from_rgb(90, 96, 108)
        });
        let accent = look
            .accent_color_ref()
            .unwrap_or(ColorRef::from_rgb(0, 103, 192));
        let border = hex_or(
            &look.colors.border,
            ColorRef::from_rgb(64, 68, 78),
            ColorRef::from_rgb(208, 212, 222),
        );
        let pt = ((9 * look.text_percent.clamp(75, 140)) / 100).max(8) as i32;
        let font_info = FontInfo {
            name: if look.font.is_empty() {
                "Segoe UI".to_string()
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
        let font = create_font_for_dpi(&palette.font_info, dpi);
        let mut bold_info = palette.font_info.clone();
        bold_info.bold = true;
        let bold_font = create_font_for_dpi(&bold_info, dpi);
        let mono_info = FontInfo {
            name: "Consolas".to_string(),
            size: palette.font_info.size,
            ..Default::default()
        };
        let mono_font = create_font_for_dpi(&mono_info, dpi);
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
    if hwnd.0.is_null() {
        return;
    }
    let dark: i32 = if look.is_dark() { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        // DWM_SYSTEMBACKDROP_TYPE: 1 = None, 2 = Mica, 3 = Acrylic, 4 = Tabbed/MicaAlt
        let backdrop: i32 = match look.material {
            LookMaterial::Mica => 2,
            LookMaterial::MicaAlt => 4,
            LookMaterial::Acrylic | LookMaterial::Glass => 3,
            LookMaterial::Solid => 1,
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

pub fn set_control_font(hwnd: HWND, font: HFONT) {
    unsafe {
        let _ = SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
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

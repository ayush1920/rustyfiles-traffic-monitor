use crate::ipc::to_wide_null;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use tm_config::{DockRect, LookConfig, LookMaterial, parse_hex_rgba};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOPMOST,
    IsWindowVisible, MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WM_DWMCOMPOSITIONCHANGED, WM_ERASEBKGND,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_THEMECHANGED, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const BACKDROP_CLASS: &str = "TrafficMonitorDetachedBackdrop";
static BACKDROP_NEEDS_REFRESH: AtomicBool = AtomicBool::new(false);
const WCA_ACCENT_POLICY: i32 = 19;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: i32 = 2;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    color: u32,
    animation: i32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attribute: i32,
    data: *mut c_void,
    size: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;

pub struct PanelBackdrop {
    hwnd: HWND,
    using_glass: bool,
    last_dark: bool,
    last_radius: i32,
    last_opacity: u8,
    last_material: LookMaterial,
    needs_refresh: bool,
}

impl PanelBackdrop {
    pub fn create() -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls_w = to_wide_null(BACKDROP_CLASS);
            let wc = WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(backdrop_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(to_wide_null("").as_ptr()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()?;

            Some(Self {
                hwnd,
                using_glass: false,
                last_dark: true,
                last_radius: -1,
                last_opacity: 0xD0,
                last_material: LookMaterial::Acrylic,
                needs_refresh: true,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn hide(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn apply_look_and_bounds(
        &mut self,
        rect: DockRect,
        content_hwnd: HWND,
        look: &LookConfig,
        corner_radius: i32,
        opacity: u8,
        acrylic_tint_rgb: u32,
    ) {
        if self.hwnd.0.is_null() || !rect.is_valid() {
            return;
        }
        let w = rect.width();
        let h = rect.height();
        let radius = corner_radius.clamp(0, h / 2);
        let dark = look.is_dark();

        let was_hidden = unsafe { !IsWindowVisible(self.hwnd).as_bool() };

        // Keep backdrop positioned just behind content_hwnd (both topmost, non-activating).
        unsafe {
            let insert_after = if !content_hwnd.0.is_null() {
                content_hwnd
            } else {
                HWND_TOPMOST
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(insert_after),
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }

        if radius != self.last_radius {
            apply_dwm_corner_preference(self.hwnd, radius);
            self.last_radius = radius;
            self.needs_refresh = true;
        }

        if BACKDROP_NEEDS_REFRESH.swap(false, Ordering::AcqRel) {
            self.needs_refresh = true;
        }

        if look.material != self.last_material
            || dark != self.last_dark
            || opacity != self.last_opacity
            || was_hidden
            || self.needs_refresh
        {
            self.configure_material(look, dark, radius, opacity, acrylic_tint_rgb);
            self.last_material = look.material;
            self.last_dark = dark;
            self.last_opacity = opacity;
            self.needs_refresh = false;
        }

        // If rf-glass transitioned asynchronously to Failed, fall back seamlessly to Acrylic.
        if self.using_glass
            && matches!(rf_glass::state(self.hwnd.0 as isize), rf_glass::GlassState::Failed(_))
        {
            rf_glass::detach(self.hwnd.0 as isize);
            self.using_glass = false;
            apply_acrylic_fallback(self.hwnd, look, opacity, acrylic_tint_rgb, true);
        }
    }

    pub fn notify_pointer_over(&self) {
        if self.using_glass && !self.hwnd.0.is_null() {
            rf_glass::pointer_over(self.hwnd.0 as isize);
        }
    }

    pub fn force_refresh(&mut self) {
        self.needs_refresh = true;
    }

    fn configure_material(
        &mut self,
        look: &LookConfig,
        dark: bool,
        radius: i32,
        opacity: u8,
        acrylic_tint_rgb: u32,
    ) {
        let hwnd_raw = self.hwnd.0 as isize;
        if look.material == LookMaterial::Glass {
            let params = if let Some(ref g) = look.glass {
                rf_glass::LookParams {
                    frost: g.frost as f32,
                    tint: g.tint as f32,
                    refraction: g.refraction as f32,
                    saturation: g.saturation as f32,
                }
            } else {
                rf_glass::LookParams::DEFAULT
            };
            rf_glass::set_look(params);
            rf_glass::set_tint_opacity_override(Some(opacity as f32 / 255.0));

            let opts = rf_glass::GlassOptions {
                dark,
                radius_px: Some(radius as f32),
                cut_corners: true,
                shape: None,
                shadow: None,
                notch_ear: None,
            };
            if rf_glass::attach_with(hwnd_raw, opts) {
                rf_glass::set_dark(hwnd_raw, dark);
                rf_glass::shown(hwnd_raw);
                if !matches!(rf_glass::state(hwnd_raw), rf_glass::GlassState::Failed(_)) {
                    self.using_glass = true;
                    return;
                }
            }
            rf_glass::detach(hwnd_raw);
            self.using_glass = false;
        } else if self.using_glass {
            rf_glass::detach(hwnd_raw);
            self.using_glass = false;
        }

        let blur = look.material != LookMaterial::Solid;
        apply_acrylic_fallback(self.hwnd, look, opacity, acrylic_tint_rgb, blur);
    }
}

impl Drop for PanelBackdrop {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            if self.using_glass {
                rf_glass::detach(self.hwnd.0 as isize);
                self.using_glass = false;
            }
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

fn apply_dwm_corner_preference(hwnd: HWND, radius: i32) {
    // DWM_WINDOW_CORNER_PREFERENCE: 1 = DWMWCP_DONOTROUND, 2 = DWMWCP_ROUND, 3 = DWMWCP_ROUNDSMALL
    let preference: u32 = if radius <= 0 {
        1
    } else if radius <= 4 {
        3
    } else {
        2
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&preference as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

pub fn apply_acrylic_fallback(
    hwnd: HWND,
    look: &LookConfig,
    opacity: u8,
    default_rgb: u32,
    use_blur: bool,
) {
    let bgr = if let Some([r, g, b, _]) = parse_hex_rgba(&look.colors.window) {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    } else if look.is_dark() {
        let r = (default_rgb >> 16) & 0xFF;
        let g = (default_rgb >> 8) & 0xFF;
        let b = default_rgb & 0xFF;
        r | (g << 8) | (b << 16)
    } else {
        0x00F2_F2F2
    };
    let color_abgr = ((opacity as u32) << 24) | bgr;
    let state = if use_blur {
        ACCENT_ENABLE_ACRYLICBLURBEHIND
    } else {
        ACCENT_ENABLE_TRANSPARENTGRADIENT
    };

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
                flags: 0,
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

unsafe extern "system" fn backdrop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED | WM_SETTINGCHANGE | WM_SHOWWINDOW => {
            BACKDROP_NEEDS_REFRESH.store(true, Ordering::Release);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

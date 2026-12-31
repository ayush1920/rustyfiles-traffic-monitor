//! Native Windows 11 Direct2D + DirectWrite Fluent UI toolkit for TrafficMonitor dialogs and overlays.
//!
//! Renders crisp anti-aliased controls onto a 32bpp premultiplied BGRA surface (`LayeredSurface`)
//! compatible with DWM Mica, Acrylic (Off/Light/Full blur + Tint Opacity), Plain Solid, and
//! `UpdateLayeredWindow` overlays — with zero Win32 child controls and zero `RefCell` re-entrancy.

use crate::gdi_util::LayeredSurface;
use crate::ipc::to_wide_null;
use std::cell::RefCell;
use std::collections::HashMap;
use tm_config::{AppearanceConfig, WindowMaterial};
use tm_core::ColorRef;
use windows_numerics::Vector2;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BitBlt, HDC, SRCCOPY};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::core::PCWSTR;

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - 2.0 * dx).max(0.0),
            h: (self.h - 2.0 * dy).max(0.0),
        }
    }

    pub fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn hex(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a,
        }
    }

    pub const fn from_colorref(c: ColorRef, a: f32) -> Self {
        Self {
            r: c.r() as f32 / 255.0,
            g: c.g() as f32 / 255.0,
            b: c.b() as f32 / 255.0,
            a,
        }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub const fn to_colorref(self) -> ColorRef {
        ColorRef::from_rgb(
            (self.r.clamp(0.0, 1.0) * 255.0) as u8,
            (self.g.clamp(0.0, 1.0) * 255.0) as u8,
            (self.b.clamp(0.0, 1.0) * 255.0) as u8,
        )
    }

    pub const fn alpha_u8(self) -> u8 {
        (self.a.clamp(0.0, 1.0) * 255.0) as u8
    }

    pub const fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FluentPalette {
    pub dark: bool,
    pub material: WindowMaterial,
    pub window_bg: Rgba,
    pub header_bg: Rgba,
    pub surface: Rgba,
    pub control: Rgba,
    pub control_hover: Rgba,
    pub control_active: Rgba,
    pub input_bg: Rgba,
    pub border: Rgba,
    pub hairline: Rgba,
    pub accent: Rgba,
    pub accent_hi: Rgba,
    pub accent_fill: Rgba,
    pub on_accent: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub text_faint: Rgba,
    pub green: Rgba,
    pub amber: Rgba,
    pub red: Rgba,
    pub popup_bg: Rgba,
}

impl FluentPalette {
    /// DeskKeep-aligned flat slate-blue (`#6E95B8`) design tokens calibrated for Windows 11
    /// Acrylic, Mica, and Plain (Solid) surfaces across Settings, secondary dialogs, and Standalone HUD.
    pub fn resolve(dark: bool, app: &AppearanceConfig) -> Self {
        let solid = app.material == WindowMaterial::Plain;
        let acrylic = app.material == WindowMaterial::Acrylic;
        let tint_a = (f32::from(app.tint_opacity.clamp(20, 95)) / 100.0).clamp(0.20, 0.95);
        if dark {
            Self {
                dark: true,
                material: app.material,
                window_bg: if solid {
                    Rgba::hex(0x1A1C1E, 1.0) // DeskKeep Solid Dark (#1A1C1E)
                } else if acrylic {
                    Rgba::hex(0x121416, tint_a) // DeskKeep Acrylic Dark (#121416 @ tint_opacity%)
                } else {
                    // Pure transparent alpha=0 so native Windows 11 Dark Mica shines unsmothered
                    Rgba::hex(0x121416, 0.0)
                },
                header_bg: if solid {
                    Rgba::hex(0x16181A, 1.0)
                } else {
                    Rgba::hex(0x000000, if acrylic { 0.14 } else { 0.10 })
                },
                surface: if solid {
                    Rgba::hex(0x202327, 1.0)
                } else {
                    // Sheer glass elevation so Tint Opacity & blur remain genuinely visible
                    Rgba::hex(0xFFFFFF, if acrylic { 0.045 } else { 0.04 })
                },
                control: if solid {
                    Rgba::hex(0x24272B, 1.0) // DeskKeep #24272B
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 18.0 / 255.0 } else { 14.0 / 255.0 })
                },
                control_hover: if solid {
                    Rgba::hex(0x2C3035, 1.0) // DeskKeep #2C3035
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 32.0 / 255.0 } else { 24.0 / 255.0 })
                },
                control_active: Rgba::hex(0x6E95B8, if acrylic { 64.0 / 255.0 } else { 52.0 / 255.0 }),
                input_bg: if solid {
                    Rgba::hex(0x1E2022, 1.0) // DeskKeep #1E2022
                } else {
                    Rgba::hex(0x0C0E10, 118.0 / 255.0)
                },
                border: if solid {
                    Rgba::hex(0x2E3238, 1.0) // DeskKeep #2E3238
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 38.0 / 255.0 } else { 28.0 / 255.0 })
                },
                hairline: if solid {
                    Rgba::hex(0x2A2E34, 1.0)
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 30.0 / 255.0 } else { 22.0 / 255.0 })
                },
                accent: Rgba::hex(0x6E95B8, 1.0),    // DeskKeep #6E95B8
                accent_hi: Rgba::hex(0xA3CBF0, 1.0), // DeskKeep #A3CBF0
                accent_fill: Rgba::hex(0x6E95B8, 1.0),
                on_accent: Rgba::hex(0x0E1822, 1.0),
                text: Rgba::hex(0xE2E2E5, 1.0),       // DeskKeep #E2E2E5
                text_muted: Rgba::hex(0xA6ACB3, 1.0), // DeskKeep #A6ACB3
                text_faint: Rgba::hex(0x848A92, 1.0), // DeskKeep #848A92
                green: Rgba::hex(0x5FB878, 1.0),      // DeskKeep #5FB878
                amber: Rgba::hex(0xE5AD39, 1.0),
                red: Rgba::hex(0xEE6265, 1.0),
                popup_bg: Rgba::hex(0x1D2024, 0.98),
            }
        } else {
            Self {
                dark: false,
                material: app.material,
                window_bg: if solid {
                    Rgba::hex(0xF9F9FC, 1.0) // DeskKeep Solid Light (#F9F9FC)
                } else if acrylic {
                    Rgba::hex(0xF9F9FC, tint_a) // DeskKeep Acrylic Light (#F9F9FC @ tint_opacity%)
                } else {
                    // Pure transparent alpha=0 so native Windows 11 Light Mica shines unsmothered
                    Rgba::hex(0xF9F9FC, 0.0)
                },
                header_bg: if solid {
                    Rgba::hex(0xFFFFFF, 1.0)
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 0.24 } else { 0.28 })
                },
                surface: if solid {
                    Rgba::hex(0xFFFFFF, 1.0)
                } else {
                    Rgba::hex(0xFFFFFF, if acrylic { 0.34 } else { 0.42 })
                },
                control: if solid {
                    Rgba::hex(0xEEEDF0, 1.0) // DeskKeep #EEEDF0
                } else if acrylic {
                    Rgba::hex(0xFFFFFF, 86.0 / 255.0)
                } else {
                    Rgba::hex(0x000000, 12.0 / 255.0)
                },
                control_hover: if solid {
                    Rgba::hex(0xE8E8EB, 1.0) // DeskKeep #E8E8EB
                } else if acrylic {
                    Rgba::hex(0xFFFFFF, 132.0 / 255.0)
                } else {
                    Rgba::hex(0x000000, 22.0 / 255.0)
                },
                control_active: Rgba::hex(0x3A6282, 36.0 / 255.0), // DeskKeep #3A6282
                input_bg: if solid {
                    Rgba::hex(0xFFFFFF, 1.0)
                } else {
                    Rgba::hex(0xFFFFFF, 150.0 / 255.0)
                },
                border: if solid {
                    Rgba::hex(0xC2C7CE, 1.0) // DeskKeep #C2C7CE
                } else {
                    Rgba::hex(0x000000, if acrylic { 38.0 / 255.0 } else { 28.0 / 255.0 })
                },
                hairline: if solid {
                    Rgba::hex(0xD2D7DE, 1.0)
                } else {
                    Rgba::hex(0x000000, if acrylic { 30.0 / 255.0 } else { 22.0 / 255.0 })
                },
                accent: Rgba::hex(0x3A6282, 1.0),    // DeskKeep #3A6282
                accent_hi: Rgba::hex(0x2B5373, 1.0),
                accent_fill: Rgba::hex(0x3A6282, 1.0),
                on_accent: Rgba::hex(0xFFFFFF, 1.0),
                text: Rgba::hex(0x1A1C1E, 1.0),       // DeskKeep #1A1C1E
                text_muted: Rgba::hex(0x42474D, 1.0), // DeskKeep #42474D
                text_faint: Rgba::hex(0x5C626A, 1.0), // DeskKeep #5C626A
                green: Rgba::hex(0x2E884C, 1.0),      // DeskKeep #2E884C
                amber: Rgba::hex(0xB87D14, 1.0),
                red: Rgba::hex(0xBA1A1A, 1.0),        // DeskKeep #BA1A1A
                popup_bg: Rgba::hex(0xFFFFFF, 0.99),
            }
        }
    }

    pub fn health(&self, pct: u8) -> Rgba {
        match pct {
            61.. => self.green,
            21.. => self.amber,
            _ => self.red,
        }
    }

    pub fn usage(&self, pct: u8) -> Rgba {
        match pct {
            85.. => self.red,
            65.. => self.amber,
            _ => self.accent_hi,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextStyle {
    Title,
    Section,
    RowTitle,
    RowSub,
    Control,
    ControlBold,
    Small,
    Mono,
    MonoBold,
    MonoSmall,
    KpiValue,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BtnVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

struct D2dShared {
    _factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    formats: HashMap<(TextStyle, u8), IDWriteTextFormat>,
}

thread_local! {
    static D2D_SHARED: RefCell<Option<D2dShared>> = const { RefCell::new(None) };
}

/// Release cached thread-local Direct2D/DirectWrite COM interfaces prior to thread/process exit.
pub fn shutdown_d2d() {
    D2D_SHARED.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            *g = None;
        }
    });
}

fn ensure_d2d_shared() -> bool {
    D2D_SHARED.with(|cell| {
        if cell.borrow().is_some() {
            return true;
        }
        unsafe {
            let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                None,
            ) else {
                return false;
            };
            let Ok(dw_unk) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else {
                return false;
            };
            let Ok(dwrite) = Ok::<_, ()>(dw_unk) else {
                return false;
            };
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let Ok(rt) = factory.CreateDCRenderTarget(&props) else {
                return false;
            };
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            *cell.borrow_mut() = Some(D2dShared {
                _factory: factory,
                dwrite,
                rt,
                formats: HashMap::new(),
            });
            true
        }
    })
}

fn format_spec(style: TextStyle) -> (&'static str, DWRITE_FONT_WEIGHT, f32) {
    match style {
        TextStyle::Title => ("Segoe UI Variable Display", DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.5),
        TextStyle::Section => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0),
        TextStyle::RowTitle => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_MEDIUM, 13.0),
        TextStyle::RowSub => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, 11.5),
        TextStyle::Control => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, 12.0),
        TextStyle::ControlBold => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0),
        TextStyle::Small => ("Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, 11.0),
        TextStyle::Mono => ("Consolas", DWRITE_FONT_WEIGHT_NORMAL, 12.0),
        TextStyle::MonoBold => ("Consolas", DWRITE_FONT_WEIGHT_BOLD, 12.0),
        TextStyle::MonoSmall => ("Consolas", DWRITE_FONT_WEIGHT_NORMAL, 11.0),
        TextStyle::KpiValue => ("Consolas", DWRITE_FONT_WEIGHT_BOLD, 17.0),
    }
}

fn align_code(align: TextAlign) -> u8 {
    match align {
        TextAlign::Left => 0,
        TextAlign::Center => 1,
        TextAlign::Right => 2,
    }
}

fn dwrite_align(align: TextAlign) -> DWRITE_TEXT_ALIGNMENT {
    match align {
        TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
        TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
        TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
    }
}

/// Immediate-mode Direct2D painter bound to a `LayeredSurface` for one frame.
pub struct D2dPainter {
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    dpi: f32,
}

impl D2dPainter {
    pub fn with_surface<F: FnOnce(&mut D2dPainter)>(
        surf: &mut LayeredSurface,
        dpi: i32,
        clear: Rgba,
        draw: F,
    ) -> bool {
        if !ensure_d2d_shared() {
            return false;
        }
        let dpi_f = (dpi.max(96)) as f32;
        let rect = RECT {
            left: 0,
            top: 0,
            right: surf.width,
            bottom: surf.height,
        };
        let rt_opt = D2D_SHARED.with(|c| c.borrow().as_ref().map(|s| s.rt.clone()));
        let Some(rt) = rt_opt else {
            return false;
        };
        unsafe {
            if rt.BindDC(surf.hdc(), &rect).is_err() {
                return false;
            }
            rt.SetDpi(dpi_f, dpi_f);
            let Ok(brush) = rt.CreateSolidColorBrush(&clear.d2d(), None) else {
                return false;
            };
            rt.BeginDraw();
            rt.Clear(Some(&clear.d2d()));
            let mut painter = D2dPainter {
                rt: rt.clone(),
                brush,
                dpi: dpi_f,
            };
            draw(&mut painter);
            let _ = rt.EndDraw(None, None);
        }
        true
    }

    pub fn dpi_scale(&self) -> f32 {
        self.dpi / 96.0
    }

    fn set_color(&self, color: Rgba) {
        unsafe {
            self.brush.SetColor(&color.d2d());
        }
    }

    pub fn fill_rect(&self, rect: RectF, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color.a <= 0.001 {
            return;
        }
        self.set_color(color);
        unsafe {
            self.rt.FillRectangle(&rect.d2d(), &self.brush);
        }
    }

    pub fn fill_rounded(&self, rect: RectF, radius: f32, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color.a <= 0.001 {
            return;
        }
        let r = radius.clamp(0.0, rect.w.min(rect.h) * 0.5);
        self.set_color(color);
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    pub fn stroke_rounded(&self, rect: RectF, radius: f32, width: f32, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color.a <= 0.001 {
            return;
        }
        let half = width * 0.5;
        let r = radius.clamp(0.0, rect.w.min(rect.h) * 0.5);
        self.set_color(color);
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.inset(half, half).d2d(),
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Rgba) {
        if color.a <= 0.001 {
            return;
        }
        self.set_color(color);
        unsafe {
            self.rt.DrawLine(
                Vector2 { X: x1, Y: y1 },
                Vector2 { X: x2, Y: y2 },
                &self.brush,
                width,
                None,
            );
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: Rgba) {
        if r <= 0.0 || color.a <= 0.001 {
            return;
        }
        self.set_color(color);
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.FillEllipse(&e, &self.brush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, width: f32, color: Rgba) {
        if r <= 0.0 || color.a <= 0.001 {
            return;
        }
        self.set_color(color);
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.DrawEllipse(&e, &self.brush, width, None);
        }
    }

    pub fn push_clip(&self, rect: RectF) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    pub fn draw_text(
        &self,
        text: &str,
        rect: RectF,
        style: TextStyle,
        align: TextAlign,
        color: Rgba,
    ) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 || color.a <= 0.001 {
            return;
        }
        let fmt = D2D_SHARED.with(|c| {
            let mut guard = c.borrow_mut();
            let shared = guard.as_mut()?;
            let key = (style, align_code(align));
            if let Some(existing) = shared.formats.get(&key) {
                return Some(existing.clone());
            }
            let (family, weight, size) = format_spec(style);
            let fam_w = to_wide_null(family);
            let loc_w = to_wide_null("en-us");
            unsafe {
                let tf = shared
                    .dwrite
                    .CreateTextFormat(
                        PCWSTR(fam_w.as_ptr()),
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        PCWSTR(loc_w.as_ptr()),
                    )
                    .ok()?;
                let _ = tf.SetTextAlignment(dwrite_align(align));
                let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = tf.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(ellipsis) = shared.dwrite.CreateEllipsisTrimmingSign(&tf) {
                    let _ = tf.SetTrimming(&trim, &ellipsis);
                }
                shared.formats.insert(key, tf.clone());
                Some(tf)
            }
        });
        let Some(tf) = fmt else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        self.set_color(color);
        unsafe {
            self.rt.DrawText(
                &wide,
                &tf,
                &rect.d2d(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_text_top(
        &self,
        text: &str,
        rect: RectF,
        size: f32,
        bold: bool,
        mono: bool,
        align: TextAlign,
        color: Rgba,
    ) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let dwrite = D2D_SHARED.with(|c| c.borrow().as_ref().map(|s| s.dwrite.clone()));
        let Some(dw) = dwrite else {
            return;
        };
        let family = if mono {
            "Consolas"
        } else {
            "Segoe UI Variable Text"
        };
        let fam_w = to_wide_null(family);
        let loc_w = to_wide_null("en-us");
        let weight = if bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        unsafe {
            let Ok(tf) = dw.CreateTextFormat(
                PCWSTR(fam_w.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(loc_w.as_ptr()),
            ) else {
                return;
            };
            let _ = tf.SetTextAlignment(dwrite_align(align));
            let _ = tf.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            let _ = tf.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let wide: Vec<u16> = text.encode_utf16().collect();
            self.set_color(color);
            self.rt.DrawText(
                &wide,
                &tf,
                &rect.d2d(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Blits a premultiplied BGRA sprite (such as a rasterized SVG icon from `tm_engine::icons::raster`).
    pub fn draw_premul_bgra(&self, pixels: &[u8], w: u32, h: u32, dst: RectF) {
        if w == 0 || h == 0 || pixels.len() < (w as usize) * (h as usize) * 4 {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            let Ok(bmp): Result<ID2D1Bitmap, _> = self.rt.CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                Some(pixels.as_ptr().cast()),
                w * 4,
                &props,
            ) else {
                return;
            };
            self.rt.DrawBitmap(
                &bmp,
                Some(&dst.d2d()),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn draw_icon(&self, name: &str, dark: bool, dst: RectF) {
        let px = ((dst.w.max(dst.h) * self.dpi_scale()).ceil() as u32).clamp(12, 48);
        if let Some(pixels) = tm_engine::icons::raster(name, dark, px) {
            self.draw_premul_bgra(&pixels, px, px, dst);
        }
    }

    /// Draws a crisp vector checkmark inside `rect`.
    pub fn draw_checkmark(&self, rect: RectF, color: Rgba) {
        let x0 = rect.x + rect.w * 0.22;
        let y0 = rect.y + rect.h * 0.52;
        let x1 = rect.x + rect.w * 0.43;
        let y1 = rect.y + rect.h * 0.74;
        let x2 = rect.x + rect.w * 0.80;
        let y2 = rect.y + rect.h * 0.28;
        self.line(x0, y0, x1, y1, 1.75, color);
        self.line(x1, y1, x2, y2, 1.75, color);
    }

    /// Draws a subtle chevron down (`v`), up (`^`), left (`<`), or right (`>`).
    pub fn draw_chevron(&self, cx: f32, cy: f32, r: f32, dir: u8, color: Rgba) {
        match dir {
            0 => {
                // down
                self.line(cx - r, cy - r * 0.45, cx, cy + r * 0.45, 1.4, color);
                self.line(cx, cy + r * 0.45, cx + r, cy - r * 0.45, 1.4, color);
            }
            1 => {
                // up
                self.line(cx - r, cy + r * 0.45, cx, cy - r * 0.45, 1.4, color);
                self.line(cx, cy - r * 0.45, cx + r, cy + r * 0.45, 1.4, color);
            }
            2 => {
                // left
                self.line(cx + r * 0.45, cy - r, cx - r * 0.45, cy, 1.4, color);
                self.line(cx - r * 0.45, cy, cx + r * 0.45, cy + r, 1.4, color);
            }
            _ => {
                // right
                self.line(cx - r * 0.45, cy - r, cx + r * 0.45, cy, 1.4, color);
                self.line(cx + r * 0.45, cy, cx - r * 0.45, cy + r, 1.4, color);
            }
        }
    }

    /// Draws a rounded capsule progress bar.
    pub fn draw_pill_bar(&self, rect: RectF, fraction: f32, track: Rgba, fill: Rgba) {
        let r = rect.h * 0.5;
        self.fill_rounded(rect, r, track);
        let frac = fraction.clamp(0.0, 1.0);
        if frac > 0.001 {
            let fw = (rect.w * frac).max(rect.h).min(rect.w);
            self.fill_rounded(RectF::new(rect.x, rect.y, fw, rect.h), r, fill);
        }
    }
}

/// Copies a rendered `LayeredSurface` directly to a window paint `HDC` (preserving per-pixel alpha for DWM glass).
pub fn blit_surface_to_hdc(surf: &LayeredSurface, dst_hdc: HDC) {
    unsafe {
        let _ = BitBlt(
            dst_hdc,
            0,
            0,
            surf.width,
            surf.height,
            Some(surf.hdc()),
            0,
            0,
            SRCCOPY,
        );
    }
}

/// Interactive state shared by any Fluent custom-painted window.
#[derive(Clone, Debug, Default)]
pub struct UiState {
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub mouse_down: bool,
    pub active_slider: Option<u32>,
    pub focused_input: Option<u32>,
    pub open_dropdown: Option<DropdownState>,
    pub scroll_y: f32,
    pub max_scroll: f32,
    pub sidebar_scroll_y: f32,
}

#[derive(Clone, Debug)]
pub struct DropdownState {
    pub id: u32,
    pub anchor: RectF,
    pub items: Vec<String>,
    pub selected: usize,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct FrameInput {
    pub clicked: bool,
    pub pressed: bool,
    pub double_clicked: bool,
}

#[derive(Clone, Debug)]
pub struct DropdownOverlay {
    pub id: u32,
    pub rect: RectF,
    pub items: Vec<String>,
    pub selected: usize,
}

/// High-level immediate-mode Fluent widget builder layered over `D2dPainter`.
pub struct FluentUi<'a> {
    pub p: &'a D2dPainter,
    pub pal: &'a FluentPalette,
    pub ui: &'a mut UiState,
    pub input: FrameInput,
    pub clip_rect: Option<RectF>,
    pub dropdown_consumed_click: bool,
    pub dropdown_picked: Option<(u32, usize)>,
}

impl<'a> FluentUi<'a> {
    pub fn new(
        p: &'a D2dPainter,
        pal: &'a FluentPalette,
        ui: &'a mut UiState,
        input: FrameInput,
    ) -> Self {
        Self {
            p,
            pal,
            ui,
            input,
            clip_rect: None,
            dropdown_consumed_click: false,
            dropdown_picked: None,
        }
    }

    pub fn hovered(&self, rect: RectF) -> bool {
        if self.ui.open_dropdown.is_some() {
            return false;
        }
        if let Some(clip) = self.clip_rect
            && !clip.contains(self.ui.mouse_x, self.ui.mouse_y)
        {
            return false;
        }
        rect.contains(self.ui.mouse_x, self.ui.mouse_y)
    }

    pub fn clicked_in(&self, rect: RectF) -> bool {
        !self.dropdown_consumed_click && self.input.clicked && self.hovered(rect)
    }

    pub fn divider(&self, x: f32, y: f32, w: f32) {
        self.p.line(x, y, x + w, y, 1.0, self.pal.hairline);
    }

    /// Standard two-column setting row header (left title + subtitle), returning row bottom Y.
    pub fn row_label(&self, x: f32, y: f32, max_w: f32, title: &str, subtitle: &str) {
        if subtitle.is_empty() {
            self.p.draw_text(
                title,
                RectF::new(x, y, max_w, 28.0),
                TextStyle::RowTitle,
                TextAlign::Left,
                self.pal.text,
            );
        } else {
            self.p.draw_text(
                title,
                RectF::new(x, y, max_w, 18.0),
                TextStyle::RowTitle,
                TextAlign::Left,
                self.pal.text,
            );
            self.p.draw_text(
                subtitle,
                RectF::new(x, y + 18.0, max_w, 16.0),
                TextStyle::RowSub,
                TextAlign::Left,
                self.pal.text_muted,
            );
        }
    }

    /// DeskKeep-inspired segmented pill selector. Returns `Some(new_idx)` when clicked.
    pub fn segmented(&mut self, rect: RectF, options: &[&str], active: usize) -> Option<usize> {
        if options.is_empty() {
            return None;
        }
        self.p.fill_rounded(rect, 6.0, self.pal.control);
        self.p.stroke_rounded(rect, 6.0, 1.0, self.pal.border);
        let pad = 2.0;
        let inner_w = (rect.w - pad * 2.0).max(1.0);
        let seg_w = inner_w / options.len() as f32;
        let mut changed = None;
        for (i, label) in options.iter().enumerate() {
            let sr = RectF::new(
                rect.x + pad + i as f32 * seg_w,
                rect.y + pad,
                seg_w,
                (rect.h - pad * 2.0).max(1.0),
            );
            let is_active = i == active;
            let hov = self.hovered(sr);
            if is_active {
                self.p.fill_rounded(sr, 4.5, self.pal.control_active);
                self.p.stroke_rounded(sr, 4.5, 1.0, self.pal.accent_hi);
            } else if hov {
                self.p.fill_rounded(sr, 4.5, self.pal.control_hover);
            }
            self.p.draw_text(
                label,
                sr,
                if is_active {
                    TextStyle::ControlBold
                } else {
                    TextStyle::Control
                },
                TextAlign::Center,
                if is_active {
                    self.pal.text
                } else {
                    self.pal.text_muted
                },
            );
            if self.clicked_in(sr) && !is_active {
                changed = Some(i);
            }
        }
        changed
    }

    /// Sleek Windows 11 pill toggle switch (`38×20`). Returns `true` if toggled.
    pub fn toggle(&mut self, x: f32, y: f32, checked: bool) -> bool {
        let rect = RectF::new(x, y, 38.0, 20.0);
        let hov = self.hovered(rect);
        let track = if checked {
            if hov {
                self.pal.accent_hi
            } else {
                self.pal.accent_fill
            }
        } else if hov {
            self.pal.control_hover
        } else {
            self.pal.control
        };
        self.p.fill_rounded(rect, 10.0, track);
        self.p.stroke_rounded(
            rect,
            10.0,
            1.0,
            if checked {
                self.pal.accent_hi.with_alpha(0.6)
            } else {
                self.pal.border
            },
        );
        let knob_r = 6.5;
        let knob_cx = if checked {
            rect.right() - 10.0
        } else {
            rect.x + 10.0
        };
        let knob_col = if checked {
            self.pal.on_accent
        } else if self.pal.dark {
            Rgba::hex(0xD0D5DD, 1.0)
        } else {
            Rgba::hex(0x525A65, 1.0)
        };
        self.p.fill_circle(knob_cx, rect.y + 10.0, knob_r, knob_col);
        self.clicked_in(rect)
    }

    /// Compact inline labeled toggle switch (label on left, pill switch on right).
    pub fn inline_toggle(&mut self, rect: RectF, label: &str, checked: bool) -> bool {
        let hov = self.hovered(rect);
        if hov {
            self.p.fill_rounded(rect, 5.0, self.pal.control_hover);
        }
        self.p.draw_text(
            label,
            RectF::new(rect.x + 6.0, rect.y, (rect.w - 50.0).max(0.0), rect.h),
            TextStyle::Control,
            TextAlign::Left,
            if checked {
                self.pal.text
            } else {
                self.pal.text_muted
            },
        );
        let ty = rect.y + (rect.h - 20.0) * 0.5;
        let tx = rect.right() - 42.0;
        let _ = self.toggle(tx, ty, checked);
        self.clicked_in(rect)
    }

    /// Clean toggleable filter/selection chip (used for drives, provider buckets, hardware probes).
    pub fn chip(&mut self, rect: RectF, label: &str, active: bool) -> bool {
        let hov = self.hovered(rect);
        let bg = if active {
            self.pal.control_active
        } else if hov {
            self.pal.control_hover
        } else {
            self.pal.control
        };
        self.p.fill_rounded(rect, 6.0, bg);
        self.p.stroke_rounded(
            rect,
            6.0,
            1.0,
            if active {
                self.pal.accent_hi
            } else {
                self.pal.border
            },
        );
        self.p.draw_text(
            label,
            rect.inset(6.0, 0.0),
            if active {
                TextStyle::ControlBold
            } else {
                TextStyle::Control
            },
            TextAlign::Center,
            if active {
                self.pal.text
            } else {
                self.pal.text_muted
            },
        );
        self.clicked_in(rect)
    }

    /// Draws a calm section group title above a card container (no section numbers or eyebrow noise).
    pub fn section_heading(&self, x: f32, y: f32, w: f32, title: &str, hint: &str) -> f32 {
        self.p.draw_text(
            title,
            RectF::new(x + 2.0, y, w * 0.55, 20.0),
            TextStyle::Section,
            TextAlign::Left,
            self.pal.text,
        );
        if !hint.is_empty() {
            self.p.draw_text(
                hint,
                RectF::new(x + w * 0.45, y, w * 0.55 - 2.0, 20.0),
                TextStyle::Small,
                TextAlign::Right,
                self.pal.text_muted,
            );
        }
        y + 24.0
    }

    /// Draws a subtle grouped section card backdrop with crisp hairline border.
    pub fn section_card(&self, rect: RectF) {
        self.p.fill_rounded(rect, 8.0, self.pal.surface);
        self.p.stroke_rounded(rect, 8.0, 1.0, self.pal.border);
    }

    /// Continuous slider with circular thumb and right-aligned tabular readout.
    pub fn slider(
        &mut self,
        id: u32,
        rect: RectF,
        value: f32,
        min: f32,
        max: f32,
        readout: &str,
    ) -> Option<f32> {
        let readout_w = 46.0;
        let track_r = RectF::new(rect.x + 7.0, rect.y + rect.h * 0.5 - 2.0, (rect.w - readout_w - 18.0).max(20.0), 4.0);
        let hit_r = RectF::new(rect.x, rect.y, rect.w - readout_w, rect.h);

        let mut next = None;
        let dragging = self.ui.active_slider == Some(id);
        if !self.dropdown_consumed_click && self.input.pressed && self.hovered(hit_r) {
            self.ui.active_slider = Some(id);
        }
        if self.ui.active_slider == Some(id) {
            if self.ui.mouse_down || self.input.pressed {
                let frac = ((self.ui.mouse_x - track_r.x) / track_r.w).clamp(0.0, 1.0);
                let v = min + frac * (max - min);
                if (v - value).abs() > 0.001 {
                    next = Some(v);
                }
            } else {
                self.ui.active_slider = None;
            }
        }

        let cur = next.unwrap_or(value);
        let frac = ((cur - min) / (max - min).max(0.0001)).clamp(0.0, 1.0);
        self.p.fill_rounded(track_r, 2.0, self.pal.border);
        let fill_w = (track_r.w * frac).max(0.0);
        if fill_w > 0.5 {
            self.p.fill_rounded(
                RectF::new(track_r.x, track_r.y, fill_w, track_r.h),
                2.0,
                self.pal.accent_hi,
            );
        }
        let thumb_cx = track_r.x + fill_w;
        let thumb_cy = rect.y + rect.h * 0.5;
        let hov = self.hovered(hit_r) || dragging;
        self.p.fill_circle(
            thumb_cx,
            thumb_cy,
            if hov { 7.5 } else { 6.5 },
            if self.pal.dark {
                Rgba::hex(0xE8EEF5, 1.0)
            } else {
                Rgba::hex(0xFFFFFF, 1.0)
            },
        );
        self.p
            .stroke_circle(thumb_cx, thumb_cy, if hov { 7.5 } else { 6.5 }, 1.5, self.pal.accent);
        self.p.draw_text(
            readout,
            RectF::new(rect.right() - readout_w, rect.y, readout_w, rect.h),
            TextStyle::Mono,
            TextAlign::Right,
            self.pal.text,
        );
        next
    }

    /// Modern rounded button (`Primary`, `Secondary`, `Ghost`, `Danger`).
    pub fn button(&mut self, rect: RectF, label: &str, variant: BtnVariant) -> bool {
        let hov = self.hovered(rect);
        let (bg, border, fg, style) = match variant {
            BtnVariant::Primary => (
                if hov {
                    self.pal.accent_hi
                } else {
                    self.pal.accent_fill
                },
                self.pal.accent_hi.with_alpha(0.5),
                self.pal.on_accent,
                TextStyle::ControlBold,
            ),
            BtnVariant::Secondary => (
                if hov {
                    self.pal.control_hover
                } else {
                    self.pal.control
                },
                self.pal.border,
                self.pal.text,
                TextStyle::Control,
            ),
            BtnVariant::Ghost => (
                if hov {
                    self.pal.control_hover
                } else {
                    Rgba::hex(0, 0.0)
                },
                Rgba::hex(0, 0.0),
                if hov {
                    self.pal.text
                } else {
                    self.pal.text_muted
                },
                TextStyle::Control,
            ),
            BtnVariant::Danger => (
                if hov {
                    self.pal.red.with_alpha(0.28)
                } else {
                    self.pal.red.with_alpha(0.16)
                },
                self.pal.red.with_alpha(0.5),
                self.pal.red,
                TextStyle::ControlBold,
            ),
        };
        if bg.a > 0.001 {
            self.p.fill_rounded(rect, 6.0, bg);
        }
        if border.a > 0.001 {
            self.p.stroke_rounded(rect, 6.0, 1.0, border);
        }
        self.p
            .draw_text(label, rect.inset(6.0, 0.0), style, TextAlign::Center, fg);
        self.clicked_in(rect)
    }

    /// Compact `[ − | value | + ]` numeric stepper.
    pub fn stepper(
        &mut self,
        rect: RectF,
        value: i32,
        step: i32,
        min: i32,
        max: i32,
        suffix: &str,
    ) -> Option<i32> {
        self.p.fill_rounded(rect, 6.0, self.pal.control);
        self.p.stroke_rounded(rect, 6.0, 1.0, self.pal.border);
        let bw = 26.0;
        let minus = RectF::new(rect.x, rect.y, bw, rect.h);
        let plus = RectF::new(rect.right() - bw, rect.y, bw, rect.h);
        if self.hovered(minus) {
            self.p
                .fill_rounded(minus.inset(2.0, 2.0), 4.0, self.pal.control_hover);
        }
        if self.hovered(plus) {
            self.p
                .fill_rounded(plus.inset(2.0, 2.0), 4.0, self.pal.control_hover);
        }
        self.p.draw_text(
            "−",
            minus,
            TextStyle::ControlBold,
            TextAlign::Center,
            self.pal.text_muted,
        );
        self.p.draw_text(
            "+",
            plus,
            TextStyle::ControlBold,
            TextAlign::Center,
            self.pal.text_muted,
        );
        let mid = RectF::new(rect.x + bw, rect.y, (rect.w - bw * 2.0).max(0.0), rect.h);
        let label = if suffix.is_empty() {
            value.to_string()
        } else {
            format!("{value} {suffix}")
        };
        self.p
            .draw_text(&label, mid, TextStyle::Mono, TextAlign::Center, self.pal.text);
        if self.clicked_in(minus) {
            return Some((value - step).clamp(min, max));
        }
        if self.clicked_in(plus) {
            return Some((value + step).clamp(min, max));
        }
        None
    }

    /// Rounded inline text input with focus border and caret.
    pub fn text_input(&mut self, id: u32, rect: RectF, text: &str, placeholder: &str) {
        let focused = self.ui.focused_input == Some(id);
        let hov = self.hovered(rect);
        self.p.fill_rounded(rect, 6.0, self.pal.input_bg);
        self.p.stroke_rounded(
            rect,
            6.0,
            if focused { 1.4 } else { 1.0 },
            if focused {
                self.pal.accent_hi
            } else if hov {
                self.pal.accent.with_alpha(0.6)
            } else {
                self.pal.border
            },
        );
        let inner = rect.inset(8.0, 0.0);
        if text.is_empty() && !focused {
            self.p.draw_text(
                placeholder,
                inner,
                TextStyle::RowSub,
                TextAlign::Left,
                self.pal.text_faint,
            );
        } else {
            let shown = if focused {
                format!("{text}|")
            } else {
                text.to_string()
            };
            self.p.draw_text(
                &shown,
                inner,
                TextStyle::Mono,
                TextAlign::Left,
                self.pal.text,
            );
        }
        if self.clicked_in(rect) {
            self.ui.focused_input = Some(id);
        }
    }

    /// Themed dropdown trigger button. Returns `Some(new_index)` when user picks an option from its overlay.
    pub fn dropdown(
        &mut self,
        id: u32,
        rect: RectF,
        items: &[String],
        selected: usize,
    ) -> Option<usize> {
        let is_open = self
            .ui
            .open_dropdown
            .as_ref()
            .is_some_and(|d| d.id == id);
        let hov = self.hovered(rect);
        self.p.fill_rounded(
            rect,
            6.0,
            if is_open {
                self.pal.control_active
            } else if hov {
                self.pal.control_hover
            } else {
                self.pal.control
            },
        );
        self.p.stroke_rounded(
            rect,
            6.0,
            1.0,
            if is_open {
                self.pal.accent_hi
            } else {
                self.pal.border
            },
        );
        let current = items.get(selected).map(String::as_str).unwrap_or("");
        self.p.draw_text(
            current,
            RectF::new(rect.x + 10.0, rect.y, (rect.w - 28.0).max(0.0), rect.h),
            TextStyle::Control,
            TextAlign::Left,
            self.pal.text,
        );
        self.p.draw_chevron(
            rect.right() - 13.0,
            rect.y + rect.h * 0.5,
            3.5,
            if is_open { 1 } else { 0 },
            self.pal.text_muted,
        );
        if self.clicked_in(rect) {
            self.ui.focused_input = None;
            self.ui.open_dropdown = Some(DropdownState {
                id,
                anchor: rect,
                items: items.to_vec(),
                selected,
            });
        }
        if let Some((picked_id, idx)) = self.dropdown_picked
            && picked_id == id
        {
            self.dropdown_picked = None;
            return Some(idx);
        }
        None
    }

    /// Processes clicks on an active dropdown overlay BEFORE rendering page widgets so it captures clicks cleanly.
    pub fn process_dropdown_hit(&mut self, win_h: f32) {
        let Some(dd) = self.ui.open_dropdown.clone() else {
            return;
        };
        if !self.input.clicked {
            return;
        }
        let menu_rect = dropdown_menu_rect(&dd, win_h);
        if menu_rect.contains(self.ui.mouse_x, self.ui.mouse_y) {
            let item_h = 26.0;
            let rel_y = (self.ui.mouse_y - menu_rect.y - 4.0).max(0.0);
            let idx = (rel_y / item_h) as usize;
            if idx < dd.items.len() {
                self.dropdown_picked = Some((dd.id, idx));
            }
        }
        self.ui.open_dropdown = None;
        self.dropdown_consumed_click = true;
    }

    /// Paints the active dropdown overlay ON TOP of all other controls.
    pub fn render_dropdown_overlay(&self, win_h: f32) {
        let Some(dd) = self.ui.open_dropdown.as_ref() else {
            return;
        };
        let rect = dropdown_menu_rect(dd, win_h);
        // Subtle ambient shadow
        self.p.fill_rounded(
            RectF::new(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h),
            7.0,
            Rgba::hex(0x000000, if self.pal.dark { 0.42 } else { 0.16 }),
        );
        self.p.fill_rounded(rect, 7.0, self.pal.popup_bg);
        self.p.stroke_rounded(rect, 7.0, 1.0, self.pal.border);
        let item_h = 26.0;
        let max_items = ((rect.h - 8.0) / item_h).floor().max(1.0) as usize;
        for (i, label) in dd.items.iter().take(max_items).enumerate() {
            let ir = RectF::new(rect.x + 4.0, rect.y + 4.0 + i as f32 * item_h, rect.w - 8.0, item_h);
            let hov = ir.contains(self.ui.mouse_x, self.ui.mouse_y);
            let is_sel = i == dd.selected;
            if hov {
                self.p.fill_rounded(ir, 4.5, self.pal.control_hover);
            } else if is_sel {
                self.p.fill_rounded(ir, 4.5, self.pal.control_active);
            }
            self.p.draw_text(
                label,
                RectF::new(ir.x + 8.0, ir.y, (ir.w - 26.0).max(0.0), ir.h),
                if is_sel {
                    TextStyle::ControlBold
                } else {
                    TextStyle::Control
                },
                TextAlign::Left,
                self.pal.text,
            );
            if is_sel {
                self.p.draw_checkmark(
                    RectF::new(ir.right() - 18.0, ir.y + 6.0, 12.0, 12.0),
                    self.pal.accent_hi,
                );
            }
        }
    }

    /// Rounded color swatch button.
    pub fn color_swatch(&mut self, rect: RectF, color: ColorRef) -> bool {
        let hov = self.hovered(rect);
        self.p
            .fill_rounded(rect, 5.0, Rgba::from_colorref(color, 1.0));
        self.p.stroke_rounded(
            rect,
            5.0,
            if hov { 1.6 } else { 1.0 },
            if hov {
                self.pal.accent_hi
            } else {
                self.pal.border
            },
        );
        self.clicked_in(rect)
    }

    /// Thin overlay scrollbar indicator when `max_scroll > 0`.
    pub fn draw_scrollbar(&self, viewport: RectF, content_h: f32, scroll_y: f32) {
        if content_h <= viewport.h + 1.0 {
            return;
        }
        let bar_w = 4.0;
        let track_h = viewport.h - 12.0;
        let thumb_h = ((viewport.h / content_h) * track_h).clamp(24.0, track_h);
        let max_s = (content_h - viewport.h).max(1.0);
        let frac = (scroll_y / max_s).clamp(0.0, 1.0);
        let ty = viewport.y + 6.0 + frac * (track_h - thumb_h);
        self.p.fill_rounded(
            RectF::new(viewport.right() - bar_w - 3.0, ty, bar_w, thumb_h),
            2.0,
            self.pal.text_muted.with_alpha(0.38),
        );
    }
}

fn dropdown_menu_rect(dd: &DropdownState, win_h: f32) -> RectF {
    let item_h = 26.0;
    let visible = dd.items.len().clamp(1, 9);
    let h = visible as f32 * item_h + 8.0;
    let below_y = dd.anchor.bottom() + 4.0;
    let y = if below_y + h <= win_h - 8.0 {
        below_y
    } else {
        (dd.anchor.y - h - 4.0).max(8.0)
    };
    RectF::new(dd.anchor.x, y, dd.anchor.w.max(160.0), h)
}

/// Applies keyboard `WM_CHAR` / backspace / paste to an active text buffer.
pub fn handle_text_char(buf: &mut String, ch: u32, numeric_only: bool) -> bool {
    match ch {
        8 => {
            // Backspace
            buf.pop();
            true
        }
        22 => {
            // Ctrl+V paste
            if let Some(clip) = read_clipboard_text() {
                for c in clip.chars() {
                    if c.is_control() {
                        continue;
                    }
                    if numeric_only && !c.is_ascii_digit() {
                        continue;
                    }
                    buf.push(c);
                }
                return true;
            }
            false
        }
        32..=0x10FFFF => {
            if let Some(c) = char::from_u32(ch) {
                if numeric_only && !c.is_ascii_digit() {
                    return false;
                }
                buf.push(c);
                return true;
            }
            false
        }
        _ => false,
    }
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    const CF_UNICODETEXT: u32 = 13;
    let wide = to_wide_null(text);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr().cast::<u8>(), ptr.cast::<u8>(), bytes);
            let _ = GlobalUnlock(hmem);
            let _ = SetClipboardData(CF_UNICODETEXT, Some(windows::Win32::Foundation::HANDLE(hmem.0)));
        }
        let _ = CloseClipboard();
        true
    }
}

pub fn read_clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let res = (|| {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = windows::Win32::Foundation::HGLOBAL(h.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d2d_renders_dark_and_light_fluent_widgets_offscreen() {
        for (dark, mat) in [
            (true, WindowMaterial::Plain),
            (true, WindowMaterial::Acrylic),
            (false, WindowMaterial::Plain),
            (false, WindowMaterial::Mica),
        ] {
            let app = AppearanceConfig {
                material: mat,
                tint_opacity: 60,
                ..AppearanceConfig::default()
            };
            let pal = FluentPalette::resolve(dark, &app);
            let mut surf = LayeredSurface::new(320, 120).expect("surface");
            let mut ui = UiState::default();
            let ok = D2dPainter::with_surface(&mut surf, 96, pal.window_bg, |p| {
                let mut f = FluentUi::new(p, &pal, &mut ui, FrameInput::default());
                f.row_label(16.0, 12.0, 160.0, "Window Material", "Acrylic, Mica, or Plain");
                let _ = f.segmented(RectF::new(16.0, 56.0, 200.0, 28.0), &["Acrylic", "Mica", "Plain"], 0);
                let _ = f.toggle(240.0, 60.0, true);
                f.p.draw_pill_bar(RectF::new(16.0, 96.0, 120.0, 6.0), 0.72, pal.border, pal.green);
            });
            assert!(ok, "D2D render must succeed for dark={dark}, mat={mat:?}");
            // Verify non-empty rendered alpha/pixels
            let non_zero = surf.pixels().chunks_exact(4).filter(|px| px[3] > 0).count();
            assert!(non_zero > 5000, "rendered pixels too sparse: {non_zero}");
        }
    }
}

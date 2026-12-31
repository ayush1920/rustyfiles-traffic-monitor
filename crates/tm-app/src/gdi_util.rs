use crate::ipc::to_wide_null;
use crate::panel_layout::TextMeasurer;
use std::ffi::c_void;
use std::path::Path;
use tm_core::{ColorRef, FontInfo, SkinAlignment};
use tm_plugin_host::recover_dual_pass_bgra;
use windows::Win32::Foundation::{COLORREF, HGLOBAL, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::BLENDFUNCTION;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FF_DONTCARE, GdiFlush, GetTextExtentPoint32W, HBITMAP, HDC, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::Graphics::GdiPlus::{
    BitmapData, GdipBitmapLockBits, GdipBitmapUnlockBits, GdipCreateBitmapFromFile,
    GdipDisposeImage, GdipGetImageHeight, GdipGetImageWidth, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpImage, ImageLockModeRead, Rect as GpRect,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, HICON, ICONINFO, ULW_ALPHA, UpdateLayeredWindow,
};
use windows::core::PCWSTR;

pub struct GdiplusGuard {
    token: usize,
}

impl GdiplusGuard {
    pub fn startup() -> Option<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: false.into(),
            SuppressExternalCodecs: false.into(),
        };
        let mut token = 0usize;
        let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        if status.0 == 0 {
            Some(Self { token })
        } else {
            None
        }
    }
}

impl Drop for GdiplusGuard {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe {
                GdiplusShutdown(self.token);
            }
            self.token = 0;
        }
    }
}

/// Loads a PNG/BMP image via GDI+ into top-down premultiplied 32bpp BGRA pixels.
pub fn load_image_premul_bgra(path: &Path) -> Option<(i32, i32, Vec<u8>)> {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let mut bmp: *mut GpBitmap = std::ptr::null_mut();
        let st = GdipCreateBitmapFromFile(PCWSTR(wide.as_ptr()), &mut bmp);
        if st.0 != 0 || bmp.is_null() {
            return None;
        }
        let img = bmp as *mut GpImage;
        let mut w = 0u32;
        let mut h = 0u32;
        if GdipGetImageWidth(img, &mut w).0 != 0 || GdipGetImageHeight(img, &mut h).0 != 0 {
            let _ = GdipDisposeImage(img);
            return None;
        }
        if w == 0 || h == 0 {
            let _ = GdipDisposeImage(img);
            return None;
        }
        let gp_rect = GpRect {
            X: 0,
            Y: 0,
            Width: w as i32,
            Height: h as i32,
        };
        let mut data = BitmapData::default();
        const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
        let lock_st = GdipBitmapLockBits(
            bmp,
            &gp_rect,
            ImageLockModeRead.0 as u32,
            PIXEL_FORMAT_32BPP_PARGB,
            &mut data,
        );
        if lock_st.0 != 0 || data.Scan0.is_null() {
            let _ = GdipDisposeImage(img);
            return None;
        }
        let row_bytes = (w as usize) * 4;
        let mut out = vec![0u8; row_bytes * (h as usize)];
        let stride = data.Stride.unsigned_abs() as usize;
        for row in 0..(h as usize) {
            let src_ptr = if data.Stride >= 0 {
                (data.Scan0 as *const u8).add(row * stride)
            } else {
                (data.Scan0 as *const u8).add((h as usize - 1 - row) * stride)
            };
            std::ptr::copy_nonoverlapping(
                src_ptr,
                out.as_mut_ptr().add(row * row_bytes),
                row_bytes,
            );
        }
        let _ = GdipBitmapUnlockBits(bmp, &mut data);
        let _ = GdipDisposeImage(img);
        Some((w as i32, h as i32, out))
    }
}

pub fn create_font_for_dpi(font: &FontInfo, dpi: i32) -> HFONT {
    create_gdi_font(font, dpi, ANTIALIASED_QUALITY)
}

pub fn create_control_font(font: &FontInfo, dpi: i32) -> HFONT {
    create_gdi_font(font, dpi, windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY)
}
fn create_gdi_font(
    font: &FontInfo,
    dpi: i32,
    quality: windows::Win32::Graphics::Gdi::FONT_QUALITY,
) -> HFONT {
    let pt = font.size.max(6);
    let height = -((pt * dpi.max(96)) / 72);
    let weight = if font.bold { 700 } else { 400 };
    let name_w = to_wide_null(if font.name.is_empty() {
        "Segoe UI"
    } else {
        &font.name
    });
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            font.italic as u32,
            font.underline as u32,
            font.strike_out as u32,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            quality,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(name_w.as_ptr()),
        )
    }
}

pub struct GdiFontMeasurer {
    hdc: HDC,
    old_font: HGDIOBJ,
    line_h: i32,
}

impl GdiFontMeasurer {
    pub fn new(font: HFONT) -> Self {
        unsafe {
            let hdc = CreateCompatibleDC(None);
            let old_font = SelectObject(hdc, HGDIOBJ(font.0));
            let sample = to_wide_null("Ag0↑↓");
            let mut sz = SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, &sample[..sample.len() - 1], &mut sz);
            Self {
                hdc,
                old_font,
                line_h: sz.cy.max(12),
            }
        }
    }

    pub fn hdc_raw(&self) -> isize {
        self.hdc.0 as isize
    }
}

impl TextMeasurer for GdiFontMeasurer {
    fn measure_text_width(&mut self, text: &str) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut sz = SIZE::default();
        unsafe {
            let _ = GetTextExtentPoint32W(self.hdc, &wide, &mut sz);
        }
        sz.cx.max(0)
    }

    fn line_height(&self) -> i32 {
        self.line_h
    }
}

impl Drop for GdiFontMeasurer {
    fn drop(&mut self) {
        unsafe {
            if !self.old_font.is_invalid() {
                let _ = SelectObject(self.hdc, self.old_font);
            }
            if !self.hdc.is_invalid() {
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

/// Top-down 32bpp premultiplied BGRA DIB surface for `UpdateLayeredWindow`.
pub struct LayeredSurface {
    pub width: i32,
    pub height: i32,
    hdc: HDC,
    hbmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(hbmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(hdc);
                return None;
            }
            let old_bmp = SelectObject(hdc, HGDIOBJ(hbmp.0));
            let surf = Self {
                width: w,
                height: h,
                hdc,
                hbmp,
                old_bmp,
                bits: bits.cast::<u8>(),
            };
            surf.clear();
            Some(surf)
        }
    }

    pub fn hdc(&self) -> HDC {
        self.hdc
    }

    pub fn byte_len(&self) -> usize {
        (self.width as usize) * (self.height as usize) * 4
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.byte_len()) }
    }

    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, self.byte_len()) }
    }

    pub fn clear(&self) {
        unsafe {
            std::ptr::write_bytes(self.bits, 0, self.byte_len());
        }
    }

    pub fn fill_word(&self, word: u32) {
        let count = (self.width as usize) * (self.height as usize);
        let slice = unsafe { std::slice::from_raw_parts_mut(self.bits.cast::<u32>(), count) };
        slice.fill(word);
    }

    /// Fills the entire surface with a premultiplied BGRA color `(r, g, b, a)`.
    /// When `a == 0`, clears to `0x0000_0000` (transparent pass-through for native Windows 11 Mica).
    pub fn clear_premul_rgba(&self, r: u8, g: u8, b: u8, a: u8) {
        if a == 0 {
            self.fill_word(0);
            return;
        }
        let a32 = u32::from(a);
        let pr = (u32::from(r) * a32 + 127) / 255;
        let pg = (u32::from(g) * a32 + 127) / 255;
        let pb = (u32::from(b) * a32 + 127) / 255;
        let word = (a32 << 24) | (pr << 16) | (pg << 8) | pb;
        self.fill_word(word);
    }

    /// Primes the surface with transparent black at `min_alpha` (e.g. `0x0100_0000`)
    /// so Win32 hit-testing (`WM_NCHITTEST` / `WM_MOUSEMOVE` / `WM_RBUTTONUP`) does
    /// not fall through transparent padding/gaps on `UpdateLayeredWindow` surfaces.
    pub fn fill_alpha_floor(&mut self, min_alpha: u8) {
        self.fill_word((min_alpha as u32) << 24);
    }

    /// Ensures every pixel in the surface has `alpha >= min_alpha`.
    pub fn ensure_min_alpha(&mut self, min_alpha: u8) {
        if min_alpha == 0 {
            return;
        }
        let px = self.pixels_mut();
        for chunk in px.chunks_exact_mut(4) {
            if chunk[3] < min_alpha {
                chunk[3] = min_alpha;
            }
        }
    }

    /// Alpha-blends a premultiplied BGRA sprite `(sw, sh)` onto `(dx, dy)` in `self`.
    pub fn blend_premul_bgra(&mut self, src: &[u8], sw: i32, sh: i32, dx: i32, dy: i32) {
        if sw <= 0 || sh <= 0 || src.len() < (sw as usize) * (sh as usize) * 4 {
            return;
        }
        let dst_w = self.width;
        let dst_h = self.height;
        let dst = self.pixels_mut();

        for sy in 0..sh {
            let py = dy + sy;
            if py < 0 || py >= dst_h {
                continue;
            }
            for sx in 0..sw {
                let px = dx + sx;
                if px < 0 || px >= dst_w {
                    continue;
                }
                let si = ((sy as usize) * (sw as usize) + (sx as usize)) * 4;
                let di = ((py as usize) * (dst_w as usize) + (px as usize)) * 4;
                let sb = src[si] as u32;
                let sg = src[si + 1] as u32;
                let sr = src[si + 2] as u32;
                let sa = src[si + 3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    dst[di] = sb as u8;
                    dst[di + 1] = sg as u8;
                    dst[di + 2] = sr as u8;
                    dst[di + 3] = 255;
                } else {
                    let inv = 255 - sa;
                    dst[di] = (sb + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                    dst[di + 1] = (sg + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                    dst[di + 2] = (sr + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                    dst[di + 3] = (sa + (dst[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
                }
            }
        }
    }

    pub fn blend_scaled_premul_bgra(
        &mut self,
        src: &[u8],
        sw: i32,
        sh: i32,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
    ) {
        if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
            return;
        }
        if sw == dw && sh == dh {
            self.blend_premul_bgra(src, sw, sh, dx, dy);
            return;
        }
        let dst_w = self.width;
        let dst_h = self.height;
        let dst = self.pixels_mut();
        for y in 0..dh {
            let py = dy + y;
            if py < 0 || py >= dst_h {
                continue;
            }
            let sy = ((y as i64 * sh as i64) / dh as i64).clamp(0, (sh - 1) as i64) as usize;
            for x in 0..dw {
                let px = dx + x;
                if px < 0 || px >= dst_w {
                    continue;
                }
                let sx = ((x as i64 * sw as i64) / dw as i64).clamp(0, (sw - 1) as i64) as usize;
                let si = (sy * (sw as usize) + sx) * 4;
                let di = ((py as usize) * (dst_w as usize) + (px as usize)) * 4;
                let sb = src[si] as u32;
                let sg = src[si + 1] as u32;
                let sr = src[si + 2] as u32;
                let sa = src[si + 3] as u32;
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                dst[di] = (sb + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 1] = (sg + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 2] = (sr + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 3] = (sa + (dst[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }

    /// Draws an anti-aliased rounded rectangle filled with `color` and `alpha` (0..255).
    pub fn fill_round_rect_rgba(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: f32,
        color: ColorRef,
        alpha: u8,
    ) {
        if w <= 0 || h <= 0 || alpha == 0 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
        if r <= 0.5 {
            self.fill_rect_rgba(x, y, w, h, color, alpha);
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width);
        let y1 = (y + h).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let fx0 = x as f32;
        let fy0 = y as f32;
        let fx1 = (x + w) as f32;
        let fy1 = (y + h) as f32;
        let dst_w = self.width as usize;
        let dst = self.pixels_mut();
        for py in y0..y1 {
            let cy = py as f32 + 0.5;
            let dy = if cy < fy0 + r {
                (fy0 + r) - cy
            } else if cy > fy1 - r {
                cy - (fy1 - r)
            } else {
                0.0
            };
            for px in x0..x1 {
                let cx = px as f32 + 0.5;
                let dx = if cx < fx0 + r {
                    (fx0 + r) - cx
                } else if cx > fx1 - r {
                    cx - (fx1 - r)
                } else {
                    0.0
                };
                let cov = if dx > 0.0 && dy > 0.0 {
                    let dist = (dx * dx + dy * dy).sqrt();
                    (r + 0.5 - dist).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if cov <= 0.0 {
                    continue;
                }
                let sa = ((alpha as f32) * cov).round() as u32;
                if sa == 0 {
                    continue;
                }
                let sb = ((color.b() as u32) * sa + 127) / 255;
                let sg = ((color.g() as u32) * sa + 127) / 255;
                let sr = ((color.r() as u32) * sa + 127) / 255;
                let inv = 255 - sa;
                let di = ((py as usize) * dst_w + (px as usize)) * 4;
                dst[di] = (sb + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 1] = (sg + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 2] = (sr + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 3] = (sa + (dst[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }

    pub fn fill_rect_rgba(&mut self, x: i32, y: i32, w: i32, h: i32, color: ColorRef, alpha: u8) {
        if w <= 0 || h <= 0 || alpha == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width);
        let y1 = (y + h).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sa = alpha as u32;
        let sb = ((color.b() as u32) * sa + 127) / 255;
        let sg = ((color.g() as u32) * sa + 127) / 255;
        let sr = ((color.r() as u32) * sa + 127) / 255;
        let inv = 255 - sa;
        let dst_w = self.width as usize;
        let dst = self.pixels_mut();
        for py in y0..y1 {
            for px in x0..x1 {
                let di = ((py as usize) * dst_w + (px as usize)) * 4;
                dst[di] = (sb + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 1] = (sg + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 2] = (sr + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 3] = (sa + (dst[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }

    pub fn draw_rect_outline_rgba(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        thickness: i32,
        color: ColorRef,
        alpha: u8,
    ) {
        let t = thickness.max(1);
        self.fill_rect_rgba(x, y, w, t, color, alpha);
        self.fill_rect_rgba(x, y + h - t, w, t, color, alpha);
        self.fill_rect_rgba(x, y + t, t, (h - t * 2).max(0), color, alpha);
        self.fill_rect_rgba(x + w - t, y + t, t, (h - t * 2).max(0), color, alpha);
    }

    /// Renders `text` cleanly via dual-pass GDI text recovery so antialiased text has full
    /// alpha and zero ClearType/black-box halos on translucent `UpdateLayeredWindow` surfaces.
    pub fn draw_text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        font: HFONT,
        color: ColorRef,
        align: SkinAlignment,
    ) {
        if text.is_empty() || w <= 0 || h <= 0 {
            return;
        }
        let Some(blk) = LayeredSurface::new(w, h) else {
            return;
        };
        let Some(wht) = LayeredSurface::new(w, h) else {
            return;
        };
        blk.fill_word(0x0000_0000);
        wht.fill_word(0x00FF_FFFF);

        let mut wide = to_wide_null(text);
        let align_flag = match align {
            SkinAlignment::Right => DT_RIGHT,
            SkinAlignment::Center => DT_CENTER,
            SkinAlignment::Left | SkinAlignment::Side => DT_LEFT,
        };
        let flags = align_flag | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;

        for surf in [&blk, &wht] {
            unsafe {
                let old_f = SelectObject(surf.hdc, HGDIOBJ(font.0));
                SetTextColor(surf.hdc, COLORREF(color.0 & 0x00FF_FFFF));
                let _ = SetBkMode(surf.hdc, TRANSPARENT);
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                let wide_len = wide.len() - 1;
                let _ = DrawTextW(surf.hdc, &mut wide[..wide_len], &mut r, flags);
                let _ = SelectObject(surf.hdc, old_f);
            }
        }
        unsafe {
            let _ = GdiFlush();
        }
        let mut recovered = Vec::new();
        recover_dual_pass_bgra(blk.pixels(), wht.pixels(), &mut recovered);
        self.blend_premul_bgra(&recovered, w, h, x, y);
    }

    pub fn present_layered(&self, hwnd: HWND, x: i32, y: i32, global_alpha: u8) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        let pt_dst = POINT { x, y };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: 0, // AC_SRC_OVER
            BlendFlags: 0,
            SourceConstantAlpha: global_alpha,
            AlphaFormat: 1, // AC_SRC_ALPHA
        };
        unsafe {
            let _ = GdiFlush();
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                Some(self.hdc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.old_bmp.is_invalid() {
                let _ = SelectObject(self.hdc, self.old_bmp);
            }
            let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// Generates a clean 32x32 ARGB system tray icon (`HICON`) without external asset dependencies.
pub fn create_dynamic_tray_icon(dark_mode: bool, active_traffic: bool) -> Option<HICON> {
    let size = 32i32;
    let mut color_surf = LayeredSurface::new(size, size)?;
    let mask_surf = LayeredSurface::new(size, size)?;

    let bg = if dark_mode {
        ColorRef::from_rgb(28, 36, 48)
    } else {
        ColorRef::from_rgb(240, 244, 250)
    };
    let border = if active_traffic {
        ColorRef::from_rgb(96, 205, 255)
    } else {
        ColorRef::from_rgb(100, 125, 160)
    };
    let up_col = ColorRef::from_rgb(88, 214, 141);
    let dn_col = ColorRef::from_rgb(96, 205, 255);

    color_surf.fill_rect_rgba(2, 2, 28, 28, bg, 245);
    color_surf.draw_rect_outline_rgba(2, 2, 28, 28, 2, border, 255);

    // Up arrow (left half)
    color_surf.fill_rect_rgba(9, 10, 4, 14, up_col, 255);
    color_surf.fill_rect_rgba(7, 12, 8, 3, up_col, 255);
    color_surf.fill_rect_rgba(9, 8, 4, 3, up_col, 255);

    // Down arrow (right half)
    color_surf.fill_rect_rgba(19, 8, 4, 14, dn_col, 255);
    color_surf.fill_rect_rgba(17, 17, 8, 3, dn_col, 255);
    color_surf.fill_rect_rgba(19, 21, 4, 3, dn_col, 255);

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_surf.hbmp,
        hbmColor: color_surf.hbmp,
    };
    unsafe {
        let _ = GdiFlush();
        CreateIconIndirect(&icon_info).ok()
    }
}

#[allow(dead_code)]
fn _keep_hglobal_import(_: HGLOBAL) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layered_surface_alpha_floor_keeps_background_hit_testable() {
        let mut surf = LayeredSurface::new(16, 12).expect("DIB creation");
        surf.fill_alpha_floor(1);
        assert!(surf.pixels().chunks_exact(4).all(|px| px == [0, 0, 0, 1]));

        // Blending a completely transparent pixel leaves the alpha=1 floor intact;
        // blending an opaque pixel writes full alpha=255.
        let mut sprite = vec![0u8; 4 * 4];
        // Pixel 0: transparent (sa = 0)
        // Pixel 1: opaque blue (b=200, g=10, r=5, a=255)
        sprite[4] = 200;
        sprite[5] = 10;
        sprite[6] = 5;
        sprite[7] = 255;
        surf.blend_premul_bgra(&sprite, 2, 2, 1, 1);

        let px0 = &surf.pixels()[(1 * 16 + 1) * 4..][..4];
        assert_eq!(px0, [0, 0, 0, 1]);
        let px1 = &surf.pixels()[(1 * 16 + 2) * 4..][..4];
        assert_eq!(px1, [200, 10, 5, 255]);

        // Even if a caller zeroes a pixel's alpha, ensure_min_alpha restores the floor.
        surf.pixels_mut()[3] = 0;
        surf.ensure_min_alpha(1);
        assert!(surf.pixels().chunks_exact(4).all(|px| px[3] >= 1));
    }
}

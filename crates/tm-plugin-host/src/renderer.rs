use crate::abi::IPluginItemRaw;
use crate::drawer::PluginDrawerComObject;
use crate::error::PluginError;
use std::ffi::c_void;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    BACKGROUND_MODE, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DEFAULT_GUI_FONT, DeleteDC, DeleteObject, GdiFlush, GetStockObject,
    GetTextColor, HDC, HFONT, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedBitmap {
    pub width: i32,
    pub height: i32,
    /// Premultiplied BGRA pixels (`width * height * 4` bytes, top-down).
    pub bgra_premul: Vec<u8>,
}

/// Dual-pass alpha recovery combining black-background and white-background 32bpp DIB buffers
/// into premultiplied BGRA output.
///
/// - Pixels where `a_blk > 0` (GDI+ / `AlphaBlend` output) preserve their alpha and clamp RGB `<= alpha`.
/// - Pixels where `a_blk == 0` (legacy GDI `DrawTextW`, etc.) recover `alpha` from `(white - black)`
///   and clamp RGB `<= alpha` to eliminate ClearType halo artifacts.
pub fn recover_dual_pass_bgra(black: &[u8], white: &[u8], out: &mut Vec<u8>) {
    let len = black.len().min(white.len()) & !3;
    out.resize(len, 0);

    for i in (0..len).step_by(4) {
        let b_blk = black[i];
        let g_blk = black[i + 1];
        let r_blk = black[i + 2];
        let a_blk = black[i + 3];

        if a_blk > 0 {
            out[i] = b_blk.min(a_blk);
            out[i + 1] = g_blk.min(a_blk);
            out[i + 2] = r_blk.min(a_blk);
            out[i + 3] = a_blk;
        } else {
            let b_wht = white[i];
            let g_wht = white[i + 1];
            let r_wht = white[i + 2];

            let diff = ((r_wht as i32 - r_blk as i32)
                + (g_wht as i32 - g_blk as i32)
                + (b_wht as i32 - b_blk as i32))
                / 3;
            let alpha = (255 - diff.clamp(0, 255)) as u8;

            out[i] = b_blk.min(alpha);
            out[i + 1] = g_blk.min(alpha);
            out[i + 2] = r_blk.min(alpha);
            out[i + 3] = alpha;
        }
    }
}

struct GdiStateGuard {
    hdc: HDC,
    old_font: Option<HGDIOBJ>,
    old_color: COLORREF,
    old_bk_mode: i32,
}

impl GdiStateGuard {
    unsafe fn apply(hdc: HDC, font: Option<HFONT>, value_color: u32) -> Self {
        let target_font = match font {
            Some(f) if !f.is_invalid() => HGDIOBJ(f.0),
            _ => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        };
        let old_font = if !target_font.is_invalid() {
            Some(unsafe { SelectObject(hdc, target_font) })
        } else {
            None
        };
        let old_color = unsafe { GetTextColor(hdc) };
        unsafe {
            SetTextColor(hdc, COLORREF(value_color & 0x00FF_FFFF));
        }
        let old_bk_mode = unsafe { SetBkMode(hdc, TRANSPARENT) };
        Self {
            hdc,
            old_font,
            old_color,
            old_bk_mode,
        }
    }
}

impl Drop for GdiStateGuard {
    fn drop(&mut self) {
        unsafe {
            if let Some(old) = self.old_font
                && !old.is_invalid()
            {
                let _ = SelectObject(self.hdc, old);
            }
            SetTextColor(self.hdc, self.old_color);
            if self.old_bk_mode != 0 {
                let _ = SetBkMode(self.hdc, BACKGROUND_MODE(self.old_bk_mode as u32));
            }
        }
    }
}

/// Measures a custom-draw plugin item's width in physical pixels at `dpi`.
///
/// # Safety
/// `item_ptr` must be a valid non-null `*const IPluginItemRaw` whose plugin remains loaded.
pub unsafe fn measure_item_width(
    item_ptr: *const IPluginItemRaw,
    api_version: i32,
    external_hdc: Option<HDC>,
    font: Option<HFONT>,
    value_color: u32,
    dpi: i32,
) -> i32 {
    if item_ptr.is_null() {
        return 0;
    }

    let mut owned_dc = HDC::default();
    let hdc = match external_hdc {
        Some(dc) if !dc.is_invalid() => dc,
        _ => {
            owned_dc = unsafe { CreateCompatibleDC(None) };
            if owned_dc.is_invalid() {
                let vtbl = unsafe { &*(*item_ptr).vptr };
                let base_w = unsafe { (vtbl.get_item_width)(item_ptr) };
                return scale_dpi(base_w, dpi);
            }
            owned_dc
        }
    };

    let width = {
        let _guard = unsafe { GdiStateGuard::apply(hdc, font, value_color) };
        let vtbl = unsafe { &*(*item_ptr).vptr };
        let mut w = if api_version >= 3 {
            unsafe { (vtbl.get_item_width_ex)(item_ptr, hdc.0) }
        } else {
            0
        };
        if w == 0 {
            let base_w = unsafe { (vtbl.get_item_width)(item_ptr) };
            w = scale_dpi(base_w, dpi);
        }
        w.max(0)
    };

    if !owned_dc.is_invalid() {
        unsafe {
            let _ = DeleteDC(owned_dc);
        }
    }

    width
}

#[inline]
pub fn scale_dpi(value: i32, dpi: i32) -> i32 {
    if dpi <= 0 {
        return value;
    }
    ((value as i64 * dpi as i64) / 96) as i32
}

struct DibCanvas {
    hdc: HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    byte_len: usize,
}

impl DibCanvas {
    unsafe fn new(width: i32, height: i32, fill_word: u32) -> Result<Self, PluginError> {
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            return Err(PluginError::GdiFailure("CreateCompatibleDC failed"));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut raw_bits: *mut c_void = std::ptr::null_mut();
        let hbmp = unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0) }
            .map_err(|_| {
                unsafe {
                    let _ = DeleteDC(hdc);
                }
                PluginError::GdiFailure("CreateDIBSection failed")
            })?;

        if raw_bits.is_null() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(hdc);
            }
            return Err(PluginError::GdiFailure("CreateDIBSection returned null bits"));
        }

        let old_bmp = unsafe { SelectObject(hdc, HGDIOBJ(hbmp.0)) };
        let pixel_count = (width as usize) * (height as usize);
        let words = unsafe { std::slice::from_raw_parts_mut(raw_bits.cast::<u32>(), pixel_count) };
        words.fill(fill_word);

        Ok(Self {
            hdc,
            hbmp,
            old_bmp,
            bits: raw_bits.cast::<u8>(),
            byte_len: pixel_count * 4,
        })
    }

    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, self.byte_len) }
    }
}

impl Drop for DibCanvas {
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

/// Renders a custom-draw plugin item (`DrawItemEx` if `api_version >= 8` and handled, else `DrawItem`)
/// using dual-pass black+white 32bpp DIBSections and returns clean premultiplied BGRA pixels.
///
/// # Safety
/// `item_ptr` must be a valid non-null `*mut IPluginItemRaw` whose plugin remains loaded.
pub unsafe fn render_custom_item(
    item_ptr: *mut IPluginItemRaw,
    api_version: i32,
    width: i32,
    height: i32,
    dark_mode: bool,
    font: Option<HFONT>,
    value_color: u32,
) -> Result<RenderedBitmap, PluginError> {
    if item_ptr.is_null() {
        return Err(PluginError::GdiFailure("null IPluginItem pointer"));
    }
    if width <= 0 || height <= 0 {
        return Ok(RenderedBitmap {
            width: width.max(0),
            height: height.max(0),
            bgra_premul: Vec::new(),
        });
    }

    let black = unsafe { DibCanvas::new(width, height, 0x0000_0000)? };
    let white = unsafe { DibCanvas::new(width, height, 0x00FF_FFFF)? };

    let vtbl = unsafe { &*(*item_ptr).vptr };
    let dm = if dark_mode { 1u8 } else { 0u8 };

    unsafe {
        let _guard_blk = GdiStateGuard::apply(black.hdc, font, value_color);
        let mut drawn_ex = false;
        if api_version >= 8 {
            let mut drawer = PluginDrawerComObject::new(black.hdc);
            drawn_ex = (vtbl.draw_item_ex)(item_ptr, drawer.as_raw_mut(), 0, 0, width, height, dm) != 0;
        }
        if !drawn_ex {
            (vtbl.draw_item)(item_ptr, black.hdc.0, 0, 0, width, height, dm);
        }
    }

    unsafe {
        let _guard_wht = GdiStateGuard::apply(white.hdc, font, value_color);
        let mut drawn_ex = false;
        if api_version >= 8 {
            let mut drawer = PluginDrawerComObject::new(white.hdc);
            drawn_ex = (vtbl.draw_item_ex)(item_ptr, drawer.as_raw_mut(), 0, 0, width, height, dm) != 0;
        }
        if !drawn_ex {
            (vtbl.draw_item)(item_ptr, white.hdc.0, 0, 0, width, height, dm);
        }
    }

    unsafe {
        let _ = GdiFlush();
    }

    let mut bgra_premul = Vec::with_capacity((width as usize) * (height as usize) * 4);
    recover_dual_pass_bgra(black.as_bytes(), white.as_bytes(), &mut bgra_premul);

    Ok(RenderedBitmap {
        width,
        height,
        bgra_premul,
    })
}

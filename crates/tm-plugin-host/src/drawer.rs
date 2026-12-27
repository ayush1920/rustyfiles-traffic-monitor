use crate::abi::{DrawerAlignment, DrawerStretchMode, IPluginDrawerRaw, IPluginDrawerVTable};
use crate::wide::read_wide_ptr;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_OVER, AlphaBlend, BACKGROUND_MODE, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, CreatePen, CreateRectRgn,
    CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_EDITCONTROL, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, FillRect,
    GetObjectW, GetStockObject, GetTextColor, GetTextExtentPoint32W, HALFTONE, HBITMAP, HDC,
    HGDIOBJ, LineTo, MoveToEx, NULL_BRUSH, PS_DOT, PS_SOLID, Rectangle, RoundRect, SRCCOPY,
    SelectClipRgn, SelectObject, SetBkMode, SetBrushOrgEx, SetStretchBltMode, SetTextColor,
    StretchBlt, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{DI_DEFAULTSIZE, DI_NORMAL, DrawIconEx, HICON};

/// Stack/pinned wrapper exposing `IPluginDrawer` over an active GDI `HDC`.
#[repr(C)]
pub struct PluginDrawerComObject {
    vptr: &'static IPluginDrawerVTable,
    hdc: HDC,
}

impl PluginDrawerComObject {
    pub fn new(hdc: HDC) -> Self {
        Self {
            vptr: &IPLUGIN_DRAWER_VTABLE,
            hdc,
        }
    }

    pub fn as_raw_mut(&mut self) -> *mut IPluginDrawerRaw {
        (self as *mut Self).cast::<IPluginDrawerRaw>()
    }

    unsafe fn from_raw<'a>(this: *mut IPluginDrawerRaw) -> Option<&'a Self> {
        if this.is_null() {
            None
        } else {
            Some(unsafe { &*(this.cast::<Self>()) })
        }
    }
}

pub fn image_draw_area_convert(
    img_w: i32,
    img_h: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    mode: DrawerStretchMode,
) -> (i32, i32, i32, i32) {
    if img_w <= 0 || img_h <= 0 {
        return (x, y, w.max(0), h.max(0));
    }
    if w <= 0 || h <= 0 {
        return (x, y, img_w, img_h);
    }
    match mode {
        DrawerStretchMode::Stretch => (x, y, w, h),
        DrawerStretchMode::Fill => {
            let ratio_img = img_w as f32 / img_h as f32;
            let ratio_dst = w as f32 / h as f32;
            if ratio_img > ratio_dst {
                let scaled_w = (img_w * h) / img_h;
                let nx = x - (scaled_w - w) / 2;
                (nx, y, scaled_w, h)
            } else {
                let scaled_h = (img_h * w) / img_w;
                let ny = y - (scaled_h - h) / 2;
                (x, ny, w, scaled_h)
            }
        }
        DrawerStretchMode::Fit => {
            let ratio_img = img_w as f32 / img_h as f32;
            let ratio_dst = w as f32 / h as f32;
            if ratio_img > ratio_dst {
                let draw_h = (img_h * w) / img_w;
                let ny = y + (h - draw_h) / 2;
                (x, ny, w, draw_h)
            } else {
                let draw_w = (img_w * h) / img_h;
                let nx = x + (w - draw_w) / 2;
                (nx, y, draw_w, h)
            }
        }
    }
}

unsafe extern "C" fn drawer_get_api_version(_this: *mut IPluginDrawerRaw) -> i32 {
    1
}

unsafe extern "C" fn drawer_draw_window_text(
    this: *mut IPluginDrawerRaw,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text: *const u16,
    color: u32,
    align: i32,
    multi_line: u8,
    alpha: u8,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || text.is_null() || w <= 0 || h <= 0 || alpha == 0 {
        return;
    }
    let s = unsafe { read_wide_ptr(text) };
    if s.is_empty() {
        return;
    }
    let mut wide: Vec<u16> = s.encode_utf16().collect();

    unsafe {
        let prev_color = GetTextColor(drawer.hdc);
        let prev_bk = SetBkMode(drawer.hdc, TRANSPARENT);
        SetTextColor(drawer.hdc, COLORREF(color & 0x00FF_FFFF));

        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(drawer.hdc, &wide, &mut sz);

        let mut fmt = if multi_line != 0 {
            DT_EDITCONTROL | DT_WORDBREAK | DT_NOPREFIX
        } else {
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
        };
        let align_enum = DrawerAlignment::from_i32(align);
        if sz.cx > w {
            if align_enum == DrawerAlignment::Right {
                fmt |= DT_RIGHT;
            }
        } else {
            match align_enum {
                DrawerAlignment::Right => fmt |= DT_RIGHT,
                DrawerAlignment::Center => fmt |= DT_CENTER,
                DrawerAlignment::Left => {}
            }
        }

        let mut rc = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let _ = DrawTextW(drawer.hdc, &mut wide, &mut rc, fmt);

        if prev_bk != 0 {
            let _ = SetBkMode(drawer.hdc, BACKGROUND_MODE(prev_bk as u32));
        }
        SetTextColor(drawer.hdc, prev_color);
    }
}

unsafe extern "C" fn drawer_set_draw_rect(
    this: *mut IPluginDrawerRaw,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() {
        return;
    }
    unsafe {
        let rgn = CreateRectRgn(x, y, x + w, y + h);
        if !rgn.is_invalid() {
            let _ = SelectClipRgn(drawer.hdc, Some(rgn));
            let _ = DeleteObject(HGDIOBJ(rgn.0));
        }
    }
}

unsafe extern "C" fn drawer_fill_rect(
    this: *mut IPluginDrawerRaw,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
    alpha: u8,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || w <= 0 || h <= 0 || alpha == 0 {
        return;
    }

    unsafe {
        if alpha == 255 {
            let brush = CreateSolidBrush(COLORREF(color & 0x00FF_FFFF));
            if !brush.is_invalid() {
                let rc = RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                };
                let _ = FillRect(drawer.hdc, &rc, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
            return;
        }

        let mem_dc = CreateCompatibleDC(Some(drawer.hdc));
        if mem_dc.is_invalid() {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 1,
                biHeight: -1,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            && !bits.is_null()
        {
            let r = color & 0xFF;
            let g = (color >> 8) & 0xFF;
            let b = (color >> 16) & 0xFF;
            let a = alpha as u32;
            let px = bits.cast::<u8>();
            *px.add(0) = ((b * a + 127) / 255) as u8;
            *px.add(1) = ((g * a + 127) / 255) as u8;
            *px.add(2) = ((r * a + 127) / 255) as u8;
            *px.add(3) = alpha;

            let old = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1, // AC_SRC_ALPHA
            };
            let _ = AlphaBlend(drawer.hdc, x, y, w, h, mem_dc, 0, 0, 1, 1, bf);
            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        let _ = DeleteDC(mem_dc);
    }
}

unsafe extern "C" fn drawer_draw_rect_outline(
    this: *mut IPluginDrawerRaw,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
    width: i32,
    dot_line: u8,
    alpha: u8,
    radius: i32,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || w <= 0 || h <= 0 || alpha == 0 {
        return;
    }
    let pen_w = width.max(1);
    let pen_style = if dot_line != 0 { PS_DOT } else { PS_SOLID };
    unsafe {
        let pen = CreatePen(pen_style, pen_w, COLORREF(color & 0x00FF_FFFF));
        if pen.is_invalid() {
            return;
        }
        let old_pen = SelectObject(drawer.hdc, HGDIOBJ(pen.0));
        let null_brush = GetStockObject(NULL_BRUSH);
        let old_brush = SelectObject(drawer.hdc, null_brush);

        let inset = pen_w / 2;
        let left = x + inset;
        let top = y + inset;
        let right = x + w - inset;
        let bottom = y + h - inset;

        if radius > 0 {
            let diam = radius.saturating_mul(2);
            let _ = RoundRect(drawer.hdc, left, top, right, bottom, diam, diam);
        } else {
            let _ = Rectangle(drawer.hdc, left, top, right, bottom);
        }

        let _ = SelectObject(drawer.hdc, old_pen);
        let _ = SelectObject(drawer.hdc, old_brush);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

unsafe extern "C" fn drawer_draw_bitmap(
    this: *mut IPluginDrawerRaw,
    hbitmap: *mut c_void,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stretch_mode: i32,
    alpha: u8,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || hbitmap.is_null() || alpha == 0 {
        return;
    }

    let hbmp = HBITMAP(hbitmap);
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast::<c_void>()),
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return;
    }

    let (dx, dy, dw, dh) = image_draw_area_convert(
        bm.bmWidth,
        bm.bmHeight,
        x,
        y,
        w,
        h,
        DrawerStretchMode::from_i32(stretch_mode),
    );
    if dw <= 0 || dh <= 0 {
        return;
    }

    unsafe {
        let mem_dc = CreateCompatibleDC(Some(drawer.hdc));
        if mem_dc.is_invalid() {
            return;
        }
        let old = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
        let _ = SetStretchBltMode(drawer.hdc, HALFTONE);
        let _ = SetBrushOrgEx(drawer.hdc, 0, 0, None);

        if alpha < 255 {
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: if bm.bmBitsPixel == 32 { 1 } else { 0 },
            };
            let _ = AlphaBlend(
                drawer.hdc,
                dx,
                dy,
                dw,
                dh,
                mem_dc,
                0,
                0,
                bm.bmWidth,
                bm.bmHeight,
                bf,
            );
        } else {
            let _ = StretchBlt(
                drawer.hdc,
                dx,
                dy,
                dw,
                dh,
                Some(mem_dc),
                0,
                0,
                bm.bmWidth,
                bm.bmHeight,
                SRCCOPY,
            );
        }

        let _ = SelectObject(mem_dc, old);
        let _ = DeleteDC(mem_dc);
    }
}

unsafe extern "C" fn drawer_draw_icon(
    this: *mut IPluginDrawerRaw,
    hicon: *mut c_void,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || hicon.is_null() {
        return;
    }
    let icon = HICON(hicon);
    unsafe {
        if w <= 0 || h <= 0 {
            let _ = DrawIconEx(
                drawer.hdc,
                x,
                y,
                icon,
                0,
                0,
                0,
                None,
                DI_NORMAL | DI_DEFAULTSIZE,
            );
        } else {
            let _ = DrawIconEx(drawer.hdc, x, y, icon, w, h, 0, None, DI_NORMAL);
        }
    }
}

unsafe extern "C" fn drawer_get_text_extent(
    this: *mut IPluginDrawerRaw,
    text: *const u16,
    out_w: *mut i32,
    out_h: *mut i32,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() {
        return;
    }
    let s = unsafe { read_wide_ptr(text) };
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    if !wide.is_empty() {
        unsafe {
            let _ = GetTextExtentPoint32W(drawer.hdc, &wide, &mut sz);
        }
    }
    unsafe {
        if !out_w.is_null() {
            *out_w = sz.cx;
        }
        if !out_h.is_null() {
            *out_h = sz.cy;
        }
    }
}

unsafe extern "C" fn drawer_draw_line(
    this: *mut IPluginDrawerRaw,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    color: u32,
    width: i32,
    dot_line: u8,
    alpha: u8,
) {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return;
    };
    if drawer.hdc.is_invalid() || alpha == 0 {
        return;
    }
    let pen_w = width.max(1);
    let pen_style = if dot_line != 0 { PS_DOT } else { PS_SOLID };
    unsafe {
        let pen = CreatePen(pen_style, pen_w, COLORREF(color & 0x00FF_FFFF));
        if pen.is_invalid() {
            return;
        }
        let old_pen = SelectObject(drawer.hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(drawer.hdc, x1, y1, None);
        let _ = LineTo(drawer.hdc, x2, y2);
        let _ = SelectObject(drawer.hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

unsafe extern "C" fn drawer_get_hdc(this: *mut IPluginDrawerRaw) -> *mut c_void {
    let Some(drawer) = (unsafe { PluginDrawerComObject::from_raw(this) }) else {
        return std::ptr::null_mut();
    };
    drawer.hdc.0
}

static IPLUGIN_DRAWER_VTABLE: IPluginDrawerVTable = IPluginDrawerVTable {
    get_api_version: drawer_get_api_version,
    draw_window_text: drawer_draw_window_text,
    set_draw_rect: drawer_set_draw_rect,
    fill_rect: drawer_fill_rect,
    draw_rect_outline: drawer_draw_rect_outline,
    draw_bitmap: drawer_draw_bitmap,
    draw_icon: drawer_draw_icon,
    get_text_extent: drawer_get_text_extent,
    draw_line: drawer_draw_line,
    get_hdc: drawer_get_hdc,
};

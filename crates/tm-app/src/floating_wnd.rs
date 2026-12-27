use crate::events::{MouseClickKind, UiEvent, push_ui_event};
use crate::gdi_util::{LayeredSurface, create_font_for_dpi, load_image_premul_bgra};
use crate::ipc::to_wide_null;
use crate::positioning::is_fullscreen_foreground;
use std::path::Path;
use tm_config::{AppConfig, LookConfig, parse_hex_rgba};
use tm_core::{
    ColorRef, DisplayItem, MonitorSnapshot, SkinAlignment, SkinFile, SkinLayout, format_item_value,
};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DeleteObject, EndPaint, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, MA_NOACTIVATE, RegisterClassW,
    SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GetSystemMetrics, WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const FLOATING_CLASS: &str = "TrafficMonitorFloatingWnd";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

#[derive(Clone, Debug)]
struct CachedSkin {
    skin_name: String,
    skin_file: SkinFile,
    bg_s: Option<(i32, i32, Vec<u8>)>,
    bg_l: Option<(i32, i32, Vec<u8>)>,
}

#[derive(Clone, Debug)]
pub struct FloatingPluginHit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub p_idx: usize,
    pub i_idx: usize,
}

#[derive(Default)]
struct DragState {
    dragging: bool,
    locked: bool,
    start_cursor: POINT,
    start_win_pos: (i32, i32),
    moved: bool,
}

thread_local! {
    static FLOAT_DRAG: std::cell::RefCell<DragState> = std::cell::RefCell::new(DragState::default());
}

pub struct FloatingWindow {
    hwnd: HWND,
    dpi: i32,
    visible: bool,
    cached_skin: Option<CachedSkin>,
    plugin_hits: Vec<FloatingPluginHit>,
    pos_x: i32,
    pos_y: i32,
    width: i32,
    height: i32,
}

impl FloatingWindow {
    pub fn create() -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls_w = to_wide_null(FLOATING_CLASS);
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(floating_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(to_wide_null("TrafficMonitorFloating").as_ptr()),
                WS_POPUP,
                100,
                100,
                220,
                56,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()?;

            let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
            Some(Self {
                hwnd,
                dpi,
                visible: false,
                cached_skin: None,
                plugin_hits: Vec::new(),
                pos_x: 100,
                pos_y: 100,
                width: 220,
                height: 56,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn dpi(&self) -> i32 {
        self.dpi
    }

    pub fn set_dpi(&mut self, dpi: i32) {
        self.dpi = dpi.max(96);
    }

    pub fn window_rect(&self) -> RECT {
        let mut r = RECT::default();
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut r);
            }
        }
        r
    }

    pub fn hit_test_plugin(&self, x: i32, y: i32) -> Option<&FloatingPluginHit> {
        self.plugin_hits
            .iter()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
    }

    pub fn hide(&mut self) {
        if self.visible && !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn invalidate_skin_cache(&mut self) {
        self.cached_skin = None;
    }

    fn ensure_skin_loaded(&mut self, config_dir: &Path, skin_name: &str) {
        if let Some(ref c) = self.cached_skin
            && c.skin_name == skin_name
        {
            return;
        }
        if skin_name.is_empty() {
            self.cached_skin = None;
            return;
        }
        let mut candidates = vec![config_dir.join("skins").join(skin_name)];
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join("skins").join(skin_name));
        }
        for dir in candidates {
            if dir.is_dir()
                && let Ok(skin_file) = SkinFile::load_from_dir(&dir)
            {
                let bg_s = skin_file
                    .background_s
                    .as_deref()
                    .and_then(load_image_premul_bgra);
                let bg_l = skin_file
                    .background_l
                    .as_deref()
                    .and_then(load_image_premul_bgra);
                self.cached_skin = Some(CachedSkin {
                    skin_name: skin_name.to_string(),
                    skin_file,
                    bg_s,
                    bg_l,
                });
                return;
            }
        }
        self.cached_skin = None;
    }

    pub fn update_and_render(
        &mut self,
        config_dir: &Path,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
        own_hwnds: &[isize],
    ) {
        if self.hwnd.0.is_null() {
            return;
        }
        if cfg.main_wnd.hide_main_window
            || (cfg.main_wnd.hide_main_wnd_when_fullscreen && is_fullscreen_foreground(own_hwnds))
        {
            self.hide();
            return;
        }

        FLOAT_DRAG.with(|d| {
            d.borrow_mut().locked = cfg.main_wnd.lock_window_pos;
        });

        let active_skin_name = if cfg.main_wnd.skin_auto_adapt {
            if look.is_dark() && !cfg.main_wnd.skin_name_dark_mode.is_empty() {
                cfg.main_wnd.skin_name_dark_mode.clone()
            } else if !look.is_dark() && !cfg.main_wnd.skin_name_light_mode.is_empty() {
                cfg.main_wnd.skin_name_light_mode.clone()
            } else {
                cfg.main_wnd.skin_selected.clone()
            }
        } else {
            cfg.main_wnd.skin_selected.clone()
        };

        self.ensure_skin_loaded(config_dir, &active_skin_name);

        let live_dpi = unsafe { (GetDpiForWindow(self.hwnd) as i32).max(96) };
        if live_dpi != self.dpi {
            self.dpi = live_dpi;
        }
        let scale = |v: i32| ((v as i64 * self.dpi as i64) / 96) as i32;

        // Toggle WS_EX_TRANSPARENT for mouse_penetrate
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let want_trans = cfg.main_wnd.mouse_penetrate;
            let has_trans = (ex & (WS_EX_TRANSPARENT.0 as isize)) != 0;
            if want_trans != has_trans {
                let new_ex = if want_trans {
                    ex | (WS_EX_TRANSPARENT.0 as isize)
                } else {
                    ex & !(WS_EX_TRANSPARENT.0 as isize)
                };
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new_ex);
            }
        }

        self.plugin_hits.clear();

        if let Some(ref skin) = self.cached_skin {
            let scaled_layout_info = skin.skin_file.layout_info.scaled(self.dpi as u32);
            let layout: &SkinLayout = scaled_layout_info.active_layout(cfg.main_wnd.show_more_info);
            let w = layout.width.max(scale(140));
            let h = layout.height.max(scale(32));
            self.width = w;
            self.height = h;

            let bg_opt = if cfg.main_wnd.show_more_info {
                skin.bg_l.as_ref().or(skin.bg_s.as_ref())
            } else {
                skin.bg_s.as_ref().or(skin.bg_l.as_ref())
            };

            let font = create_font_for_dpi(&skin.skin_file.skin_info.font, self.dpi);
            let text_h = scaled_layout_info.text_height.max(scale(16));

            if let Some(mut surf) = LayeredSurface::new(w, h) {
                if let Some((bw, bh, bg_px)) = bg_opt {
                    surf.blend_scaled_premul_bgra(bg_px, *bw, *bh, 0, 0, w, h);
                } else {
                    let bg = if look.is_dark() {
                        ColorRef::from_rgb(30, 32, 38)
                    } else {
                        ColorRef::from_rgb(245, 246, 250)
                    };
                    surf.fill_rect_rgba(0, 0, w, h, bg, 225);
                    surf.draw_rect_outline_rgba(0, 0, w, h, 1, ColorRef::from_rgb(90, 96, 110), 210);
                }

                for (item, item_layout) in &layout.items {
                    if !item_layout.show || item_layout.width <= 0 {
                        continue;
                    }
                    let color = if cfg.main_wnd.specify_each_item_color {
                        cfg.main_wnd
                            .text_colors
                            .get(item.ini_key_name())
                            .copied()
                            .unwrap_or_else(|| skin.skin_file.skin_info.text_color_for_item(*item))
                    } else {
                        skin.skin_file.skin_info.text_color_for_item(*item)
                    };

                    let val = format_item_value(
                        *item,
                        snap,
                        &cfg.main_wnd.format,
                        true,
                        cfg.main_wnd.swap_up_down,
                    );
                    let label = if scaled_layout_info.no_label {
                        String::new()
                    } else {
                        skin.skin_file
                            .skin_info
                            .display_text
                            .get(item)
                            .cloned()
                            .unwrap_or_else(|| cfg.main_wnd_label(*item))
                    };

                    draw_skin_item(
                        &mut surf,
                        item_layout.x,
                        item_layout.y,
                        item_layout.width,
                        text_h,
                        item_layout.align,
                        &label,
                        &val,
                        font,
                        color,
                    );
                }

                // Render plugin items mapped in skin layout
                for (pid, item_layout) in &layout.plugin_items {
                    if !item_layout.show || item_layout.width <= 0 {
                        continue;
                    }
                    let Some((p_idx, i_idx, p_item)) = plugins.item_by_id(pid) else {
                        continue;
                    };
                    let color = skin.skin_file.skin_info.text_color_for_index(0);
                    if p_item.is_custom_draw() {
                        if let Ok(bmp) = p_item.render_custom(
                            item_layout.width,
                            text_h,
                            look.is_dark(),
                            Some(font.0 as isize),
                            color,
                        ) {
                            surf.blend_premul_bgra(
                                &bmp.bgra_premul,
                                bmp.width,
                                bmp.height,
                                item_layout.x,
                                item_layout.y,
                            );
                        }
                    } else {
                        let lbl = if scaled_layout_info.no_label {
                            String::new()
                        } else {
                            skin.skin_file
                                .skin_info
                                .plugin_display_text
                                .get(pid)
                                .cloned()
                                .or_else(|| cfg.main_wnd.plugin_display_strings.get(pid).cloned())
                                .unwrap_or_else(|| p_item.label_text())
                        };
                        let val = p_item.value_text();
                        draw_skin_item(
                            &mut surf,
                            item_layout.x,
                            item_layout.y,
                            item_layout.width,
                            text_h,
                            item_layout.align,
                            &lbl,
                            &val,
                            font,
                            color,
                        );
                    }
                    self.plugin_hits.push(FloatingPluginHit {
                        x: item_layout.x,
                        y: item_layout.y,
                        w: item_layout.width,
                        h: text_h,
                        p_idx,
                        i_idx,
                    });
                }

                self.apply_pos_and_present(&surf, cfg);
            }

            unsafe {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        } else {
            // Built-in clean card fallback when no skin directory is active
            let w = scale(220);
            let row_h = scale(20);
            let pad = scale(10);
            let items = if cfg.main_wnd.show_more_info {
                vec![
                    DisplayItem::Up,
                    DisplayItem::Down,
                    DisplayItem::Cpu,
                    DisplayItem::Memory,
                    DisplayItem::TodayTraffic,
                ]
            } else {
                vec![DisplayItem::Up, DisplayItem::Down]
            };
            let h = pad * 2 + (items.len() as i32) * row_h;
            self.width = w;
            self.height = h;

            let font = create_font_for_dpi(&cfg.main_wnd.font, self.dpi);
            let dark = look.is_dark();
            let bg = parse_hex_rgba(&look.colors.card)
                .map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
                .unwrap_or(if dark {
                    ColorRef::from_rgb(28, 30, 36)
                } else {
                    ColorRef::from_rgb(248, 249, 252)
                });
            let border = look
                .accent_color_ref()
                .unwrap_or(ColorRef::from_rgb(96, 205, 255));
            let text_col = look
                .text_color_ref()
                .unwrap_or(if dark { ColorRef::WHITE } else { ColorRef::BLACK });

            if let Some(mut surf) = LayeredSurface::new(w, h) {
                surf.fill_rect_rgba(0, 0, w, h, bg, 232);
                surf.draw_rect_outline_rgba(0, 0, w, h, 1, border, 180);

                for (idx, item) in items.iter().enumerate() {
                    let y = pad + (idx as i32) * row_h;
                    let col = if cfg.main_wnd.specify_each_item_color {
                        cfg.main_wnd
                            .text_colors
                            .get(item.ini_key_name())
                            .copied()
                            .unwrap_or(text_col)
                    } else {
                        text_col
                    };
                    let lbl = cfg.main_wnd_label(*item);
                    let val = format_item_value(
                        *item,
                        snap,
                        &cfg.main_wnd.format,
                        true,
                        cfg.main_wnd.swap_up_down,
                    );
                    draw_skin_item(
                        &mut surf,
                        pad,
                        y,
                        w - pad * 2,
                        row_h,
                        SkinAlignment::Side,
                        &lbl,
                        &val,
                        font,
                        col,
                    );
                }
                self.apply_pos_and_present(&surf, cfg);
            }

            unsafe {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    }

    fn apply_pos_and_present(&mut self, surf: &LayeredSurface, cfg: &AppConfig) {
        let mut work = RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN).max(640) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN).max(480) },
        };
        unsafe {
            let hmon = if cfg.main_wnd.position_x >= 0 && cfg.main_wnd.position_y >= 0 {
                MonitorFromPoint(
                    POINT {
                        x: cfg.main_wnd.position_x,
                        y: cfg.main_wnd.position_y,
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            } else {
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
            };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() && mi.rcWork.right > mi.rcWork.left {
                work = mi.rcWork;
            }
        }
        let mut x = if cfg.main_wnd.position_x >= 0 {
            cfg.main_wnd.position_x
        } else {
            work.right - self.width - 36
        };
        let mut y = if cfg.main_wnd.position_y >= 0 {
            cfg.main_wnd.position_y
        } else {
            work.bottom - self.height - 96
        };
        if !cfg.main_wnd.allow_out_of_border {
            let max_x = (work.right - self.width).max(work.left);
            let max_y = (work.bottom - self.height).max(work.top);
            x = x.clamp(work.left, max_x);
            y = y.clamp(work.top, max_y);
        }
        self.pos_x = x;
        self.pos_y = y;

        let alpha = ((cfg.main_wnd.transparency.clamp(10, 100) as u32 * 255) / 100) as u8;
        let z = if cfg.main_wnd.always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(z),
                x,
                y,
                self.width,
                self.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetWindowPos(
                self.hwnd,
                Some(z),
                x,
                y,
                self.width,
                self.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.visible = true;
        surf.present_layered(self.hwnd, x, y, alpha);
    }
}

impl Drop for FloatingWindow {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

fn draw_skin_item(
    surf: &mut LayeredSurface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    align: SkinAlignment,
    label: &str,
    value: &str,
    font: windows::Win32::Graphics::Gdi::HFONT,
    color: ColorRef,
) {
    match align {
        SkinAlignment::Side if !label.is_empty() => {
            surf.draw_text(label, x, y, w, h, font, color, SkinAlignment::Left);
            surf.draw_text(value, x, y, w, h, font, color, SkinAlignment::Right);
        }
        _ => {
            let combined = format!("{label}{value}");
            surf.draw_text(&combined, x, y, w, h, font, color, align);
        }
    }
}

pub fn list_available_skins(config_dir: &Path) -> Vec<String> {
    let mut dirs = vec![config_dir.join("skins")];
    if let Ok(exe) = std::env::current_exe()
        && let Some(p) = exe.parent()
    {
        dirs.push(p.join("skins"));
    }
    let mut out = Vec::new();
    for root in dirs {
        if let Ok(entries) = std::fs::read_dir(root) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && (p.join("skin.xml").exists() || p.join("skin.ini").exists())
                    && let Some(name) = p.file_name().and_then(|n| n.to_str())
                    && !out.iter().any(|x| x == name)
                {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

fn signed_lo_hi(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn floating_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            push_ui_event(UiEvent::FloatingPaint);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as i32;
            push_ui_event(UiEvent::FloatingDpiChanged(new_dpi.max(96)));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let locked = FLOAT_DRAG.with(|d| d.borrow().locked);
            if !locked {
                let mut cur = POINT::default();
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetCursorPos(&mut cur);
                    let _ = GetWindowRect(hwnd, &mut wr);
                    let _ = SetCapture(hwnd);
                }
                FLOAT_DRAG.with(|d| {
                    let mut st = d.borrow_mut();
                    st.dragging = true;
                    st.start_cursor = cur;
                    st.start_win_pos = (wr.left, wr.top);
                    st.moved = false;
                });
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let is_dragging = FLOAT_DRAG.with(|d| d.borrow().dragging);
            if is_dragging {
                let mut cur = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut cur);
                }
                let (nx, ny) = FLOAT_DRAG.with(|d| {
                    let mut st = d.borrow_mut();
                    let dx = cur.x - st.start_cursor.x;
                    let dy = cur.y - st.start_cursor.y;
                    if dx.abs() > 2 || dy.abs() > 2 {
                        st.moved = true;
                    }
                    (st.start_win_pos.0 + dx, st.start_win_pos.1 + dy)
                });
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOOWNERZORDER,
                    );
                }
            } else {
                unsafe {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
                let (x, y) = signed_lo_hi(lparam);
                push_ui_event(UiEvent::FloatingHover(x, y));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (was_dragging, moved, new_pos) = FLOAT_DRAG.with(|d| {
                let mut st = d.borrow_mut();
                let was = st.dragging;
                let mv = st.moved;
                st.dragging = false;
                st.moved = false;
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut wr);
                }
                (was, mv, (wr.left, wr.top))
            });
            if was_dragging {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if moved {
                    push_ui_event(UiEvent::FloatingMoved(new_pos.0, new_pos.1));
                    return LRESULT(0);
                }
            }
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::FloatingMouse {
                kind: MouseClickKind::LeftUp,
                x,
                y,
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::FloatingMouse {
                kind: MouseClickKind::DoubleClick,
                x,
                y,
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::FloatingMouse {
                kind: MouseClickKind::RightUp,
                x,
                y,
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            push_ui_event(UiEvent::FloatingLeave);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

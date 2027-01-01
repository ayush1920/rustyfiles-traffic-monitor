//! Compact Explorer taskbar window matching original TrafficMonitor embedding.
//! HUD Acrylic cards are not used; the bar is transparent or a solid taskbar color.

use crate::events::{MouseClickKind, UiEvent, push_ui_event};
use crate::fluent_ui::blit_surface_to_hdc;
use crate::gdi_util::{GdiFontMeasurer, LayeredSurface, create_font_for_dpi};
use crate::ipc::to_wide_null;
use crate::panel_layout::{
    collect_render_items, compute_panel_layout, PanelLayoutPlan, TextMeasurer,
};
use crate::positioning::{
    compute_taskbar_wnd_placement, probe_taskbar_host, TaskbarWndPlacement,
};
use tm_config::{AppConfig, DockRect, LookConfig};
use tm_core::{ColorRef, MonitorSnapshot, SkinAlignment};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DeleteObject, EndPaint, HGDIOBJ, InvalidateRect, PAINTSTRUCT, ScreenToClient,
    UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWL_STYLE,
    GetParent, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IsWindow, MA_NOACTIVATE,
    MoveWindow, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::core::PCWSTR;

const TASKBAR_WND_CLASS: &str = "TrafficMonitorTaskbarWnd";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

thread_local! {
    static TASKBAR_SURFACE: std::cell::RefCell<Option<LayeredSurface>> =
        const { std::cell::RefCell::new(None) };
}

pub struct TaskbarWindow {
    hwnd: HWND,
    dpi: i32,
    plan: PanelLayoutPlan,
    visible: bool,
    embedded: bool,
    parent: HWND,
    task_list: HWND,
    task_list_orig: Option<RECT>,
}

impl TaskbarWindow {
    pub fn create() -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls_w = to_wide_null(TASKBAR_WND_CLASS);
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(taskbar_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(to_wide_null("TrafficMonitorTaskbar").as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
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
                plan: PanelLayoutPlan::default(),
                visible: false,
                embedded: false,
                parent: HWND::default(),
                task_list: HWND::default(),
                task_list_orig: None,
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

    pub fn plan(&self) -> &PanelLayoutPlan {
        &self.plan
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

    pub fn hide(&mut self) {
        self.restore_task_list();
        if self.visible && !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_and_render(
        &mut self,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
        own_hwnds: &[isize],
    ) {
        if self.hwnd.0.is_null() || !cfg.taskbar.show_taskbar_wnd {
            self.hide();
            return;
        }

        let live_dpi = unsafe { (GetDpiForWindow(self.hwnd) as i32).max(96) };
        if live_dpi != self.dpi {
            self.dpi = live_dpi;
        }

        let mut face = cfg.taskbar.font.clone();
        if face.name.is_empty() {
            face.name = look.font.clone();
        }
        face.size = face.size.clamp(7, if cfg.taskbar.horizontal_arrange { 14 } else { 9 });
        let font = create_font_for_dpi(&face, self.dpi);
        let mut measurer = GdiFontMeasurer::new(font);
        let line_h = measurer.line_height();
        let hdc_raw = measurer.hdc_raw();
        let render_items = collect_render_items(
            cfg,
            look,
            snap,
            plugins,
            &mut measurer,
            self.dpi,
            Some(hdc_raw),
            Some(font.0 as isize),
        );
        drop(measurer);

        let plan = compute_panel_layout(
            render_items,
            cfg.taskbar.horizontal_arrange,
            cfg.taskbar.item_space,
            line_h,
            self.dpi,
            cfg.taskbar.show_netspeed_figure,
        );
        self.plan = plan;

        let mut bounds = probe_taskbar_host(
            own_hwnds,
            cfg.taskbar.show_taskbar_wnd_in_secondary_display,
            cfg.taskbar.secondary_display_index,
        );
        if bounds.dpi <= 0 {
            bounds.dpi = self.dpi;
        }
        if let Some(orig) = self.task_list_orig {
            bounds.task_list = Some(DockRect {
                left: orig.left,
                top: orig.top,
                right: orig.right,
                bottom: orig.bottom,
            });
        }

        let placement =
            compute_taskbar_wnd_placement(&bounds, &cfg.taskbar, self.plan.width, self.plan.height);
        if !placement.visible || !placement.rect.is_valid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            self.hide();
            return;
        }

        self.apply_host_and_bounds(&bounds, placement, cfg);
        self.paint(cfg, look, plugins, font);
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    fn apply_host_and_bounds(
        &mut self,
        bounds: &crate::positioning::SystemTaskbarBounds,
        placement: TaskbarWndPlacement,
        cfg: &AppConfig,
    ) {
        let parent = HWND(bounds.parent_hwnd as *mut _);
        let want_embed = !parent.0.is_null() && unsafe { IsWindow(Some(parent)).as_bool() };
        if want_embed {
            self.embed_into(parent);
        } else {
            self.become_overlay();
        }

        if placement.classical {
            self.shrink_task_list(bounds, placement.rect, cfg.taskbar.tbar_wnd_on_left);
        } else {
            self.restore_task_list();
        }

        let rect = placement.rect;
        unsafe {
            if self.embedded && !self.parent.0.is_null() {
                // Child windows use parent client coordinates. ScreenToClient can fail
                // across DPI contexts, so fall back to the parent screen origin.
                let mut pt = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                if !ScreenToClient(self.parent, &mut pt).as_bool() {
                    let mut pr = RECT::default();
                    if GetWindowRect(self.parent, &mut pr).is_ok() {
                        pt.x = rect.left - pr.left;
                        pt.y = rect.top - pr.top;
                    }
                }
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    pt.x,
                    pt.y,
                    rect.width(),
                    rect.height(),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    rect.left,
                    rect.top,
                    rect.width(),
                    rect.height(),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
        self.visible = true;
    }

    fn embed_into(&mut self, parent: HWND) {
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            let child = (style as u32 & !WS_POPUP.0) | WS_CHILD.0 | WS_CLIPSIBLINGS.0 | WS_VISIBLE.0;
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, child as isize);
            let _ = SetParent(self.hwnd, Some(parent));
            let actual = GetParent(self.hwnd).unwrap_or_default();
            if actual.0 == parent.0 {
                self.embedded = true;
                self.parent = parent;
                return;
            }
        }
        self.become_overlay();
    }

    fn become_overlay(&mut self) {
        unsafe {
            let _ = SetParent(self.hwnd, None);
            let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            let popup = (style as u32 & !WS_CHILD.0) | WS_POPUP.0;
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, popup as isize);
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(
                self.hwnd,
                GWL_EXSTYLE,
                ex | (WS_EX_LAYERED.0 as isize) | (WS_EX_TOOLWINDOW.0 as isize),
            );
        }
        self.embedded = false;
        self.parent = HWND::default();
    }

    fn shrink_task_list(
        &mut self,
        bounds: &crate::positioning::SystemTaskbarBounds,
        wnd: DockRect,
        on_left: bool,
    ) {
        let list = HWND(bounds.task_list_hwnd as *mut _);
        if list.0.is_null() {
            return;
        }
        unsafe {
            if self.task_list.0 != list.0 {
                self.restore_task_list();
                self.task_list = list;
                let mut orig = RECT::default();
                if GetWindowRect(list, &mut orig).is_ok() {
                    self.task_list_orig = Some(orig);
                }
            }
            let Some(orig) = self.task_list_orig else {
                return;
            };
            let parent = HWND(bounds.rebar_hwnd as *mut _);
            if parent.0.is_null() {
                return;
            }
            let mut origin = POINT {
                x: orig.left,
                y: orig.top,
            };
            let _ = ScreenToClient(parent, &mut origin);
            let width = (orig.right - orig.left - wnd.width()).max(8);
            let height = (orig.bottom - orig.top).max(8);
            let x = if on_left {
                origin.x + wnd.width()
            } else {
                origin.x
            };
            let _ = MoveWindow(list, x, origin.y, width, height, true);
        }
    }

    fn restore_task_list(&mut self) {
        if self.task_list.0.is_null() {
            self.task_list_orig = None;
            return;
        }
        if let Some(orig) = self.task_list_orig.take() {
            unsafe {
                if IsWindow(Some(self.task_list)).as_bool() {
                    let parent = GetParent(self.task_list).unwrap_or_default();
                    let mut origin = POINT {
                        x: orig.left,
                        y: orig.top,
                    };
                    if !parent.0.is_null() {
                        let _ = ScreenToClient(parent, &mut origin);
                    }
                    let _ = MoveWindow(
                        self.task_list,
                        origin.x,
                        origin.y,
                        orig.right - orig.left,
                        orig.bottom - orig.top,
                        true,
                    );
                }
            }
        }
        self.task_list = HWND::default();
    }

    fn paint(
        &mut self,
        cfg: &AppConfig,
        look: &LookConfig,
        plugins: &PluginManager,
        font: windows::Win32::Graphics::Gdi::HFONT,
    ) {
        let w = self.plan.width.max(1);
        let h = self.plan.height.max(1);
        let Some(mut surf) = LayeredSurface::new(w, h) else {
            return;
        };
        let transparent = cfg.taskbar.auto_set_background_color
            || cfg.taskbar.back_color == ColorRef::BLACK
            || cfg.taskbar.back_color == cfg.taskbar.transparent_color;
        if transparent {
            surf.clear();
            surf.fill_alpha_floor(1);
        } else {
            let c = cfg.taskbar.back_color;
            surf.clear_premul_rgba(c.r(), c.g(), c.b(), 255);
        }

        let dark = look.is_dark();
        for placed in &self.plan.items {
            if placed.item.is_custom_draw {
                if let Some((p_idx, i_idx)) = placed.item.plugin_indices
                    && let Some(plugin) = plugins.plugin(p_idx)
                    && let Some(p_item) = plugin.item(i_idx)
                    && let Ok(rendered) = p_item.render_custom(
                        placed.width,
                        placed.height,
                        dark,
                        Some(font.0 as isize),
                        placed.item.value_color,
                    )
                {
                    surf.blend_premul_bgra(
                        &rendered.bgra_premul,
                        rendered.width,
                        rendered.height,
                        placed.x,
                        placed.y,
                    );
                }
                continue;
            }
            if !placed.item.label.is_empty() {
                surf.draw_text(
                    &placed.item.label,
                    placed.x,
                    placed.y,
                    placed.item.label_width.max(1),
                    placed.height,
                    font,
                    placed.item.label_color,
                    SkinAlignment::Left,
                );
            }
            let vx = placed.x + placed.item.label_width;
            let vw = (placed.width - placed.item.label_width).max(0);
            if vw > 0 && !placed.item.value.is_empty() {
                surf.draw_text(
                    &placed.item.value,
                    vx,
                    placed.y,
                    vw,
                    placed.height,
                    font,
                    placed.item.value_color,
                    if cfg.taskbar.value_right_align {
                        SkinAlignment::Right
                    } else {
                        SkinAlignment::Left
                    },
                );
            }
            if placed.item.draw_resource_graph
                && let Some(ratio) = placed.item.resource_graph_ratio
            {
                let bh = 3;
                let bw = ((placed.width as f32) * ratio.clamp(0.0, 1.0)).round() as i32;
                surf.fill_rect_rgba(
                    placed.x,
                    placed.y + placed.height - bh,
                    placed.width,
                    bh,
                    cfg.taskbar.status_bar_color,
                    110,
                );
                if bw > 0 {
                    surf.fill_rect_rgba(
                        placed.x,
                        placed.y + placed.height - bh,
                        bw,
                        bh,
                        placed.item.value_color,
                        220,
                    );
                }
            }
        }

        let presented = if self.embedded {
            surf.present_layered_keep_pos(self.hwnd, 255)
        } else {
            let screen = self.window_rect();
            surf.present_layered(self.hwnd, screen.left, screen.top, 255)
        };
        if !presented {
            TASKBAR_SURFACE.with(|cell| {
                *cell.borrow_mut() = Some(surf);
            });
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
                let _ = UpdateWindow(self.hwnd);
            }
        } else {
            TASKBAR_SURFACE.with(|cell| {
                *cell.borrow_mut() = None;
            });
        }
    }
}

impl Drop for TaskbarWindow {
    fn drop(&mut self) {
        self.restore_task_list();
        TASKBAR_SURFACE.with(|cell| {
            *cell.borrow_mut() = None;
        });
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

fn signed_lo_hi(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn taskbar_wnd_proc(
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
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            TASKBAR_SURFACE.with(|cell| {
                if let Some(ref surf) = *cell.borrow() {
                    blit_surface_to_hdc(surf, hdc);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as i32;
            push_ui_event(UiEvent::TaskbarDpiChanged(new_dpi.max(96)));
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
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
            push_ui_event(UiEvent::TaskbarHover(x, y));
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            push_ui_event(UiEvent::TaskbarLeave);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::TaskbarMouse {
                kind: MouseClickKind::LeftUp,
                x,
                y,
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::TaskbarMouse {
                kind: MouseClickKind::DoubleClick,
                x,
                y,
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::TaskbarMouse {
                kind: MouseClickKind::RightUp,
                x,
                y,
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

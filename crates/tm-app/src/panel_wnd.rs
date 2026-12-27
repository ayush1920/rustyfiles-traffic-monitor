use crate::backdrop::PanelBackdrop;
use crate::events::{MouseClickKind, UiEvent, push_ui_event};
use crate::gdi_util::{GdiFontMeasurer, LayeredSurface, create_font_for_dpi};
use crate::ipc::to_wide_null;
use crate::panel_layout::{
    PanelLayoutPlan, TextMeasurer, collect_render_items, compute_panel_layout,
};
use crate::positioning::{PanelPlacement, probe_system_taskbar, resolve_panel_placement};
use std::collections::VecDeque;
use tm_config::{AppConfig, DockState, LookConfig};
use tm_core::{ColorRef, MonitorSnapshot, SkinAlignment};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, DeleteObject, EndPaint, HGDIOBJ, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, HWND_TOPMOST,
    MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
    SetWindowPos, ShowWindow, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::PCWSTR;

const PANEL_CONTENT_CLASS: &str = "TrafficMonitorDetachedContent";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

pub struct DetachedPanelWindow {
    hwnd: HWND,
    backdrop: Option<PanelBackdrop>,
    dpi: i32,
    plan: PanelLayoutPlan,
    last_placement: Option<PanelPlacement>,
    speed_history: VecDeque<(u64, u64)>,
    visible: bool,
}

impl DetachedPanelWindow {
    pub fn create() -> Option<Self> {
        let backdrop = PanelBackdrop::create();
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls_w = to_wide_null(PANEL_CONTENT_CLASS);
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(panel_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(to_wide_null("TrafficMonitorPanel").as_ptr()),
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
                backdrop,
                dpi,
                plan: PanelLayoutPlan::default(),
                last_placement: None,
                speed_history: VecDeque::with_capacity(48),
                visible: false,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn backdrop_hwnd(&self) -> HWND {
        self.backdrop.as_ref().map(|b| b.hwnd()).unwrap_or_default()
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

    pub fn notify_pointer_over(&self) {
        if let Some(ref bd) = self.backdrop {
            bd.notify_pointer_over();
        }
    }

    pub fn push_speed_sample(&mut self, up_bps: u64, down_bps: u64) {
        if self.speed_history.len() >= 48 {
            self.speed_history.pop_front();
        }
        self.speed_history.push_back((up_bps, down_bps));
    }

    pub fn hide(&mut self) {
        if self.visible && !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
        if let Some(ref mut bd) = self.backdrop {
            bd.hide();
        }
    }

    pub fn force_backdrop_refresh(&mut self) {
        if let Some(ref mut bd) = self.backdrop {
            bd.force_refresh();
        }
    }

    pub fn update_and_render(
        &mut self,
        cfg: &AppConfig,
        look: &LookConfig,
        dock: Option<&DockState>,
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

        let font = create_font_for_dpi(&cfg.taskbar.font, self.dpi);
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

        let sys_tb = probe_system_taskbar(own_hwnds);
        let placement = resolve_panel_placement(
            dock,
            crate::positioning::is_pid_alive,
            &sys_tb,
            &cfg.panel,
            &cfg.taskbar,
            plan.width,
            plan.height,
        );
        self.last_placement = Some(placement);
        self.plan = plan;

        if !placement.visible || !placement.rect.is_valid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            self.hide();
            return;
        }

        let rect = placement.rect;
        let surf_w = rect.width().max(1);
        let surf_h = rect.height().max(1);
        let dark = look.is_dark();

        // Position content_hwnd topmost without activating, then position backdrop right behind it.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                surf_w,
                surf_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }
        self.visible = true;

        if let Some(ref mut bd) = self.backdrop {
            bd.apply_look_and_bounds(
                rect,
                self.hwnd,
                look,
                cfg.panel.corner_radius,
                cfg.panel.opacity,
                cfg.panel.acrylic_tint_rgb,
            );
        }

        if let Some(mut surf) = LayeredSurface::new(surf_w, surf_h) {
            // Prime alpha=1 across the entire panel rect so gaps/padding remain hit-testable
            // for hover tooltips, right-click menus, double-click, and wheel events.
            surf.fill_alpha_floor(1);
            let y_offset = ((surf_h - self.plan.height) / 2).max(0);
            let value_right_align = cfg.taskbar.value_right_align;

            for placed in &self.plan.items {
                let px = placed.x;
                let py = placed.y + y_offset;
                let pw = placed.width;
                let ph = placed.height;

                if placed.item.is_custom_draw {
                    if let Some((p_idx, i_idx)) = placed.item.plugin_indices
                        && let Some(plugin) = plugins.plugin(p_idx)
                        && let Some(p_item) = plugin.item(i_idx)
                        && let Ok(rendered) = p_item.render_custom(
                            pw,
                            ph,
                            dark,
                            Some(font.0 as isize),
                            placed.item.value_color,
                        )
                    {
                        surf.blend_premul_bgra(&rendered.bgra_premul, rendered.width, rendered.height, px, py);
                    }
                } else {
                    if placed.item.draw_resource_graph
                        && let Some(ratio) = placed.item.resource_graph_ratio
                    {
                        let bar_w = ((pw as f32) * ratio.clamp(0.0, 1.0)).round() as i32;
                        let bar_h = ((2 * self.dpi) / 96).max(2);
                        surf.fill_rect_rgba(
                            px,
                            py + ph - bar_h,
                            pw,
                            bar_h,
                            cfg.taskbar.status_bar_color,
                            70,
                        );
                        if bar_w > 0 {
                            let fill_col = look
                                .accent_color_ref()
                                .unwrap_or(ColorRef::from_rgb(96, 205, 255));
                            surf.fill_rect_rgba(px, py + ph - bar_h, bar_w, bar_h, fill_col, 220);
                        }
                    }

                    let lw = placed.item.label_width.min(pw);
                    if lw > 0 && !placed.item.label.is_empty() {
                        surf.draw_text(
                            &placed.item.label,
                            px,
                            py,
                            lw,
                            ph,
                            font,
                            placed.item.label_color,
                            SkinAlignment::Left,
                        );
                    }
                    let vx = px + lw;
                    let vw = (pw - lw).max(0);
                    if vw > 0 && !placed.item.value.is_empty() {
                        let align = if value_right_align {
                            SkinAlignment::Right
                        } else {
                            SkinAlignment::Left
                        };
                        surf.draw_text(
                            &placed.item.value,
                            vx,
                            py,
                            vw,
                            ph,
                            font,
                            placed.item.value_color,
                            align,
                        );
                    }
                }
            }

            if let Some((gx, gy, gw, gh)) = self.plan.graph_rect {
                let py = gy + y_offset;
                if cfg.taskbar.show_graph_dashed_box {
                    surf.draw_rect_outline_rgba(
                        gx,
                        py,
                        gw,
                        gh,
                        1,
                        cfg.taskbar.status_bar_color,
                        120,
                    );
                }
                self.render_netspeed_graph(&mut surf, gx, py, gw, gh, cfg, look);
            }

            surf.ensure_min_alpha(1);
            surf.present_layered(self.hwnd, rect.left, rect.top, 255);
        }

        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    fn render_netspeed_graph(
        &self,
        surf: &mut LayeredSurface,
        gx: i32,
        gy: i32,
        gw: i32,
        gh: i32,
        cfg: &AppConfig,
        look: &LookConfig,
    ) {
        if gw <= 2 || gh <= 2 || self.speed_history.is_empty() {
            return;
        }
        let max_bytes = cfg.taskbar.netspeed_figure_max_bytes().max(1024) as f32;
        let up_col = ColorRef::from_rgb(88, 214, 141);
        let down_col = look
            .accent_color_ref()
            .unwrap_or(ColorRef::from_rgb(96, 205, 255));

        let samples: Vec<(u64, u64)> = self.speed_history.iter().copied().collect();
        let count = samples.len().min(gw as usize);
        let start_idx = samples.len() - count;
        let bar_w = (gw / (count.max(1) as i32)).max(1);

        for (i, (up, dn)) in samples[start_idx..].iter().enumerate() {
            let x = gx + gw - ((count - i) as i32) * bar_w;
            if x < gx {
                continue;
            }
            let dn_ratio = (*dn as f32 / max_bytes).clamp(0.0, 1.0);
            let up_ratio = (*up as f32 / max_bytes).clamp(0.0, 1.0);
            let dn_h = (dn_ratio * (gh as f32)).round() as i32;
            let up_h = (up_ratio * (gh as f32)).round() as i32;

            if dn_h > 0 {
                surf.fill_rect_rgba(x, gy + gh - dn_h, bar_w, dn_h, down_col, 190);
            }
            if up_h > 0 {
                surf.fill_rect_rgba(x, gy + gh - up_h, bar_w, (up_h / 2).max(1), up_col, 210);
            }
        }
    }
}

impl Drop for DetachedPanelWindow {
    fn drop(&mut self) {
        self.backdrop.take();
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

unsafe extern "system" fn panel_wnd_proc(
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
            push_ui_event(UiEvent::PanelPaint);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as i32;
            push_ui_event(UiEvent::PanelDpiChanged(new_dpi.max(96)));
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
            push_ui_event(UiEvent::PanelHover(x, y));
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            push_ui_event(UiEvent::PanelLeave);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::PanelMouse {
                kind: MouseClickKind::LeftUp,
                x,
                y,
                ctrl: false,
                shift: false,
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::PanelMouse {
                kind: MouseClickKind::DoubleClick,
                x,
                y,
                ctrl: false,
                shift: false,
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::PanelMouse {
                kind: MouseClickKind::RightUp,
                x,
                y,
                ctrl: false,
                shift: false,
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
            let (sx, sy) = signed_lo_hi(lparam);
            push_ui_event(UiEvent::PanelMouse {
                kind: MouseClickKind::Wheel(delta),
                x: sx,
                y: sy,
                ctrl,
                shift,
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

use crate::backdrop::{PanelBackdropState, mark_backdrop_needs_refresh};
use crate::dcomp::DCompPresenter;
use crate::events::{MouseClickKind, UiEvent, push_ui_event};
use crate::fluent_ui::{FluentPalette, blit_surface_to_hdc};
use crate::gdi_util::{GdiFontMeasurer, LayeredSurface, create_font_for_dpi};
use crate::ipc::to_wide_null;
use crate::panel_layout::{
    PanelLayoutPlan, TextMeasurer, collect_render_items, compute_panel_layout,
};
use crate::positioning::{
    PanelPlacement, enumerate_monitors, monitor_for_point, probe_system_taskbar,
    resolve_panel_placement,
};
use crate::skin_render::{SkinPluginHit, SkinRenderer, resolve_active_skin_name};
use std::collections::VecDeque;
use std::path::Path;
use tm_config::{AppConfig, DockState, LookConfig, WindowLayer};
use tm_core::{ColorRef, MonitorSnapshot, SkinAlignment};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DeleteObject, EndPaint, HGDIOBJ, InvalidateRect, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWL_STYLE,
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTCLIENT, HWND_BOTTOM, HWND_NOTOPMOST,
    HWND_TOPMOST, IsWindowVisible, MA_NOACTIVATE, RegisterClassW, STYLESTRUCT, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOWPOS, WM_CAPTURECHANGED, WM_DISPLAYCHANGE,
    WM_DPICHANGED,
    WM_DWMCOMPOSITIONCHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCPAINT, WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_STYLECHANGING, WM_THEMECHANGED,
    WM_WINDOWPOSCHANGING, WNDCLASSW, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::PCWSTR;

const PANEL_CONTENT_CLASS: &str = "TrafficMonitorDetachedContent";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
const BORDERLESS_STRIP: u32 =
    WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;

#[derive(Default)]
struct PanelDragState {
    locked: bool,
    desktop_pinned: bool,
    dragging: bool,
    moved: bool,
    start_cursor: POINT,
    start_win_pos: (i32, i32),
    win_size: (i32, i32),
}

thread_local! {
    static PANEL_DRAG: std::cell::RefCell<PanelDragState> = std::cell::RefCell::new(PanelDragState::default());
    static PANEL_SURFACE: std::cell::RefCell<Option<LayeredSurface>> = const { std::cell::RefCell::new(None) };
}

pub struct DetachedPanelWindow {
    hwnd: HWND,
    backdrop: PanelBackdropState,
    presenter: Option<DCompPresenter>,
    skin: SkinRenderer,
    skin_plugin_hits: Vec<SkinPluginHit>,
    dpi: i32,
    plan: PanelLayoutPlan,
    last_placement: Option<PanelPlacement>,
    speed_history: VecDeque<(u64, u64)>,
    visible: bool,
}

impl DetachedPanelWindow {
    pub fn create() -> Option<Self> {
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

            // DeskKeep-aligned borderless DirectComposition DWM window:
            // DXGI_ALPHA_MODE_PREMULTIPLIED swapchain + WS_THICKFRAME + WM_NCCALCSIZE(0) +
            // DwmExtendFrameIntoClientArea(-1) + DwmEnableBlurBehindWindow(empty_rgn)
            // unlocks true per-pixel transparency, Acrylic (Off/Light/Full), Tint Opacity,
            // native Windows 11 Mica, custom TrafficMonitor skins, and drop shadow on a single HUD.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(cls_w.as_ptr()),
                PCWSTR(to_wide_null("TrafficMonitorPanel").as_ptr()),
                WS_POPUP | WS_THICKFRAME,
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

            let presenter = DCompPresenter::create(hwnd, 1, 1);
            let dpi = (GetDpiForWindow(hwnd) as i32).max(96);

            Some(Self {
                hwnd,
                backdrop: PanelBackdropState::default(),
                presenter,
                skin: SkinRenderer::default(),
                skin_plugin_hits: Vec::new(),
                dpi,
                plan: PanelLayoutPlan::default(),
                last_placement: None,
                speed_history: VecDeque::with_capacity(48),
                visible: false,
            })
        }
    }

    pub fn invalidate_skin_cache(&mut self) {
        self.skin.invalidate();
    }

    pub fn hit_test_plugin(&self, cx: i32, cy: i32) -> Option<(usize, usize, i32, i32)> {
        if let Some(h) = self
            .skin_plugin_hits
            .iter()
            .find(|h| cx >= h.x && cx < h.x + h.w && cy >= h.y && cy < h.y + h.h)
        {
            return Some((h.p_idx, h.i_idx, cx - h.x, cy - h.y));
        }
        self.plan.hit_test(cx, cy).and_then(|placed| {
            placed
                .item
                .plugin_indices
                .map(|(pi, ii)| (pi, ii, cx - placed.x, cy - placed.y))
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn backdrop_hwnd(&self) -> HWND {
        HWND::default()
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

    pub fn notify_pointer_over(&self) {}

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
    }

    pub fn force_backdrop_refresh(&mut self) {
        self.backdrop.force_refresh();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_and_render(
        &mut self,
        config_dir: &Path,
        cfg: &AppConfig,
        look: &LookConfig,
        dock: Option<&DockState>,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
        own_hwnds: &[isize],
        extras: &[tm_engine::Cell],
        frame: &tm_engine::Frame,
    ) {
        if self.hwnd.0.is_null()
            || !cfg.panel.enable_standalone
            || !cfg.taskbar.show_taskbar_wnd
        {
            self.hide();
            return;
        }

        let live_dpi = unsafe { (GetDpiForWindow(self.hwnd) as i32).max(96) };
        if live_dpi != self.dpi {
            self.dpi = live_dpi;
        }

        // Toggle WS_EX_TRANSPARENT for unified click-through (`mouse_penetrate`).
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let want_trans = cfg.panel.mouse_penetrate;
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

        let dark = look.is_dark();
        let pal = FluentPalette::resolve(dark, &cfg.appearance);
        let active_skin = resolve_active_skin_name(&cfg.panel, dark);
        let skin_loaded = self.skin.ensure_loaded(config_dir, &active_skin);
        if skin_loaded && let Some((skin_w, skin_h)) = self.skin.measure(cfg.panel.show_more_info, self.dpi) {
            let sys_tb = probe_system_taskbar(own_hwnds);
            let placement = resolve_panel_placement(
                dock,
                crate::positioning::is_pid_alive,
                &sys_tb,
                &cfg.panel,
                &cfg.taskbar,
                skin_w,
                skin_h,
            );
            self.last_placement = Some(placement);
            self.plan = PanelLayoutPlan::default();
            if !placement.visible || !placement.rect.is_valid() {
                self.hide();
                return;
            }
            let rect = placement.rect;
            let surf_w = rect.width().max(1);
            let surf_h = rect.height().max(1);
            self.apply_window_bounds_and_backdrop(rect, surf_w, surf_h, dark, cfg);
            if let Some(mut surf) = LayeredSurface::new(surf_w, surf_h) {
                let bg_rgb = pal.window_bg.to_colorref();
                surf.clear_premul_rgba(bg_rgb.r(), bg_rgb.g(), bg_rgb.b(), pal.window_bg.alpha_u8());
                self.skin_plugin_hits =
                    self.skin
                        .render_into(&mut surf, self.dpi, cfg, look, snap, plugins);
                self.present_surface(surf);
            }
            return;
        }
        self.skin_plugin_hits.clear();

        let mut face = cfg.taskbar.font.clone();
        if face.name.is_empty() {
            face.name = look.font.clone();
        }
        face.size = face.size.clamp(
            7,
            if cfg.taskbar.horizontal_arrange {
                14
            } else {
                9
            },
        );
        let font = create_font_for_dpi(&face, self.dpi);
        let mut measurer = GdiFontMeasurer::new(font);
        let line_h = measurer.line_height();
        let hdc_raw = measurer.hdc_raw();

        let mut render_items = collect_render_items(
            cfg,
            look,
            snap,
            plugins,
            &mut measurer,
            self.dpi,
            Some(hdc_raw),
            Some(font.0 as isize),
        );
        let fg = crate::panel_layout::resolve_panel_default_text_color(cfg, look);
        let dpi = self.dpi;
        let dpi_s = move |px_val: i32| ((px_val * dpi) / 96).max(1);
        let icon_px = dpi_s(12);
        let gap_px = dpi_s(4);
        let bar_w = dpi_s(28);
        let sys_bar_w = dpi_s(22);
        // Keep DLL owner-drawing and its custom item order. Otherwise reuse the exact Dock grid.
        let ordered;
        let mut sys_icons: Vec<(String, Option<u8>, u8)> = Vec::new();
        let mut col_meta: Vec<(bool, i32, i32)> = Vec::new();
        let extras = if !render_items
            .iter()
            .any(|item| item.plugin_indices.is_some())
            && frame.rows.iter().flatten().all(|c| c.span > 0)
        {
            let col_count = frame.rows.iter().map(Vec::len).max().unwrap_or(0);
            let mut cells = Vec::new();
            for column in 0..col_count {
                let has_icon = frame
                    .rows
                    .iter()
                    .filter_map(|r| r.get(column))
                    .any(|c| !c.icon.is_empty());
                let align_col = frame
                    .rows
                    .iter()
                    .filter_map(|r| r.get(column))
                    .any(|c| c.align);
                let max_lbl_w = if align_col {
                    frame
                        .rows
                        .iter()
                        .filter_map(|r| r.get(column))
                        .map(|c| {
                            if c.label.is_empty() {
                                0
                            } else {
                                measurer.measure_text_width(&c.label)
                            }
                        })
                        .max()
                        .unwrap_or(0)
                } else {
                    0
                };
                let max_val_w = if align_col {
                    let has_pct_sign = frame
                        .rows
                        .iter()
                        .filter_map(|r| r.get(column))
                        .any(|c| c.value.contains('%'));
                    let sample = if has_pct_sign { "100%" } else { "100" };
                    let sample_w = measurer.measure_text_width(sample);
                    frame
                        .rows
                        .iter()
                        .filter_map(|r| r.get(column))
                        .map(|c| measurer.measure_text_width(&c.value))
                        .max()
                        .unwrap_or(0)
                        .max(sample_w)
                } else {
                    0
                };
                for row in &frame.rows {
                    cells.push(row.get(column).cloned().unwrap_or_default());
                    col_meta.push((has_icon, max_lbl_w, max_val_w));
                }
            }
            for (item, cell) in render_items.iter_mut().zip(&cells) {
                item.label = cell.label.clone();
                item.value = cell.value.clone();
                let ic_w = if cell.icon.is_empty() { 0 } else { icon_px + gap_px };
                let bar_extra = if cell.style == 5 && cell.pct.is_some() {
                    sys_bar_w + gap_px
                } else {
                    0
                };
                item.label_width = ic_w
                    + measurer.measure_text_width(&cell.label)
                    + if cell.label.is_empty() { 0 } else { gap_px };
                item.value_width = measurer.measure_text_width(&cell.value) + bar_extra;
                item.width = (item.label_width + item.value_width).max(dpi_s(cell.span as i32));
                sys_icons.push((cell.icon.clone(), cell.pct, cell.style));
            }
            let skipped = render_items.len();
            ordered = cells.into_iter().skip(skipped).collect::<Vec<_>>();
            col_meta = col_meta.into_iter().skip(skipped).collect();
            &ordered[..]
        } else {
            extras
        };
        for (i, cell) in extras.iter().enumerate() {
            let (col_has_icon, col_lbl_w, col_val_w) =
                col_meta.get(i).copied().unwrap_or((!cell.icon.is_empty(), 0, 0));
            let lw = if col_lbl_w > 0 {
                col_lbl_w + gap_px
            } else if cell.label.is_empty() {
                0
            } else {
                measurer.measure_text_width(&cell.label) + gap_px
            };
            let vw = measurer.measure_text_width(&cell.value).max(col_val_w);
            let timer_str = if cell.style == 1 && !cell.timer.is_empty() {
                format!("· {}", cell.timer)
            } else {
                cell.timer.clone()
            };
            let tw = if timer_str.is_empty() {
                0
            } else {
                measurer.measure_text_width(&timer_str) + gap_px
            };
            let content_w = if cell.label.is_empty()
                && cell.value.is_empty()
                && cell.icon.is_empty()
                && cell.timer.is_empty()
            {
                0
            } else {
                (if col_has_icon { icon_px + gap_px } else { 0 })
                    + (if cell.style == 3 { dpi_s(11) } else { 0 })
                    + lw
                    + vw
                    + (if cell.style == 2 && cell.pct.is_some() {
                        bar_w + gap_px
                    } else {
                        0
                    })
                    + tw
                    + (if cell.style == 4 { dpi_s(8) } else { dpi_s(2) })
            };
            let width = dpi_s(cell.span as i32).max(content_w);
            render_items.push(crate::panel_layout::PanelRenderItem {
                id: tm_core::CommonDisplayItem::Plugin(format!("native/{i}")),
                label: cell.label.clone(),
                value: cell.value.clone(),
                label_color: fg,
                value_color: fg,
                is_custom_draw: true,
                is_double_line_exclusive: cell.span == 0 && cell.single_line,
                draw_resource_graph: false,
                resource_graph_ratio: None,
                plugin_indices: None,
                width,
                label_width: 0,
                value_width: width,
            });
        }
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
        self.apply_window_bounds_and_backdrop(rect, surf_w, surf_h, dark, cfg);

        if let Some(mut surf) = LayeredSurface::new(surf_w, surf_h) {
            // Paint DeskKeep-aligned window_bg:
            // - Plain (Solid): opaque #1A1C1E (dark) / #F9F9FC (light)
            // - Acrylic (Off / Light / Full): premultiplied #121416 / #F9F9FC @ tint_opacity%
            // - Mica: 0x0000_0000 transparent pass-through so native Win11 Mica shines unsmothered
            let bg_rgb = pal.window_bg.to_colorref();
            surf.clear_premul_rgba(bg_rgb.r(), bg_rgb.g(), bg_rgb.b(), pal.window_bg.alpha_u8());

            let y_offset = ((surf_h - self.plan.height) / 2).max(0);
            let value_right_align = cfg.taskbar.value_right_align;
            let muted_col = pal.text_muted.to_colorref();
            let bar_track_col = if dark {
                ColorRef::from_rgb(255, 255, 255)
            } else {
                ColorRef::from_rgb(0, 0, 0)
            };
            let bar_track_alpha: u8 = if dark { 42 } else { 36 };
            let pill_col = pal.control_hover.to_colorref();
            let pill_alpha = pal.control_hover.alpha_u8().max(32);

            let mut sys_idx = 0usize;
            for placed in &self.plan.items {
                let px = placed.x;
                let py = placed.y + y_offset;
                let pw = placed.width;
                let ph = placed.height;

                if let tm_core::CommonDisplayItem::Plugin(id) = &placed.item.id
                    && let Some(i) = id
                        .strip_prefix("native/")
                        .and_then(|x| x.parse::<usize>().ok())
                    && let Some(cell) = extras.get(i)
                {
                    if cell.label.is_empty()
                        && cell.value.is_empty()
                        && cell.icon.is_empty()
                        && cell.timer.is_empty()
                    {
                        continue;
                    }
                    let (col_has_icon, col_lbl_w, col_val_w) =
                        col_meta.get(i).copied().unwrap_or((!cell.icon.is_empty(), 0, 0));
                    let health_col = |pct: u8| pal.health(pct).to_colorref();
                    let mut x = px + if cell.style == 4 { dpi_s(4) } else { 0 };
                    if cell.style == 4 {
                        for y in 0..ph {
                            let r = (ph / 2) as f32;
                            let inset =
                                (r - (r * r - (y as f32 - r).powi(2)).max(0.).sqrt()) as i32;
                            surf.fill_rect_rgba(
                                px + inset,
                                py + y,
                                pw - 2 * inset,
                                1,
                                pill_col,
                                pill_alpha,
                            );
                        }
                    }
                    if col_has_icon {
                        let n = icon_px.min(ph.saturating_sub(1)).max(1);
                        if !cell.icon.is_empty()
                            && let Some(pixels) =
                                tm_engine::icons::raster(&cell.icon, dark, n as u32)
                        {
                            surf.blend_premul_bgra(&pixels, n, n, x, py + (ph - n) / 2);
                        }
                        x += icon_px + gap_px;
                    }
                    let muted = if cell.dim { muted_col } else { fg };
                    if cell.style == 3 {
                        let c = health_col(cell.pct.unwrap_or_default());
                        let dot_w = dpi_s(11);
                        surf.draw_text("●", x, py, dot_w, ph, font, c, SkinAlignment::Left);
                        x += dot_w;
                    }
                    let mono = (cell.fixed && cell.pct.is_some()).then(|| {
                        create_font_for_dpi(
                            &tm_core::FontInfo {
                                name: "Consolas".into(),
                                ..face.clone()
                            },
                            self.dpi,
                        )
                    });
                    let vf = mono.unwrap_or(font);
                    let mut m = GdiFontMeasurer::new(font);
                    let mut vm = GdiFontMeasurer::new(vf);
                    let lw = if col_lbl_w > 0 {
                        col_lbl_w + gap_px
                    } else if cell.label.is_empty() {
                        0
                    } else {
                        m.measure_text_width(&cell.label) + gap_px
                    };
                    let vw = vm.measure_text_width(&cell.value).max(col_val_w);
                    if !cell.label.is_empty() {
                        surf.draw_text(&cell.label, x, py, lw, ph, font, muted, SkinAlignment::Left);
                    }
                    x += lw;
                    surf.draw_text(
                        &cell.value,
                        x,
                        py,
                        vw,
                        ph,
                        vf,
                        fg,
                        if col_val_w > 0 {
                            SkinAlignment::Right
                        } else {
                            SkinAlignment::Left
                        },
                    );
                    x += vw + gap_px;
                    if cell.style == 2 && let Some(pct) = cell.pct {
                        let bh = dpi_s(5).clamp(4, 6);
                        let by = py + (ph - bh) / 2;
                        let rad = (bh as f32) * 0.5;
                        surf.fill_round_rect_rgba(x, by, bar_w, bh, rad, bar_track_col, bar_track_alpha);
                        let fill_w = ((bar_w * i32::from(pct) + 50) / 100)
                            .max(if pct > 0 { bh } else { 0 })
                            .min(bar_w);
                        if fill_w > 0 {
                            surf.fill_round_rect_rgba(x, by, fill_w, bh, rad, health_col(pct), 248);
                        }
                        x += bar_w + gap_px;
                    }
                    let timer = if cell.style == 1 && !cell.timer.is_empty() {
                        format!("· {}", cell.timer)
                    } else {
                        cell.timer.clone()
                    };
                    if !timer.is_empty() {
                        let rem = (px + pw - x).max(0);
                        if rem > 0 {
                            surf.draw_text(&timer, x, py, rem, ph, font, muted, SkinAlignment::Left);
                        }
                    }
                    drop(vm);
                    if let Some(f) = mono {
                        unsafe {
                            let _ = DeleteObject(HGDIOBJ(f.0));
                        }
                    }
                } else if placed.item.is_custom_draw {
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
                        surf.blend_premul_bgra(
                            &rendered.bgra_premul,
                            rendered.width,
                            rendered.height,
                            px,
                            py,
                        );
                    }
                } else {
                    let meta = sys_icons.get(sys_idx).cloned().unwrap_or_default();
                    sys_idx += 1;
                    let mut x_cur = px;
                    if !meta.0.is_empty() {
                        let n = icon_px.min(ph.saturating_sub(1)).max(1);
                        if let Some(pixels) = tm_engine::icons::raster(&meta.0, dark, n as u32) {
                            surf.blend_premul_bgra(&pixels, n, n, x_cur, py + (ph - n) / 2);
                        }
                        x_cur += icon_px + gap_px;
                    }
                    let text_lw = (placed.item.label_width - if meta.0.is_empty() { 0 } else { icon_px + gap_px }).max(0);
                    if text_lw > 0 && !placed.item.label.is_empty() {
                        surf.draw_text(
                            &placed.item.label,
                            x_cur,
                            py,
                            text_lw,
                            ph,
                            font,
                            placed.item.label_color,
                            SkinAlignment::Left,
                        );
                    }
                    x_cur += text_lw;
                    let has_inline_bar = meta.2 == 5 && meta.1.is_some();
                    let bar_reserve = if has_inline_bar { sys_bar_w + gap_px } else { 0 };
                    let vw = (px + pw - x_cur - bar_reserve).max(0);
                    if vw > 0 && !placed.item.value.is_empty() {
                        let align = if value_right_align {
                            SkinAlignment::Right
                        } else {
                            SkinAlignment::Left
                        };
                        surf.draw_text(
                            &placed.item.value,
                            x_cur,
                            py,
                            vw,
                            ph,
                            font,
                            placed.item.value_color,
                            align,
                        );
                    }
                    if has_inline_bar && let Some(pct) = meta.1 {
                        let bh = dpi_s(4).clamp(3, 5);
                        let bx = (px + pw - sys_bar_w).max(x_cur);
                        let by = py + (ph - bh) / 2;
                        let rad = (bh as f32) * 0.5;
                        let fill_col = pal.usage(pct).to_colorref();
                        surf.fill_round_rect_rgba(bx, by, sys_bar_w, bh, rad, bar_track_col, bar_track_alpha);
                        let fw = ((sys_bar_w * i32::from(pct) + 50) / 100)
                            .max(if pct > 0 { bh } else { 0 })
                            .min(sys_bar_w);
                        if fw > 0 {
                            surf.fill_round_rect_rgba(bx, by, fw, bh, rad, fill_col, 240);
                        }
                    } else if placed.item.draw_resource_graph
                        && let Some(ratio) = placed.item.resource_graph_ratio
                    {
                        let bw = ((pw as f32) * ratio.clamp(0.0, 1.0)).round() as i32;
                        let bh = dpi_s(3).max(2);
                        let rad = (bh as f32) * 0.5;
                        surf.fill_round_rect_rgba(
                            px,
                            py + ph - bh,
                            pw,
                            bh,
                            rad,
                            cfg.taskbar.status_bar_color,
                            110,
                        );
                        if bw > 0 {
                            let fill_col = pal.accent.to_colorref();
                            surf.fill_round_rect_rgba(px, py + ph - bh, bw, bh, rad, fill_col, 235);
                        }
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
                self.render_netspeed_graph(&mut surf, gx, py, gw, gh, cfg, &pal);
            }

            self.present_surface(surf);
        }

        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    fn apply_window_bounds_and_backdrop(
        &mut self,
        rect: tm_config::DockRect,
        surf_w: i32,
        surf_h: i32,
        dark: bool,
        cfg: &AppConfig,
    ) {
        let effective_layer = cfg.panel.window_layer;
        PANEL_DRAG.with(|d| {
            let mut st = d.borrow_mut();
            st.locked = cfg.panel.lock_position;
            st.desktop_pinned = effective_layer == WindowLayer::Desktop;
            st.win_size = (surf_w, surf_h);
        });

        let was_hidden = unsafe { !IsWindowVisible(self.hwnd).as_bool() };
        unsafe {
            let z_order = match effective_layer {
                WindowLayer::AlwaysOnTop => HWND_TOPMOST,
                WindowLayer::Normal => HWND_NOTOPMOST,
                WindowLayer::Desktop => HWND_BOTTOM,
            };
            if effective_layer != WindowLayer::AlwaysOnTop {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_NOTOPMOST),
                    rect.left,
                    rect.top,
                    surf_w,
                    surf_h,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
                );
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(z_order),
                rect.left,
                rect.top,
                surf_w,
                surf_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }
        self.visible = true;

        self.backdrop.sync(
            self.hwnd,
            dark,
            &cfg.appearance,
            cfg.panel.corner_radius,
            was_hidden,
        );
    }

    fn present_surface(&mut self, surf: LayeredSurface) {
        let presented = self.presenter.as_mut().is_some_and(|p| p.present(&surf));
        if presented {
            PANEL_SURFACE.with(|cell| {
                *cell.borrow_mut() = None;
            });
        } else {
            PANEL_SURFACE.with(|cell| {
                *cell.borrow_mut() = Some(surf);
            });
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
                let _ = UpdateWindow(self.hwnd);
            }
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
        pal: &FluentPalette,
    ) {
        if gw <= 2 || gh <= 2 || self.speed_history.is_empty() {
            return;
        }
        let max_bytes = cfg.taskbar.netspeed_figure_max_bytes().max(1024) as f32;
        let up_col = pal.green.to_colorref();
        let down_col = pal.accent_hi.to_colorref();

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
        PANEL_SURFACE.with(|cell| {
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

unsafe extern "system" fn panel_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_STYLECHANGING if wparam.0 as i32 == GWL_STYLE.0 && lparam.0 != 0 => {
            let ss = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
            ss.styleNew = (ss.styleNew & !BORDERLESS_STRIP) | WS_POPUP.0 | WS_THICKFRAME.0;
            LRESULT(0)
        }
        WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
        WM_NCACTIVATE => {
            unsafe {
                let _ = DefWindowProcW(hwnd, msg, wparam, LPARAM(-1));
            }
            LRESULT(1)
        }
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => LRESULT(0),
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED | WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            mark_backdrop_needs_refresh();
            if msg == WM_DISPLAYCHANGE {
                push_ui_event(UiEvent::DisplayConfigChanged);
            }
            push_ui_event(UiEvent::PanelPaint);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            PANEL_SURFACE.with(|cell| {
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
            push_ui_event(UiEvent::PanelDpiChanged(new_dpi.max(96)));
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            let desktop = PANEL_DRAG.with(|d| d.borrow().desktop_pinned);
            if desktop && lparam.0 != 0 {
                unsafe {
                    let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                    wp.hwndInsertAfter = HWND_BOTTOM;
                    wp.flags &= !SWP_NOZORDER;
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let can_drag = PANEL_DRAG.with(|d| !d.borrow().locked);
            if can_drag {
                let mut cur = POINT::default();
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetCursorPos(&mut cur);
                    let _ = GetWindowRect(hwnd, &mut wr);
                    let _ = SetCapture(hwnd);
                }
                PANEL_DRAG.with(|d| {
                    let mut st = d.borrow_mut();
                    st.dragging = true;
                    st.moved = false;
                    st.start_cursor = cur;
                    st.start_win_pos = (wr.left, wr.top);
                    st.win_size = ((wr.right - wr.left).max(24), (wr.bottom - wr.top).max(20));
                });
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let is_dragging = PANEL_DRAG.with(|d| d.borrow().dragging);
            if is_dragging {
                let mut cur = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut cur);
                }
                let monitors = enumerate_monitors();
                let (nx, ny, started_drag) = PANEL_DRAG.with(|d| {
                    let mut st = d.borrow_mut();
                    let dx = cur.x - st.start_cursor.x;
                    let dy = cur.y - st.start_cursor.y;
                    let was_moved = st.moved;
                    if dx.abs() > 3 || dy.abs() > 3 {
                        st.moved = true;
                    }
                    let raw_x = st.start_win_pos.0 + dx;
                    let raw_y = st.start_win_pos.1 + dy;
                    // Strictly clamp inside active monitor work area so HUD NEVER covers taskbar
                    // or drifts off the desktop.
                    let work = monitor_for_point(&monitors, cur.x, cur.y)
                        .map(|m| m.work_area)
                        .unwrap_or(tm_config::DockRect {
                            left: 0,
                            top: 0,
                            right: 1280,
                            bottom: 720,
                        });
                    let max_x = (work.right - st.win_size.0).max(work.left);
                    let max_y = (work.bottom - st.win_size.1).max(work.top);
                    (
                        raw_x.clamp(work.left, max_x),
                        raw_y.clamp(work.top, max_y),
                        !was_moved && st.moved,
                    )
                });
                if started_drag {
                    push_ui_event(UiEvent::PanelLeave);
                }
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                    );
                }
                return LRESULT(0);
            }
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
        WM_CAPTURECHANGED => {
            PANEL_DRAG.with(|d| {
                let mut st = d.borrow_mut();
                st.dragging = false;
                st.moved = false;
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (was_dragging, moved, new_pos, win_size) = PANEL_DRAG.with(|d| {
                let mut st = d.borrow_mut();
                let was = st.dragging;
                let mv = st.moved;
                let sz = st.win_size;
                st.dragging = false;
                st.moved = false;
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut wr);
                }
                (was, mv, (wr.left, wr.top), sz)
            });
            if was_dragging {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if moved {
                    let monitors = enumerate_monitors();
                    let cx = new_pos.0 + win_size.0 / 2;
                    let cy = new_pos.1 + win_size.1 / 2;
                    let mon = monitor_for_point(&monitors, cx, cy);
                    let (mon_id, rel_x, rel_y, work_w, work_h, mon_idx) = if let Some(m) = mon {
                        (
                            m.id.clone(),
                            (new_pos.0 - m.work_area.left).max(0),
                            (new_pos.1 - m.work_area.top).max(0),
                            m.work_area.width(),
                            m.work_area.height(),
                            m.index,
                        )
                    } else {
                        (String::new(), -1, -1, 0, 0, 0)
                    };
                    push_ui_event(UiEvent::PanelMoved {
                        x: new_pos.0,
                        y: new_pos.1,
                        monitor_id: mon_id,
                        rel_x,
                        rel_y,
                        work_w,
                        work_h,
                        monitor_index: mon_idx,
                    });
                    return LRESULT(0);
                }
            }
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

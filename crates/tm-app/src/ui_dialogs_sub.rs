//! Modern Direct2D Fluent secondary windows: Traffic History (KPI + List + Log/Linear Usage Bars
//! + Interactive 7-day Calendar Heatmap), Connection Details, and Plugin Details.
//!
//! Zero Win32 child controls and strictly scoped borrows eliminate all re-entrant `RefCell` crashes
//! in both RustyFiles Dock mode and Standalone independent mode.

use crate::dcomp::DCompPresenter;
use crate::fluent_ui::{
    BtnVariant, D2dPainter, FluentPalette, FluentUi, FrameInput, RectF, Rgba, TextAlign, TextStyle,
    UiState, blit_surface_to_hdc, copy_text_to_clipboard,
};
use crate::gdi_util::LayeredSurface;
use crate::ipc::to_wide_null;
use crate::ui_theme::{apply_window_appearance, handle_borderless_frame_msg};
use chrono::Datelike;
use std::cell::RefCell;
use tm_config::{AppConfig, AppearanceConfig, LookConfig};
use tm_core::{
    HistoryTrafficFile, HistoryTrafficViewType, format_speed, kbytes_to_string,
};
use tm_metrics::AdapterConnectionDetail;
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HWND_TOP, IsWindow,
    PostMessageW, RegisterClassW, SW_SHOW, SWP_NOMOVE, SetForegroundWindow, SetWindowPos,
    ShowWindow, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW, WS_POPUP, WS_THICKFRAME,
};
use windows::core::PCWSTR;

const HISTORY_CLASS: &str = "TrafficMonitorFluentHistoryWnd";
const CONN_CLASS: &str = "TrafficMonitorFluentConnWnd";
const PLUGIN_DETAILS_CLASS: &str = "TrafficMonitorFluentPluginDetWnd";
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

fn signed_lo_hi(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn month_name(m: u32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

fn format_uptime(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{d}d {h:02}h {m:02}m {s:02}s")
    } else if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

fn post_close(hwnd: HWND) {
    if !hwnd.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn invalidate(hwnd: HWND) {
    if !hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)).as_bool() } {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

// ======================= TRAFFIC HISTORY WINDOW =======================

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HistoryMode {
    Split,
    List,
    Calendar,
}

pub struct HistoryState {
    pub hwnd: HWND,
    pub dpi: i32,
    pub dark: bool,
    pub appearance: AppearanceConfig,
    pub adapter_label: String,
    pub mode: HistoryMode,
    pub view_type: HistoryTrafficViewType,
    pub use_log_scale: bool,
    pub sunday_first: bool,
    pub cal_year: i32,
    pub cal_month: u32,
    pub history_cache: HistoryTrafficFile,
    pub hovered_day: Option<(i32, u32, u32, u64, u64, u64)>,
    pub ui: UiState,
}

thread_local! {
    static HISTORY_STATE: RefCell<Option<HistoryState>> = const { RefCell::new(None) };
    static HISTORY_DCOMP: RefCell<Option<DCompPresenter>> = const { RefCell::new(None) };
    static CONN_DCOMP: RefCell<Option<DCompPresenter>> = const { RefCell::new(None) };
    static PLUGIN_DETAILS_DCOMP: RefCell<Option<DCompPresenter>> = const { RefCell::new(None) };
}

fn format_history_adapter_label(cfg: &AppConfig) -> String {
    if cfg.connection.select_all {
        "All Connections".to_string()
    } else if cfg.connection.auto_select || cfg.connection.connection_name.trim().is_empty() {
        "Active Connection".to_string()
    } else {
        cfg.connection.connection_name.clone()
    }
}

pub fn open_or_focus_history(history: &HistoryTrafficFile, cfg: &AppConfig, look: &LookConfig) {
    let eff = cfg.effective_look(look);
    let existing = HISTORY_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.hwnd))
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        HISTORY_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut()
                && let Some(st) = g.as_mut()
            {
                st.dark = eff.is_dark();
                st.appearance = cfg.appearance.clone();
                st.adapter_label = format_history_adapter_label(cfg);
                st.history_cache = history.clone();
            }
        });
        apply_window_appearance(hwnd, eff.is_dark(), &cfg.appearance);
        invalidate(hwnd);
        if !cfg!(test) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(HISTORY_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(history_wnd_proc),
            hInstance: hinst.into(),
            hIcon: crate::gdi_util::load_app_icon(32, true).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("Traffic History");
        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_THICKFRAME,
            160,
            100,
            740,
            580,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        crate::gdi_util::apply_window_app_icon(hwnd);
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(740), s(580), SWP_NOMOVE);
        let presenter = DCompPresenter::create(hwnd, s(740), s(580));
        HISTORY_DCOMP.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = presenter;
            }
        });
        apply_window_appearance(hwnd, eff.is_dark(), &cfg.appearance);

        let today = history.today_date();
        let adapter_label = format_history_adapter_label(cfg);
        let st = HistoryState {
            hwnd,
            dpi,
            dark: eff.is_dark(),
            appearance: cfg.appearance.clone(),
            adapter_label,
            mode: HistoryMode::Split,
            view_type: cfg.history.view_type,
            use_log_scale: cfg.history.use_log_scale,
            sunday_first: cfg.history.sunday_first,
            cal_year: today.year(),
            cal_month: today.month(),
            history_cache: history.clone(),
            hovered_day: None,
            ui: UiState::default(),
        };
        HISTORY_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(st);
            }
        });
        invalidate(hwnd);
        if !cfg!(test) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn update_history_window(history: &HistoryTrafficFile) {
    let hwnd = HISTORY_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.history_cache = history.clone();
            return Some(st.hwnd);
        }
        None
    });
    // Invalidate AFTER dropping the RefCell borrow — zero re-entrancy possible.
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

pub fn refresh_secondary_appearance(cfg: &AppConfig, look: &LookConfig) {
    let eff = cfg.effective_look(look);
    let dark = eff.is_dark();
    let hist_update = HISTORY_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            let dwm_changed = st.dark != dark
                || st.appearance.material != cfg.appearance.material
                || st.appearance.acrylic_blur != cfg.appearance.acrylic_blur;
            st.dark = dark;
            st.appearance = cfg.appearance.clone();
            st.adapter_label = format_history_adapter_label(cfg);
            return Some((st.hwnd, dwm_changed));
        }
        None
    });
    if let Some((h, dwm_changed)) = hist_update {
        if dwm_changed {
            apply_window_appearance(h, dark, &cfg.appearance);
        }
        invalidate(h);
    }
    let conn_update = CONN_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            let dwm_changed = st.dark != dark
                || st.appearance.material != cfg.appearance.material
                || st.appearance.acrylic_blur != cfg.appearance.acrylic_blur;
            st.dark = dark;
            st.appearance = cfg.appearance.clone();
            return Some((st.hwnd, dwm_changed));
        }
        None
    });
    if let Some((h, dwm_changed)) = conn_update {
        if dwm_changed {
            apply_window_appearance(h, dark, &cfg.appearance);
        }
        invalidate(h);
    }
}

fn bar_ratio(kb: u64, max_kb: u64, use_log: bool) -> f32 {
    if kb == 0 || max_kb == 0 {
        return 0.0;
    }
    if use_log {
        let num = (kb as f64 + 1.0).ln();
        let den = (max_kb as f64 + 1.0).ln().max(1.0);
        (num / den).clamp(0.04, 1.0) as f32
    } else {
        (kb as f64 / max_kb as f64).clamp(0.03, 1.0) as f32
    }
}

fn traffic_tier_color(kb: u64, pal: &FluentPalette) -> Rgba {
    const GB: u64 = 1024 * 1024;
    if kb >= 25 * GB {
        pal.amber
    } else if kb >= 5 * GB {
        pal.green
    } else {
        pal.accent_hi
    }
}

fn heatmap_cell_bg(kb: u64, pal: &FluentPalette) -> Rgba {
    const GB: u64 = 1024 * 1024;
    if kb == 0 {
        if pal.dark {
            Rgba::hex(0xFFFFFF, 0.045)
        } else {
            Rgba::hex(0x000000, 0.045)
        }
    } else if kb < GB {
        pal.accent.with_alpha(if pal.dark { 0.24 } else { 0.18 })
    } else if kb < 5 * GB {
        pal.accent.with_alpha(if pal.dark { 0.48 } else { 0.36 })
    } else if kb < 20 * GB {
        pal.accent_hi.with_alpha(if pal.dark { 0.72 } else { 0.58 })
    } else {
        pal.amber.with_alpha(0.86)
    }
}

/// Renders the Traffic History window UI to a `LayeredSurface`. Returns `true` if user requested Close.
pub fn render_history_frame(
    st: &mut HistoryState,
    surf: &mut LayeredSurface,
    input: FrameInput,
) -> bool {
    let scale = st.dpi.max(96) as f32 / 96.0;
    let w = surf.width as f32 / scale;
    let h = surf.height as f32 / scale;
    let pal = FluentPalette::resolve(st.dark, &st.appearance);
    let mut want_close = false;

    let all_records = st.history_cache.all_records();
    let today_kb = st.history_cache.today_traffic().total_kb();
    let today = st.history_cache.today_date();
    let seven_day_kb: u64 = all_records
        .iter()
        .filter(|r| {
            r.naive_date()
                .is_some_and(|d| (today - d).num_days().clamp(0, 9999) < 7)
        })
        .map(|r| r.total_kb())
        .sum();
    let this_month_kb: u64 = all_records
        .iter()
        .filter(|r| r.year == today.year() && r.month == today.month())
        .map(|r| r.total_kb())
        .sum();
    let peak_kb: u64 = all_records.iter().map(|r| r.total_kb()).max().unwrap_or(0);

    let rows = st.history_cache.aggregate(st.view_type, st.sunday_first);
    let max_row_kb = rows.iter().map(|r| r.total_kb).max().unwrap_or(1).max(1);
    let cal_grid = st
        .history_cache
        .calendar_month(st.cal_year, st.cal_month, st.sunday_first);
    let cal_month_total: u64 = cal_grid
        .iter()
        .flatten()
        .filter(|c| c.day > 0)
        .map(|c| c.total_kb)
        .sum();

    st.hovered_day = None;
    D2dPainter::with_surface(surf, st.dpi, pal.window_bg, |p| {
        let mut ui = FluentUi::new(p, &pal, &mut st.ui, input);
        let pad = 16.0;

        // Top Header Band
        ui.p.fill_rect(RectF::new(0.0, 0.0, w, 48.0), pal.header_bg);
        ui.divider(0.0, 48.0, w);
        ui.p.draw_text(
            "Traffic History",
            RectF::new(pad, 10.0, 140.0, 28.0),
            TextStyle::Title,
            TextAlign::Left,
            pal.text,
        );
        let badge_r = RectF::new(pad + 132.0, 13.0, 190.0, 22.0);
        ui.p.fill_rounded(badge_r, 5.0, pal.control);
        ui.p.stroke_rounded(badge_r, 5.0, 1.0, pal.border);
        ui.p.draw_text(
            &st.adapter_label,
            badge_r.inset(8.0, 0.0),
            TextStyle::Small,
            TextAlign::Center,
            pal.text_muted,
        );
        if ui.button(RectF::new(w - pad - 68.0, 11.0, 68.0, 26.0), "Close", BtnVariant::Secondary) {
            want_close = true;
        }

        // KPI Summary Row (4 compact cards)
        let kpi_y = 60.0;
        let kpi_h = 56.0;
        let gap = 10.0;
        let card_w = (w - pad * 2.0 - gap * 3.0) / 4.0;
        let kpis = [
            ("Today", kbytes_to_string(today_kb), pal.text),
            ("7-Day Total", kbytes_to_string(seven_day_kb), pal.text),
            ("This Month", kbytes_to_string(this_month_kb), pal.text),
            ("Peak Day", kbytes_to_string(peak_kb), pal.amber),
        ];
        for (i, (lbl, val, col)) in kpis.iter().enumerate() {
            let kr = RectF::new(pad + i as f32 * (card_w + gap), kpi_y, card_w, kpi_h);
            ui.p.fill_rounded(kr, 7.0, pal.surface);
            ui.p.stroke_rounded(kr, 7.0, 1.0, pal.border);
            ui.p.draw_text(
                lbl,
                RectF::new(kr.x + 12.0, kr.y + 8.0, kr.w - 24.0, 15.0),
                TextStyle::Small,
                TextAlign::Left,
                pal.text_muted,
            );
            ui.p.draw_text(
                val,
                RectF::new(kr.x + 12.0, kr.y + 25.0, kr.w - 24.0, 24.0),
                TextStyle::KpiValue,
                TextAlign::Left,
                *col,
            );
        }

        // Controls Bar
        let ctrl_y = kpi_y + kpi_h + 12.0;
        let ctrl_h = 28.0;
        let mode_idx = match st.mode {
            HistoryMode::Split => 0,
            HistoryMode::List => 1,
            HistoryMode::Calendar => 2,
        };
        if let Some(m) = ui.segmented(
            RectF::new(pad, ctrl_y, 166.0, ctrl_h),
            &["Split", "List", "Calendar"],
            mode_idx,
        ) {
            st.mode = match m {
                1 => HistoryMode::List,
                2 => HistoryMode::Calendar,
                _ => HistoryMode::Split,
            };
            ui.ui.scroll_y = 0.0;
        }
        if st.mode != HistoryMode::Calendar
            && let Some(p_idx) = ui.segmented(
                RectF::new(pad + 176.0, ctrl_y, 246.0, ctrl_h),
                &["Day", "Week", "Month", "Qtr", "Year"],
                st.view_type.as_i32().clamp(0, 4) as usize,
            )
        {
            st.view_type = HistoryTrafficViewType::from_i32(p_idx as i32);
            ui.ui.scroll_y = 0.0;
        }
        if st.mode != HistoryMode::Calendar
            && let Some(s_idx) = ui.segmented(
                RectF::new(w - pad - 208.0, ctrl_y, 102.0, ctrl_h),
                &["Log", "Linear"],
                if st.use_log_scale { 0 } else { 1 },
            )
        {
            st.use_log_scale = s_idx == 0;
        }
        let sun_r = RectF::new(w - pad - 98.0, ctrl_y, 98.0, ctrl_h);
        if ui.inline_toggle(sun_r, "Sun 1st", st.sunday_first) {
            st.sunday_first = !st.sunday_first;
        }

        // Main Content Band
        let body_y = ctrl_y + ctrl_h + 12.0;
        let body_h = (h - body_y - pad).max(120.0);

        let (list_rect, cal_rect) = match st.mode {
            HistoryMode::Split => {
                let cal_w = 248.0;
                let list_w = (w - pad * 2.0 - cal_w - 12.0).max(200.0);
                (
                    Some(RectF::new(pad, body_y, list_w, body_h)),
                    Some(RectF::new(pad + list_w + 12.0, body_y, cal_w, body_h)),
                )
            }
            HistoryMode::List => (Some(RectF::new(pad, body_y, w - pad * 2.0, body_h)), None),
            HistoryMode::Calendar => (None, Some(RectF::new(pad, body_y, w - pad * 2.0, body_h))),
        };

        // List Table with Proportional Usage Bars
        if let Some(lr) = list_rect {
            ui.p.fill_rounded(lr, 8.0, pal.surface);
            ui.p.stroke_rounded(lr, 8.0, 1.0, pal.border);

            let hdr_h = 28.0;
            let cx_period = lr.x + 12.0;
            let bar_col_w = if lr.w > 540.0 { 112.0 } else { 68.0 };
            let num_w = if lr.w > 540.0 { 86.0 } else { 66.0 };
            let cx_bar = lr.right() - bar_col_w - 14.0;
            let cx_tot = cx_bar - num_w - 8.0;
            let cx_dn = cx_tot - num_w - 6.0;
            let cx_up = cx_dn - num_w - 6.0;
            let period_w = (cx_up - cx_period - 4.0).max(86.0);

            ui.p.draw_text("Period", RectF::new(cx_period, lr.y, period_w, hdr_h), TextStyle::Small, TextAlign::Left, pal.text_muted);
            ui.p.draw_text("Upload", RectF::new(cx_up, lr.y, num_w, hdr_h), TextStyle::Small, TextAlign::Right, pal.text_muted);
            ui.p.draw_text("Download", RectF::new(cx_dn, lr.y, num_w, hdr_h), TextStyle::Small, TextAlign::Right, pal.text_muted);
            ui.p.draw_text("Total", RectF::new(cx_tot, lr.y, num_w, hdr_h), TextStyle::Small, TextAlign::Right, pal.text_muted);
            ui.p.draw_text("Usage", RectF::new(cx_bar, lr.y, bar_col_w, hdr_h), TextStyle::Small, TextAlign::Left, pal.text_muted);
            ui.divider(lr.x + 1.0, lr.y + hdr_h, lr.w - 2.0);

            let viewport = RectF::new(lr.x + 1.0, lr.y + hdr_h + 1.0, lr.w - 2.0, (lr.h - hdr_h - 2.0).max(1.0));
            let row_h = 30.0;
            let content_h = rows.len() as f32 * row_h;
            ui.ui.max_scroll = (content_h - viewport.h).max(0.0);
            ui.ui.scroll_y = ui.ui.scroll_y.clamp(0.0, ui.ui.max_scroll);

            ui.p.push_clip(viewport);
            let track = if pal.dark {
                Rgba::hex(0xFFFFFF, 0.10)
            } else {
                Rgba::hex(0x000000, 0.08)
            };
            for (idx, row) in rows.iter().enumerate() {
                let ry = viewport.y + idx as f32 * row_h - ui.ui.scroll_y;
                if ry + row_h < viewport.y || ry > viewport.bottom() {
                    continue;
                }
                let rr = RectF::new(viewport.x, ry, viewport.w, row_h);
                if rr.contains(ui.ui.mouse_x, ui.ui.mouse_y) && viewport.contains(ui.ui.mouse_x, ui.ui.mouse_y) {
                    ui.p.fill_rect(rr, pal.control);
                }
                let up = if row.mixed { "—".to_string() } else { kbytes_to_string(row.up_kb) };
                let dn = if row.mixed { "—".to_string() } else { kbytes_to_string(row.down_kb) };
                let tot = kbytes_to_string(row.total_kb);
                let is_peak = row.total_kb == peak_kb && peak_kb > 0;
                ui.p.draw_text(&row.label, RectF::new(cx_period, ry, period_w, row_h), TextStyle::MonoBold, TextAlign::Left, pal.text);
                ui.p.draw_text(&up, RectF::new(cx_up, ry, num_w, row_h), TextStyle::MonoSmall, TextAlign::Right, pal.text_muted);
                ui.p.draw_text(&dn, RectF::new(cx_dn, ry, num_w, row_h), TextStyle::MonoSmall, TextAlign::Right, pal.text_muted);
                ui.p.draw_text(
                    &tot,
                    RectF::new(cx_tot, ry, num_w, row_h),
                    TextStyle::MonoBold,
                    TextAlign::Right,
                    if is_peak { pal.amber } else { pal.text },
                );
                let frac = bar_ratio(row.total_kb, max_row_kb, st.use_log_scale);
                ui.p.draw_pill_bar(
                    RectF::new(cx_bar, ry + (row_h - 6.0) * 0.5, bar_col_w - 4.0, 6.0),
                    frac,
                    track,
                    traffic_tier_color(row.total_kb, &pal),
                );
                ui.divider(viewport.x + 8.0, ry + row_h - 0.5, viewport.w - 16.0);
            }
            ui.p.pop_clip();
            ui.draw_scrollbar(viewport, content_h, ui.ui.scroll_y);
        }

        // 7-Column Calendar Heatmap Card
        if let Some(cr) = cal_rect {
            ui.p.fill_rounded(cr, 8.0, pal.surface);
            ui.p.stroke_rounded(cr, 8.0, 1.0, pal.border);

            let top_y = cr.y + 10.0;
            if ui.button(RectF::new(cr.x + 10.0, top_y, 24.0, 24.0), "<", BtnVariant::Ghost) {
                if st.cal_month <= 1 {
                    st.cal_year -= 1;
                    st.cal_month = 12;
                } else {
                    st.cal_month -= 1;
                }
            }
            let title = format!("{} {}", month_name(st.cal_month), st.cal_year);
            ui.p.draw_text(
                &title,
                RectF::new(cr.x + 36.0, top_y, (cr.w - 138.0).max(80.0), 24.0),
                TextStyle::ControlBold,
                TextAlign::Left,
                pal.text,
            );
            if ui.button(RectF::new(cr.right() - 102.0, top_y, 24.0, 24.0), ">", BtnVariant::Ghost) {
                if st.cal_month >= 12 {
                    st.cal_year += 1;
                    st.cal_month = 1;
                } else {
                    st.cal_month += 1;
                }
            }
            ui.p.draw_text(
                &kbytes_to_string(cal_month_total),
                RectF::new(cr.right() - 78.0, top_y, 68.0, 24.0),
                TextStyle::MonoBold,
                TextAlign::Right,
                pal.accent_hi,
            );

            let days_hdr = if st.sunday_first {
                ["S", "M", "T", "W", "T", "F", "S"]
            } else {
                ["M", "T", "W", "T", "F", "S", "S"]
            };
            let grid_pad = 12.0;
            let cell_gap = 4.0;
            let grid_w = cr.w - grid_pad * 2.0;
            let cell_w = (grid_w - cell_gap * 6.0) / 7.0;
            let cell_h = if st.mode == HistoryMode::Calendar { 44.0 } else { 30.0 };
            let hdr_y = top_y + 34.0;

            for (col, d) in days_hdr.iter().enumerate() {
                let cx = cr.x + grid_pad + col as f32 * (cell_w + cell_gap);
                ui.p.draw_text(d, RectF::new(cx, hdr_y, cell_w, 18.0), TextStyle::Small, TextAlign::Center, pal.text_faint);
            }

            let cells_y = hdr_y + 22.0;
            for (r_idx, week) in cal_grid.iter().enumerate() {
                for (c_idx, cell) in week.iter().enumerate() {
                    if cell.day == 0 {
                        continue;
                    }
                    let cx = cr.x + grid_pad + c_idx as f32 * (cell_w + cell_gap);
                    let cy = cells_y + r_idx as f32 * (cell_h + cell_gap);
                    let cell_r = RectF::new(cx, cy, cell_w, cell_h);
                    let bg = heatmap_cell_bg(cell.total_kb, &pal);
                    ui.p.fill_rounded(cell_r, 5.0, bg);

                    let is_today = st.cal_year == today.year()
                        && st.cal_month == today.month()
                        && cell.day == today.day();
                    let hov = cell_r.contains(ui.ui.mouse_x, ui.ui.mouse_y);
                    if hov {
                        st.hovered_day = Some((
                            st.cal_year,
                            st.cal_month,
                            cell.day,
                            cell.up_kb,
                            cell.down_kb,
                            cell.total_kb,
                        ));
                        ui.p.stroke_rounded(cell_r, 5.0, 1.5, pal.text);
                    } else if is_today {
                        ui.p.stroke_rounded(cell_r, 5.0, 1.5, pal.accent_hi);
                    }
                    let dark_on_bright = cell.total_kb >= 5 * 1024 * 1024;
                    let txt_col = if dark_on_bright {
                        Rgba::hex(0x10141A, 1.0)
                    } else if cell.total_kb > 0 {
                        pal.text
                    } else {
                        pal.text_muted
                    };
                    if st.mode == HistoryMode::Calendar {
                        ui.p.draw_text(
                            &cell.day.to_string(),
                            RectF::new(cx, cy + 4.0, cell_w, 16.0),
                            TextStyle::MonoBold,
                            TextAlign::Center,
                            txt_col,
                        );
                        if cell.total_kb > 0 {
                            ui.p.draw_text(
                                &kbytes_to_string(cell.total_kb),
                                RectF::new(cx + 2.0, cy + 21.0, cell_w - 4.0, 16.0),
                                TextStyle::MonoSmall,
                                TextAlign::Center,
                                txt_col,
                            );
                        }
                    } else {
                        ui.p.draw_text(
                            &cell.day.to_string(),
                            cell_r,
                            TextStyle::MonoSmall,
                            TextAlign::Center,
                            txt_col,
                        );
                    }
                }
            }

            // Hover Detail / Legend Footer inside Calendar card
            let foot_y = cr.bottom() - 34.0;
            if let Some((y, m, d, up, dn, tot)) = st.hovered_day {
                let txt = format!(
                    "{y:04}-{m:02}-{d:02} · {} (↑{} ↓{})",
                    kbytes_to_string(tot),
                    kbytes_to_string(up),
                    kbytes_to_string(dn),
                );
                ui.p.draw_text(
                    &txt,
                    RectF::new(cr.x + 10.0, foot_y, cr.w - 20.0, 22.0),
                    TextStyle::MonoSmall,
                    TextAlign::Center,
                    pal.text,
                );
            } else {
                ui.p.draw_text("<1 GB", RectF::new(cr.x + 12.0, foot_y, 44.0, 20.0), TextStyle::Small, TextAlign::Left, pal.text_faint);
                let swatches = [0u64, 512 * 1024, 2 * 1024 * 1024, 10 * 1024 * 1024, 25 * 1024 * 1024];
                let sw_x0 = cr.x + cr.w * 0.5 - 32.0;
                for (i, kb) in swatches.iter().enumerate() {
                    ui.p.fill_rounded(
                        RectF::new(sw_x0 + i as f32 * 14.0, foot_y + 5.0, 10.0, 10.0),
                        2.5,
                        heatmap_cell_bg(*kb, &pal),
                    );
                }
                ui.p.draw_text(">20 GB", RectF::new(cr.right() - 56.0, foot_y, 44.0, 20.0), TextStyle::Small, TextAlign::Right, pal.text_faint);
            }
        }
    });

    want_close
}

fn handle_history_mouse(hwnd: HWND, input: FrameInput) {
    let want_close = HISTORY_STATE.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else {
            return false;
        };
        let Some(st) = g.as_mut() else {
            return false;
        };
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut r);
        }
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);
        let Some(mut surf) = LayeredSurface::new(w, h) else {
            return false;
        };
        render_history_frame(st, &mut surf, input)
    });
    if want_close {
        post_close(hwnd);
    } else {
        invalidate(hwnd);
    }
}

unsafe extern "system" fn history_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let cur_dpi = HISTORY_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.dpi))
            .unwrap_or(96)
    });
    if let Some(res) = handle_borderless_frame_msg(hwnd, msg, wparam, lparam, cur_dpi, 48.0, 260.0)
    {
        return res;
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let w = (r.right - r.left).max(1);
            let h = (r.bottom - r.top).max(1);
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && let Some(mut surf) = LayeredSurface::new(w, h)
                {
                    let _ = render_history_frame(st, &mut surf, FrameInput::default());
                    let presented = HISTORY_DCOMP.with(|dc| {
                        dc.try_borrow_mut()
                            .ok()
                            .and_then(|mut p| p.as_mut().map(|pr| pr.present(&surf)))
                            .unwrap_or(false)
                    });
                    if !presented {
                        blit_surface_to_hdc(&surf, hdc);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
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
            let (px, py) = signed_lo_hi(lparam);
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.ui.mouse_x = -1000.0;
                    st.ui.mouse_y = -1000.0;
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (px, py) = signed_lo_hi(lparam);
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = true;
                }
            });
            handle_history_mouse(
                hwnd,
                FrameInput {
                    pressed: true,
                    ..Default::default()
                },
            );
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (px, py) = signed_lo_hi(lparam);
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = false;
                }
            });
            handle_history_mouse(
                hwnd,
                FrameInput {
                    clicked: true,
                    ..Default::default()
                },
            );
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.ui.scroll_y =
                        (st.ui.scroll_y - (delta as f32 / 120.0) * 48.0).clamp(0.0, st.ui.max_scroll);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            post_close(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as i32;
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.dpi = dpi.max(96);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            HISTORY_DCOMP.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ======================= CONNECTION DETAILS WINDOW =======================

pub struct ConnDetailsState {
    pub hwnd: HWND,
    pub dpi: i32,
    pub dark: bool,
    pub appearance: AppearanceConfig,
    pub details: Vec<AdapterConnectionDetail>,
    pub selected_idx: usize,
    pub copied_notice: u8,
    pub ui: UiState,
}

thread_local! {
    static CONN_STATE: RefCell<Option<ConnDetailsState>> = const { RefCell::new(None) };
}

pub fn open_or_focus_connection_details(
    details: &[AdapterConnectionDetail],
    cfg: &AppConfig,
    look: &LookConfig,
) {
    let eff = cfg.effective_look(look);
    let existing = CONN_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.hwnd))
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        CONN_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut()
                && let Some(st) = g.as_mut()
            {
                st.dark = eff.is_dark();
                st.appearance = cfg.appearance.clone();
                st.details = details.to_vec();
                if st.selected_idx >= st.details.len() {
                    st.selected_idx = 0;
                }
            }
        });
        apply_window_appearance(hwnd, eff.is_dark(), &cfg.appearance);
        invalidate(hwnd);
        if !cfg!(test) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(CONN_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(conn_wnd_proc),
            hInstance: hinst.into(),
            hIcon: crate::gdi_util::load_app_icon(32, true).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("Connection Details");
        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_THICKFRAME,
            190,
            120,
            580,
            510,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        crate::gdi_util::apply_window_app_icon(hwnd);
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(580), s(510), SWP_NOMOVE);
        let presenter = DCompPresenter::create(hwnd, s(580), s(510));
        CONN_DCOMP.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = presenter;
            }
        });
        apply_window_appearance(hwnd, eff.is_dark(), &cfg.appearance);

        // Auto-select first connected adapter if available.
        let initial_idx = details
            .iter()
            .position(|d| d.info.is_up || d.info.is_up)
            .unwrap_or(0);
        let st = ConnDetailsState {
            hwnd,
            dpi,
            dark: eff.is_dark(),
            appearance: cfg.appearance.clone(),
            details: details.to_vec(),
            selected_idx: initial_idx,
            copied_notice: 0,
            ui: UiState::default(),
        };
        CONN_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(st);
            }
        });
        invalidate(hwnd);
        if !cfg!(test) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn update_connection_details(details: &[AdapterConnectionDetail]) {
    let hwnd = CONN_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut()
            && let Some(st) = g.as_mut()
        {
            st.details = details.to_vec();
            if st.selected_idx >= st.details.len() {
                st.selected_idx = 0;
            }
            if st.copied_notice > 0 {
                st.copied_notice -= 1;
            }
            return Some(st.hwnd);
        }
        None
    });
    if let Some(h) = hwnd {
        invalidate(h);
    }
}

fn conn_summary_rows(d: &AdapterConnectionDetail) -> Vec<(&'static str, String)> {
    let ipv4 = if d.info.ipv4_addresses.is_empty() {
        "—".to_string()
    } else {
        d.info.ipv4_addresses.join(", ")
    };
    let ipv6 = if d.info.ipv6_addresses.is_empty() {
        "—".to_string()
    } else {
        d.info.ipv6_addresses.join(", ")
    };
    let gw = if d.gateways.is_empty() {
        "—".to_string()
    } else {
        d.gateways.join(", ")
    };
    let link = if d.info.link_speed_bps >= 1_000_000_000 {
        format!("{:.1} Gbps", d.info.link_speed_bps as f64 / 1e9)
    } else if d.info.link_speed_bps > 0 {
        format!("{} Mbps", d.info.link_speed_bps / 1_000_000)
    } else {
        "0 Mbps".to_string()
    };
    vec![
        ("Interface Name", d.info.name.clone()),
        ("Friendly Name", d.info.friendly_name.clone()),
        ("Description", d.info.description.clone()),
        ("Status", (if d.info.is_up { "Up" } else { "Down" }).to_string()),
        ("Hardware Adapter", if d.info.is_hardware { "Yes" } else { "Virtual" }.into()),
        ("MAC Address", if d.info.mac_address.is_empty() { "—".into() } else { d.info.mac_address.clone() }),
        ("Link Speed", link),
        ("IPv4 Address", ipv4),
        ("IPv6 Address", ipv6),
        ("Default Gateway", gw),
        (
            "Session Sent / Recv",
            format!(
                "{} / {}",
                kbytes_to_string(d.bytes_sent_session / 1024),
                kbytes_to_string(d.bytes_recv_session / 1024)
            ),
        ),
        (
            "Total Sent / Recv",
            format!(
                "{} / {}",
                kbytes_to_string(d.info.bytes_sent_total / 1024),
                kbytes_to_string(d.info.bytes_recv_total / 1024)
            ),
        ),
        ("Program Uptime", format_uptime(d.uptime_secs)),
    ]
}

pub fn render_connection_frame(
    st: &mut ConnDetailsState,
    surf: &mut LayeredSurface,
    input: FrameInput,
) -> (bool, Option<String>) {
    let scale = st.dpi.max(96) as f32 / 96.0;
    let w = surf.width as f32 / scale;
    let h = surf.height as f32 / scale;
    let pal = FluentPalette::resolve(st.dark, &st.appearance);
    let mut want_close = false;
    let mut copy_payload = None;

    let adapter_names: Vec<String> = if st.details.is_empty() {
        vec!["No network adapters detected".to_string()]
    } else {
        st.details
            .iter()
            .map(|d| {
                if d.info.friendly_name.is_empty() {
                    d.info.description.clone()
                } else {
                    format!("{} · {}", d.info.friendly_name, d.info.description)
                }
            })
            .collect()
    };

    D2dPainter::with_surface(surf, st.dpi, pal.window_bg, |p| {
        let mut ui = FluentUi::new(p, &pal, &mut st.ui, input);
        ui.process_dropdown_hit(h);
        let pad = 16.0;

        // Top Bar
        ui.p.fill_rect(RectF::new(0.0, 0.0, w, 50.0), pal.header_bg);
        ui.divider(0.0, 50.0, w);

        let dd_w = (w - pad * 2.0 - 238.0).max(160.0);
        if let Some(idx) = ui.dropdown(1, RectF::new(pad, 11.0, dd_w, 28.0), &adapter_names, st.selected_idx) {
            st.selected_idx = idx.min(st.details.len().saturating_sub(1));
        }

        let current = st.details.get(st.selected_idx);
        let is_up = current.is_some_and(|d| {
            d.info.is_up
                || d.info.is_up
                || d.info.is_up
        });
        let status_r = RectF::new(pad + dd_w + 8.0, 13.0, 92.0, 24.0);
        ui.p.fill_rounded(
            status_r,
            5.0,
            if is_up { pal.green.with_alpha(0.16) } else { pal.control },
        );
        ui.p.stroke_rounded(
            status_r,
            5.0,
            1.0,
            if is_up { pal.green.with_alpha(0.45) } else { pal.border },
        );
        ui.p.fill_circle(
            status_r.x + 11.0,
            status_r.y + 12.0,
            3.2,
            if is_up { pal.green } else { pal.text_faint },
        );
        ui.p.draw_text(
            if is_up { "Connected" } else { "Idle / Off" },
            RectF::new(status_r.x + 18.0, status_r.y, status_r.w - 22.0, status_r.h),
            TextStyle::Small,
            TextAlign::Left,
            if is_up { pal.green } else { pal.text_muted },
        );

        let copy_lbl = if st.copied_notice > 0 { "Copied" } else { "Copy" };
        if ui.button(RectF::new(w - pad - 126.0, 11.0, 58.0, 28.0), copy_lbl, BtnVariant::Secondary)
            && let Some(d) = current
        {
            let rows = conn_summary_rows(d);
            let txt = rows
                .into_iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join("\r\n");
            copy_payload = Some(txt);
            st.copied_notice = 2;
        }
        if ui.button(RectF::new(w - pad - 62.0, 11.0, 62.0, 28.0), "Close", BtnVariant::Secondary) {
            want_close = true;
        }

        if let Some(d) = current {
            // Live Speed Highlight Pill
            let fmt = tm_core::PublicFormatSettings::default();
            let pill = RectF::new(pad, 62.0, w - pad * 2.0, 34.0);
            ui.p.fill_rounded(pill, 7.0, pal.surface);
            ui.p.stroke_rounded(pill, 7.0, 1.0, pal.border);
            let third = pill.w / 3.0;
            ui.p.draw_text(
                &format!("↑ {}", format_speed(d.up_speed_bps, &fmt)),
                RectF::new(pill.x + 10.0, pill.y, third - 16.0, pill.h),
                TextStyle::MonoBold,
                TextAlign::Center,
                pal.green,
            );
            ui.p.line(pill.x + third, pill.y + 8.0, pill.x + third, pill.bottom() - 8.0, 1.0, pal.hairline);
            ui.p.draw_text(
                &format!("↓ {}", format_speed(d.down_speed_bps, &fmt)),
                RectF::new(pill.x + third + 8.0, pill.y, third - 16.0, pill.h),
                TextStyle::MonoBold,
                TextAlign::Center,
                pal.accent_hi,
            );
            ui.p.line(pill.x + third * 2.0, pill.y + 8.0, pill.x + third * 2.0, pill.bottom() - 8.0, 1.0, pal.hairline);
            let sess = kbytes_to_string((d.bytes_sent_session + d.bytes_recv_session) / 1024);
            ui.p.draw_text(
                &format!("Session {sess}"),
                RectF::new(pill.x + third * 2.0 + 8.0, pill.y, third - 16.0, pill.h),
                TextStyle::MonoSmall,
                TextAlign::Center,
                pal.text,
            );

            // Property Table
            let rows = conn_summary_rows(d);
            let table_r = RectF::new(pad, 108.0, w - pad * 2.0, (h - 108.0 - pad).max(100.0));
            ui.p.fill_rounded(table_r, 8.0, pal.surface);
            ui.p.stroke_rounded(table_r, 8.0, 1.0, pal.border);
            let vp = table_r.inset(1.0, 1.0);
            let row_h = 27.5;
            let content_h = rows.len() as f32 * row_h;
            ui.ui.max_scroll = (content_h - vp.h).max(0.0);
            ui.ui.scroll_y = ui.ui.scroll_y.clamp(0.0, ui.ui.max_scroll);

            ui.p.push_clip(vp);
            for (i, (k, v)) in rows.iter().enumerate() {
                let ry = vp.y + i as f32 * row_h - ui.ui.scroll_y;
                if ry + row_h < vp.y || ry > vp.bottom() {
                    continue;
                }
                ui.p.draw_text(
                    k,
                    RectF::new(vp.x + 12.0, ry, 150.0, row_h),
                    TextStyle::Small,
                    TextAlign::Left,
                    pal.text_muted,
                );
                let val_col = if *k == "Status" && is_up { pal.green } else { pal.text };
                ui.p.draw_text(
                    v,
                    RectF::new(vp.x + 168.0, ry, (vp.w - 180.0).max(40.0), row_h),
                    TextStyle::MonoSmall,
                    TextAlign::Right,
                    val_col,
                );
                if i + 1 < rows.len() {
                    ui.divider(vp.x + 10.0, ry + row_h - 0.5, vp.w - 20.0);
                }
            }
            ui.p.pop_clip();
            ui.draw_scrollbar(vp, content_h, ui.ui.scroll_y);
        } else {
            ui.p.draw_text(
                "No network adapters found.",
                RectF::new(pad, 120.0, w - pad * 2.0, 40.0),
                TextStyle::RowSub,
                TextAlign::Center,
                pal.text_muted,
            );
        }

        ui.render_dropdown_overlay(h);
    });

    (want_close, copy_payload)
}

fn handle_conn_mouse(hwnd: HWND, input: FrameInput) {
    let (want_close, copy_text) = CONN_STATE.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else {
            return (false, None);
        };
        let Some(st) = g.as_mut() else {
            return (false, None);
        };
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut r);
        }
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);
        let Some(mut surf) = LayeredSurface::new(w, h) else {
            return (false, None);
        };
        render_connection_frame(st, &mut surf, input)
    });
    if let Some(txt) = copy_text {
        copy_text_to_clipboard(hwnd, &txt);
    }
    if want_close {
        post_close(hwnd);
    } else {
        invalidate(hwnd);
    }
}

unsafe extern "system" fn conn_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let cur_dpi = CONN_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.dpi))
            .unwrap_or(96)
    });
    if let Some(res) = handle_borderless_frame_msg(hwnd, msg, wparam, lparam, cur_dpi, 48.0, 220.0)
    {
        return res;
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let w = (r.right - r.left).max(1);
            let h = (r.bottom - r.top).max(1);
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && let Some(mut surf) = LayeredSurface::new(w, h)
                {
                    let _ = render_connection_frame(st, &mut surf, FrameInput::default());
                    let presented = CONN_DCOMP.with(|dc| {
                        dc.try_borrow_mut()
                            .ok()
                            .and_then(|mut p| p.as_mut().map(|pr| pr.present(&surf)))
                            .unwrap_or(false)
                    });
                    if !presented {
                        blit_surface_to_hdc(&surf, hdc);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (px, py) = signed_lo_hi(lparam);
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (px, py) = signed_lo_hi(lparam);
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = true;
                }
            });
            handle_conn_mouse(hwnd, FrameInput { pressed: true, ..Default::default() });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (px, py) = signed_lo_hi(lparam);
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    let scale = st.dpi.max(96) as f32 / 96.0;
                    st.ui.mouse_x = px as f32 / scale;
                    st.ui.mouse_y = py as f32 / scale;
                    st.ui.mouse_down = false;
                }
            });
            handle_conn_mouse(hwnd, FrameInput { clicked: true, ..Default::default() });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.ui.scroll_y =
                        (st.ui.scroll_y - (delta as f32 / 120.0) * 40.0).clamp(0.0, st.ui.max_scroll);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            post_close(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            CONN_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            CONN_DCOMP.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ======================= PLUGIN DETAILS WINDOW =======================

struct PluginDetailsState {
    hwnd: HWND,
    dpi: i32,
    dark: bool,
    appearance: AppearanceConfig,
    title: String,
    rows: Vec<(String, String)>,
    items: Vec<String>,
    ui: UiState,
}

thread_local! {
    static PLUGIN_DETAILS_STATE: RefCell<Option<PluginDetailsState>> = const { RefCell::new(None) };
}

pub fn open_plugin_details_dialog(
    plugins: &PluginManager,
    plugin_idx: usize,
    cfg: &AppConfig,
    look: &LookConfig,
) {
    let Some(plugin) = plugins.plugin(plugin_idx) else {
        return;
    };
    let eff = cfg.effective_look(look);

    let existing = PLUGIN_DETAILS_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.hwnd))
            .filter(|h| !h.0.is_null() && unsafe { IsWindow(Some(*h)).as_bool() })
    });
    if let Some(hwnd) = existing {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls_w = to_wide_null(PLUGIN_DETAILS_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(plugin_details_wnd_proc),
            hInstance: hinst.into(),
            hIcon: crate::gdi_util::load_app_icon(32, true).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let title_w = to_wide_null("Plugin Details");
        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_THICKFRAME,
            220,
            160,
            520,
            420,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        crate::gdi_util::apply_window_app_icon(hwnd);
        let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
        let s = |v: i32| ((v * dpi) / 96).max(1);
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, s(520), s(420), SWP_NOMOVE);
        let presenter = DCompPresenter::create(hwnd, s(520), s(420));
        PLUGIN_DETAILS_DCOMP.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = presenter;
            }
        });
        apply_window_appearance(hwnd, eff.is_dark(), &cfg.appearance);

        let title = if plugin.metadata.name.is_empty() {
            plugin.file_name.clone()
        } else {
            plugin.metadata.name.clone()
        };
        let rows = vec![
            ("File".into(), plugin.file_name.clone()),
            ("Path".into(), plugin.file_path.display().to_string()),
            ("State".into(), format!("{:?}", plugin.state)),
            ("API Version".into(), plugin.api_version.to_string()),
            ("Version".into(), plugin.metadata.version.clone()),
            ("Author".into(), plugin.metadata.author.clone()),
            ("Description".into(), plugin.metadata.description.clone()),
            ("URL".into(), plugin.metadata.url.clone()),
        ];
        let items = plugin
            .items()
            .map(|it| format!("{} ({})", it.name(), it.id()))
            .collect();

        PLUGIN_DETAILS_STATE.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(PluginDetailsState {
                    hwnd,
                    dpi,
                    dark: eff.is_dark(),
                    appearance: cfg.appearance.clone(),
                    title,
                    rows,
                    items,
                    ui: UiState::default(),
                });
            }
        });
        invalidate(hwnd);
        if !cfg!(test) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn render_plugin_details_frame(
    st: &mut PluginDetailsState,
    surf: &mut LayeredSurface,
    input: FrameInput,
) -> bool {
    let scale = st.dpi.max(96) as f32 / 96.0;
    let w = surf.width as f32 / scale;
    let h = surf.height as f32 / scale;
    let pal = FluentPalette::resolve(st.dark, &st.appearance);
    let mut want_close = false;

    D2dPainter::with_surface(surf, st.dpi, pal.window_bg, |p| {
        let mut ui = FluentUi::new(p, &pal, &mut st.ui, input);
        let pad = 16.0;
        ui.p.fill_rect(RectF::new(0.0, 0.0, w, 46.0), pal.header_bg);
        ui.divider(0.0, 46.0, w);
        ui.p.draw_text(
            &st.title,
            RectF::new(pad, 8.0, w - pad * 2.0 - 76.0, 30.0),
            TextStyle::Title,
            TextAlign::Left,
            pal.text,
        );
        if ui.button(RectF::new(w - pad - 68.0, 10.0, 68.0, 26.0), "Close", BtnVariant::Secondary) {
            want_close = true;
        }

        let card = RectF::new(pad, 58.0, w - pad * 2.0, (h - 58.0 - pad).max(120.0));
        ui.p.fill_rounded(card, 8.0, pal.surface);
        ui.p.stroke_rounded(card, 8.0, 1.0, pal.border);

        let mut y = card.y + 8.0;
        for (k, v) in &st.rows {
            if v.is_empty() {
                continue;
            }
            ui.p.draw_text(k, RectF::new(card.x + 12.0, y, 104.0, 24.0), TextStyle::Small, TextAlign::Left, pal.text_muted);
            ui.p.draw_text(v, RectF::new(card.x + 120.0, y, card.w - 134.0, 24.0), TextStyle::MonoSmall, TextAlign::Right, pal.text);
            ui.divider(card.x + 10.0, y + 25.0, card.w - 20.0);
            y += 26.0;
        }
        y += 6.0;
        ui.p.draw_text(
            &format!("Display Items ({})", st.items.len()),
            RectF::new(card.x + 12.0, y, card.w - 24.0, 20.0),
            TextStyle::Section,
            TextAlign::Left,
            pal.accent_hi,
        );
        y += 22.0;
        for it in &st.items {
            if y + 20.0 > card.bottom() - 4.0 {
                break;
            }
            ui.p.draw_text(
                &format!("• {it}"),
                RectF::new(card.x + 16.0, y, card.w - 28.0, 20.0),
                TextStyle::MonoSmall,
                TextAlign::Left,
                pal.text,
            );
            y += 20.0;
        }
    });
    want_close
}

unsafe extern "system" fn plugin_details_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let cur_dpi = PLUGIN_DETAILS_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.dpi))
            .unwrap_or(96)
    });
    if let Some(res) = handle_borderless_frame_msg(hwnd, msg, wparam, lparam, cur_dpi, 48.0, 120.0)
    {
        return res;
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut r = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut r);
            }
            let w = (r.right - r.left).max(1);
            let h = (r.bottom - r.top).max(1);
            PLUGIN_DETAILS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                    && let Some(mut surf) = LayeredSurface::new(w, h)
                {
                    let _ = render_plugin_details_frame(st, &mut surf, FrameInput::default());
                    let presented = PLUGIN_DETAILS_DCOMP.with(|dc| {
                        dc.try_borrow_mut()
                            .ok()
                            .and_then(|mut p| p.as_mut().map(|pr| pr.present(&surf)))
                            .unwrap_or(false)
                    });
                    if !presented {
                        blit_surface_to_hdc(&surf, hdc);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (px, py) = signed_lo_hi(lparam);
            let want_close = PLUGIN_DETAILS_STATE.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else {
                    return false;
                };
                let Some(st) = g.as_mut() else {
                    return false;
                };
                let scale = st.dpi.max(96) as f32 / 96.0;
                st.ui.mouse_x = px as f32 / scale;
                st.ui.mouse_y = py as f32 / scale;
                let mut r = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut r);
                }
                let Some(mut surf) = LayeredSurface::new((r.right - r.left).max(1), (r.bottom - r.top).max(1)) else {
                    return false;
                };
                render_plugin_details_frame(st, &mut surf, FrameInput { clicked: true, ..Default::default() })
            });
            if want_close {
                post_close(hwnd);
            } else {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            post_close(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PLUGIN_DETAILS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            PLUGIN_DETAILS_DCOMP.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Close any open secondary dialogs (Traffic History, Connection Details, Plugin Details).
pub fn close_sub_dialogs() {
    let hwnds = [
        HISTORY_STATE.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd))),
        CONN_STATE.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd))),
        PLUGIN_DETAILS_STATE.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd))),
    ];
    for hwnd in hwnds.into_iter().flatten() {
        unsafe {
            if !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
    HISTORY_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = None;
        }
    });
    CONN_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = None;
        }
    });
    PLUGIN_DETAILS_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_window_stress_never_crashes_during_live_updates_and_interactions() {
        let mut hist = HistoryTrafficFile::new_now();
        hist.add_today_traffic_bytes(2 * 1024 * 1024 * 1024, 9 * 1024 * 1024 * 1024, hist.today_date());
        let cfg = AppConfig::default();
        let look = LookConfig::default();

        open_or_focus_history(&hist, &cfg, &look);
        let hwnd = HISTORY_STATE.with(|c| c.borrow().as_ref().unwrap().hwnd);
        assert!(!hwnd.0.is_null());

        for tick in 0..40 {
            hist.add_today_traffic_bytes(1024 * 1024, 4 * 1024 * 1024, hist.today_date());
            update_history_window(&hist);
            // Simulate mode/period/scale toggles, wheel scroll, and paint while updating live.
            HISTORY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut()
                    && let Some(st) = g.as_mut()
                {
                    st.mode = match tick % 3 {
                        0 => HistoryMode::Split,
                        1 => HistoryMode::List,
                        _ => HistoryMode::Calendar,
                    };
                    st.view_type = HistoryTrafficViewType::from_i32((tick % 5) as i32);
                    st.use_log_scale = tick % 2 == 0;
                    st.sunday_first = tick % 3 != 0;
                    let mut surf = LayeredSurface::new(740, 580).unwrap();
                    let _ = render_history_frame(st, &mut surf, FrameInput::default());
                    assert!(surf.pixels().chunks_exact(4).filter(|p| p[3] > 0).count() > 20_000);
                }
            });
        }

        // Simulate re-entrant close and reopen cleanly.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        open_or_focus_history(&hist, &cfg, &look);
        let hwnd2 = HISTORY_STATE.with(|c| c.borrow().as_ref().unwrap().hwnd);
        assert!(!hwnd2.0.is_null());
        unsafe {
            let _ = DestroyWindow(hwnd2);
        }
    }
}

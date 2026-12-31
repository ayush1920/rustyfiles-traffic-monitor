//! Rich Direct2D rounded hover tooltip for the Standalone Windows Panel and Floating Window.
//! Matches the visual structure and typography of the RustyFiles Dock hover tooltip.

use crate::fluent_ui::{D2dPainter, FluentPalette, RectF, Rgba, TextAlign, TextStyle};
use crate::gdi_util::LayeredSurface;
use crate::ipc::to_wide_null;
use tm_config::{AppConfig, LookConfig};
use tm_core::{
    MonitorSnapshot, format_capacity_compact, format_speed, freq_to_string, kbytes_to_string,
    temperature_to_string, usage_to_string,
};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE,
    RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const TOOLTIP_CLASS: &str = "TrafficMonitorRichTooltip";

pub struct TooltipWindow {
    hwnd: HWND,
    visible: bool,
    last_anchor: (i32, i32),
    last_rect: RECT,
    last_dpi: i32,
}

impl TooltipWindow {
    pub fn create() -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls_w = to_wide_null(TOOLTIP_CLASS);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tooltip_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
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
                visible: false,
                last_anchor: (0, 0),
                last_rect: RECT::default(),
                last_dpi: 96,
            })
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn hide(&mut self) {
        if self.visible && !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn refresh_if_visible(
        &mut self,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
        extras: &[(Vec<tm_engine::Cell>, String)],
    ) {
        if !self.visible {
            return;
        }
        let pt = POINT {
            x: self.last_anchor.0,
            y: self.last_anchor.1,
        };
        self.show_or_update(
            self.last_rect,
            pt,
            self.last_dpi,
            cfg,
            look,
            snap,
            plugins,
            extras,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_or_update(
        &mut self,
        anchor_rect: RECT,
        cursor_pt: POINT,
        dpi: i32,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
        extras: &[(Vec<tm_engine::Cell>, String)],
    ) {
        if self.hwnd.0.is_null() {
            return;
        }
        self.last_anchor = (cursor_pt.x, cursor_pt.y);
        self.last_rect = anchor_rect;
        self.last_dpi = dpi.max(96);

        let lines = build_structured_tooltip_lines(cfg, snap, plugins, extras);
        if lines.is_empty() {
            self.hide();
            return;
        }

        let Some(surf) = render_tooltip_surface(&lines, dpi.max(96), cfg, look) else {
            return;
        };
        let (x, y) = place_tooltip_near_anchor(anchor_rect, cursor_pt, surf.width, surf.height);
        surf.present_layered(self.hwnd, x, y, 255);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                surf.width,
                surf.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.visible = true;
    }
}

impl Drop for TooltipWindow {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

fn parse_pct_token(s: &str) -> Option<u8> {
    let trimmed = s.trim();
    let num = trimmed.split_whitespace().next()?.trim_end_matches('%');
    let v: f32 = num.parse().ok()?;
    (0.0..=100.0).contains(&v).then_some(v.round() as u8)
}

/// Renders the rich Fluent tooltip card to a premultiplied BGRA `LayeredSurface` (also callable in E2E tests).
pub fn render_tooltip_surface(
    lines: &[String],
    dpi: i32,
    cfg: &AppConfig,
    look: &LookConfig,
) -> Option<LayeredSurface> {
    let scale = dpi.max(96) as f32 / 96.0;
    let logical_w = 388.0f32;
    let mut logical_h = 22.0f32;
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line == "---" {
            logical_h += 11.0;
        } else if line.starts_with("Speed:") {
            logical_h += 34.0;
        } else if line.starts_with("Adapter:") {
            logical_h += 24.0;
        } else {
            logical_h += 21.0;
        }
    }
    logical_h = logical_h.clamp(56.0, 460.0);

    let phys_w = (logical_w * scale).ceil() as i32;
    let phys_h = (logical_h * scale).ceil() as i32;
    let mut surf = LayeredSurface::new(phys_w, phys_h)?;

    let eff = cfg.effective_look(look);
    let pal = FluentPalette::resolve(eff.is_dark(), &cfg.appearance);
    let card_bg = if pal.dark {
        Rgba::hex(0x1A1C1E, 0.96)
    } else {
        Rgba::hex(0xF9F9FC, 0.97)
    };
    let card_border = if pal.dark {
        Rgba::hex(0xFFFFFF, 0.14)
    } else {
        Rgba::hex(0x000000, 0.14)
    };
    let pill_bg = if pal.dark {
        Rgba::hex(0xFFFFFF, 0.06)
    } else {
        Rgba::hex(0x000000, 0.04)
    };
    let track_bg = if pal.dark {
        Rgba::hex(0xFFFFFF, 0.16)
    } else {
        Rgba::hex(0x000000, 0.12)
    };

    let ok = D2dPainter::with_surface(&mut surf, dpi, Rgba::hex(0, 0.0), |p| {
        let outer = RectF::new(1.0, 1.0, logical_w - 2.0, logical_h - 2.0);
        p.fill_rounded(outer, 9.0, card_bg);
        p.stroke_rounded(outer, 9.0, 1.0, card_border);

        let pad_x = 14.0;
        let content_w = logical_w - pad_x * 2.0;
        let mut y = 11.0;
        let mut in_provider = false;

        for raw in lines {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if line == "---" {
                in_provider = true;
                y += 4.0;
                p.line(pad_x, y, pad_x + content_w, y, 1.0, pal.hairline);
                y += 7.0;
                continue;
            }
            if let Some(rest) = line.strip_prefix("Adapter:") {
                let mut parts = rest.split(" | ");
                let name = parts.next().unwrap_or("").trim();
                let today = parts.next().map(str::trim).unwrap_or("");
                p.fill_circle(pad_x + 3.5, y + 10.0, 3.2, pal.green);
                let today_w = if today.is_empty() { 0.0 } else { 98.0 };
                p.draw_text(
                    name,
                    RectF::new(pad_x + 12.0, y, content_w - 14.0 - today_w, 20.0),
                    TextStyle::ControlBold,
                    TextAlign::Left,
                    pal.text,
                );
                if !today.is_empty() {
                    p.draw_text(
                        today,
                        RectF::new(pad_x + content_w - today_w, y, today_w, 20.0),
                        TextStyle::MonoSmall,
                        TextAlign::Right,
                        pal.text_muted,
                    );
                }
                y += 24.0;
                continue;
            }
            if let Some(rest) = line.strip_prefix("Speed:") {
                let mut parts = rest.split(" | ");
                let up = parts.next().unwrap_or("").trim();
                let down = parts.next().unwrap_or("").trim();
                let pill = RectF::new(pad_x, y, content_w, 28.0);
                p.fill_rounded(pill, 6.0, pill_bg);
                p.stroke_rounded(pill, 6.0, 1.0, pal.hairline);
                let half = (content_w - 20.0) * 0.5;
                p.draw_text(
                    up,
                    RectF::new(pill.x + 10.0, pill.y, half, pill.h),
                    TextStyle::MonoBold,
                    TextAlign::Left,
                    pal.green,
                );
                p.line(
                    pill.x + content_w * 0.5,
                    pill.y + 7.0,
                    pill.x + content_w * 0.5,
                    pill.bottom() - 7.0,
                    1.0,
                    pal.hairline,
                );
                p.draw_text(
                    down,
                    RectF::new(pill.x + content_w * 0.5 + 4.0, pill.y, half - 4.0, pill.h),
                    TextStyle::MonoBold,
                    TextAlign::Right,
                    pal.accent_hi,
                );
                y += 34.0;
                continue;
            }
            if in_provider && line.contains(" | ") {
                let cols: Vec<&str> = line.split(" | ").map(str::trim).collect();
                let name = cols.first().copied().unwrap_or("");
                let val = cols.get(1).copied().unwrap_or("");
                let reset = cols.get(2).copied().unwrap_or("");
                let pct = parse_pct_token(val);

                let name_w = 98.0;
                let reset_w = 50.0;
                let val_w = 48.0;
                let bar_x = pad_x + name_w + 4.0;
                let bar_w = (content_w - name_w - val_w - reset_w - 14.0).max(32.0);
                p.draw_text(
                    name,
                    RectF::new(pad_x, y, name_w, 19.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    pal.text,
                );
                if let Some(pct_v) = pct {
                    p.draw_pill_bar(
                        RectF::new(bar_x, y + 7.0, bar_w, 5.0),
                        f32::from(pct_v) / 100.0,
                        track_bg,
                        pal.health(pct_v),
                    );
                }
                let val_col = pct.map_or(pal.text, |v| if v <= 20 { pal.red } else { pal.text });
                p.draw_text(
                    val,
                    RectF::new(bar_x + bar_w + 4.0, y, val_w, 19.0),
                    TextStyle::MonoBold,
                    TextAlign::Right,
                    val_col,
                );
                if !reset.is_empty() {
                    p.draw_text(
                        reset,
                        RectF::new(pad_x + content_w - reset_w, y, reset_w, 19.0),
                        TextStyle::MonoSmall,
                        TextAlign::Right,
                        pal.text_muted,
                    );
                }
                y += 21.0;
                continue;
            }
            if in_provider {
                p.draw_text(
                    line,
                    RectF::new(pad_x, y, content_w - 46.0, 19.0),
                    TextStyle::ControlBold,
                    TextAlign::Left,
                    pal.accent_hi,
                );
                p.draw_text(
                    "Reset",
                    RectF::new(pad_x + content_w - 46.0, y, 46.0, 19.0),
                    TextStyle::Small,
                    TextAlign::Right,
                    pal.text_muted,
                );
                y += 21.0;
                continue;
            }
            if line.contains(" | ") {
                let cols: Vec<&str> = line.split(" | ").map(str::trim).collect();
                let col_w = content_w / cols.len().max(1) as f32;
                for (idx, col) in cols.iter().enumerate() {
                    let cx = pad_x + idx as f32 * col_w;
                    let w = col_w - if idx + 1 < cols.len() { 8.0 } else { 0.0 };
                    if let Some((k, v)) = col.split_once(':') {
                        let kw = 36.0;
                        p.draw_text(
                            k.trim(),
                            RectF::new(cx, y, kw, 19.0),
                            TextStyle::Small,
                            TextAlign::Left,
                            pal.text_muted,
                        );
                        p.draw_text(
                            v.trim(),
                            RectF::new(cx + kw, y, (w - kw).max(0.0), 19.0),
                            TextStyle::MonoSmall,
                            TextAlign::Right,
                            pal.text,
                        );
                    } else {
                        p.draw_text(
                            col,
                            RectF::new(cx, y, w, 19.0),
                            TextStyle::Small,
                            TextAlign::Left,
                            pal.text,
                        );
                    }
                }
                y += 21.0;
            } else if let Some((k, v)) = line.split_once(':') {
                p.draw_text(
                    k.trim(),
                    RectF::new(pad_x, y, 66.0, 19.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    pal.text_muted,
                );
                p.draw_text(
                    v.trim(),
                    RectF::new(pad_x + 68.0, y, content_w - 68.0, 19.0),
                    TextStyle::MonoSmall,
                    TextAlign::Right,
                    pal.text,
                );
                y += 21.0;
            } else {
                p.draw_text(
                    line,
                    RectF::new(pad_x, y, content_w, 19.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    pal.text_muted,
                );
                y += 21.0;
            }
        }
    });
    ok.then_some(surf)
}

fn place_tooltip_near_anchor(anchor: RECT, cursor: POINT, w: i32, h: i32) -> (i32, i32) {
    let mut work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    unsafe {
        let hmon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            work = mi.rcMonitor;
        }
    }
    let mut x = (cursor.x - w / 2).clamp(work.left + 6, (work.right - w - 6).max(work.left + 6));
    let above_y = anchor.top - h - 10;
    let below_y = anchor.bottom + 10;
    let y = if above_y >= work.top + 6 {
        above_y
    } else if below_y + h <= work.bottom - 6 {
        below_y
    } else {
        (work.bottom - h - 10).max(work.top + 6)
    };
    if x + w > work.right - 6 {
        x = (work.right - w - 6).max(work.left + 6);
    }
    (x, y)
}

pub fn build_structured_tooltip_lines(
    cfg: &AppConfig,
    snap: &MonitorSnapshot,
    plugins: &PluginManager,
    extras: &[(Vec<tm_engine::Cell>, String)],
) -> Vec<String> {
    let mut lines = Vec::new();
    let fmt = &cfg.main_wnd.format;
    let adapter = snap
        .active_adapter_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("No active adapter");
    lines.push(format!(
        "Adapter: {adapter} | Today {}",
        kbytes_to_string(snap.today_total_bytes() / 1024),
    ));
    lines.push(format!(
        "Speed: ↑ {} | ↓ {}",
        format_speed(snap.up_speed_bps, fmt),
        format_speed(snap.down_speed_bps, fmt),
    ));

    let freq = if snap.cpu_freq_ghz >= 0.0 {
        format!(" · {}", freq_to_string(snap.cpu_freq_ghz, fmt))
    } else {
        String::new()
    };
    let mem_gb = if snap.total_memory_kb > 0 {
        format!(" · {}", kbytes_to_string(snap.used_memory_kb))
    } else {
        String::new()
    };
    lines.push(format!(
        "CPU: {}{} | Mem: {}{}",
        usage_to_string(snap.cpu_usage, fmt),
        freq,
        usage_to_string(snap.memory_usage, fmt),
        mem_gb,
    ));

    if snap.gpu_usage >= 0 || snap.hdd_usage >= 0 {
        lines.push(format!(
            "GPU: {} | Disk: {}",
            usage_to_string(snap.gpu_usage, fmt),
            usage_to_string(snap.hdd_usage, fmt),
        ));
    }

    let mut temps = Vec::new();
    if snap.cpu_temperature > 0.0 {
        temps.push(format!(
            "CPU {}",
            temperature_to_string(snap.cpu_temperature, fmt)
        ));
    }
    if snap.gpu_temperature > 0.0 {
        temps.push(format!(
            "GPU {}",
            temperature_to_string(snap.gpu_temperature, fmt)
        ));
    }
    if snap.hdd_temperature > 0.0 {
        temps.push(format!(
            "HDD {}",
            temperature_to_string(snap.hdd_temperature, fmt)
        ));
    }
    if snap.main_board_temperature > 0.0 {
        temps.push(format!(
            "MBD {}",
            temperature_to_string(snap.main_board_temperature, fmt)
        ));
    }
    if !temps.is_empty() {
        lines.push(format!("Thermals: {}", temps.join(" · ")));
    }
    if !snap.drives.is_empty() {
        let drive_parts: Vec<String> = snap
            .drives
            .iter()
            .take(4)
            .map(|d| {
                format!(
                    "{} {}% ({}/{})",
                    d.mount,
                    d.used_percent,
                    format_capacity_compact(d.used_bytes),
                    format_capacity_compact(d.total_bytes),
                )
            })
            .collect();
        lines.push(format!("Storage: {}", drive_parts.join(" · ")));
    }

    for (_, tip) in extras {
        let trimmed = tip.trim();
        if !trimmed.is_empty() {
            lines.push("---".into());
            lines.extend(trimmed.lines().take(9).map(str::to_string));
        }
    }

    for plugin in plugins.plugins() {
        if !plugin.is_loaded() {
            continue;
        }
        let tip = plugin.tooltip_info();
        let non_empty: Vec<String> = tip
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if !non_empty.is_empty() {
            lines.push("---".into());
            lines.extend(non_empty);
        }
    }

    lines
}

/// Backward-compatible plain-text tooltip line builder for existing callers/tests.
pub fn build_tooltip_lines(
    cfg: &AppConfig,
    snap: &MonitorSnapshot,
    plugins: &PluginManager,
) -> Vec<String> {
    build_structured_tooltip_lines(cfg, snap, plugins, &[])
}

unsafe extern "system" fn tooltip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

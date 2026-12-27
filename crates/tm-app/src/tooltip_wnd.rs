use crate::gdi_util::{GdiFontMeasurer, LayeredSurface, create_font_for_dpi};
use crate::ipc::to_wide_null;
use crate::panel_layout::TextMeasurer;
use tm_config::{AppConfig, LookConfig, parse_hex_rgba};
use tm_core::{
    ColorRef, FontInfo, MonitorSnapshot, SkinAlignment, format_speed, freq_to_string,
    kbytes_to_string, temperature_to_string, usage_to_string,
};
use tm_plugin_host::PluginManager;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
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

    pub fn show_or_update(
        &mut self,
        anchor_rect: RECT,
        cursor_pt: POINT,
        dpi: i32,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
    ) {
        if self.hwnd.0.is_null() {
            return;
        }
        self.last_anchor = (cursor_pt.x, cursor_pt.y);
        let lines = build_tooltip_lines(cfg, snap, plugins);
        if lines.is_empty() {
            self.hide();
            return;
        }

        let font_info = FontInfo {
            name: if look.font.is_empty() {
                "Segoe UI".to_string()
            } else {
                look.font.clone()
            },
            size: ((9 * look.text_percent.clamp(70, 150)) / 100) as i32,
            ..Default::default()
        };
        let font = create_font_for_dpi(&font_info, dpi);
        let mut measurer = GdiFontMeasurer::new(font);
        let line_h = (measurer.line_height() + 3).max(16);
        let pad_x = ((10 * dpi.max(96)) / 96).max(8);
        let pad_y = ((8 * dpi.max(96)) / 96).max(6);

        let mut max_w = 180i32;
        for line in &lines {
            max_w = max_w.max(measurer.measure_text_width(line));
        }
        drop(measurer);

        let width = max_w + pad_x * 2;
        let height = (lines.len() as i32) * line_h + pad_y * 2;

        let dark = look.is_dark();
        let bg_color = parse_hex_rgba(&look.colors.card)
            .map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
            .unwrap_or(if dark {
                ColorRef::from_rgb(32, 34, 40)
            } else {
                ColorRef::from_rgb(248, 249, 252)
            });
        let border_color = parse_hex_rgba(&look.colors.border)
            .map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
            .unwrap_or(if dark {
                ColorRef::from_rgb(76, 82, 96)
            } else {
                ColorRef::from_rgb(200, 206, 218)
            });
        let text_color = look
            .text_color_ref()
            .unwrap_or(if dark { ColorRef::WHITE } else { ColorRef::BLACK });
        let accent_color = look
            .accent_color_ref()
            .unwrap_or(ColorRef::from_rgb(96, 205, 255));

        if let Some(mut surf) = LayeredSurface::new(width, height) {
            surf.fill_rect_rgba(0, 0, width, height, bg_color, 242);
            surf.draw_rect_outline_rgba(0, 0, width, height, 1, border_color, 235);

            for (idx, line) in lines.iter().enumerate() {
                let y = pad_y + (idx as i32) * line_h;
                let col = if idx == 0 { accent_color } else { text_color };
                surf.draw_text(
                    line,
                    pad_x,
                    y,
                    max_w,
                    line_h,
                    font,
                    col,
                    SkinAlignment::Left,
                );
            }

            let (x, y) = place_tooltip_near_anchor(anchor_rect, cursor_pt, width, height);
            surf.present_layered(self.hwnd, x, y, 255);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            self.visible = true;
        }

        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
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
    let mut x = cursor.x.clamp(work.left + 4, (work.right - w - 4).max(work.left + 4));
    let above_y = anchor.top - h - 8;
    let below_y = anchor.bottom + 8;
    let y = if above_y >= work.top + 4 {
        above_y
    } else if below_y + h <= work.bottom - 4 {
        below_y
    } else {
        (work.bottom - h - 8).max(work.top + 4)
    };
    if x + w > work.right - 4 {
        x = (work.right - w - 4).max(work.left + 4);
    }
    (x, y)
}

pub fn build_tooltip_lines(
    cfg: &AppConfig,
    snap: &MonitorSnapshot,
    plugins: &PluginManager,
) -> Vec<String> {
    let fmt = &cfg.main_wnd.format;
    let mut lines = Vec::new();
    let adapter = snap
        .active_adapter_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("No active network adapter");
    lines.push(format!("Adapter: {adapter}"));
    lines.push(format!(
        "Up: {}   Down: {}",
        format_speed(snap.up_speed_bps, fmt),
        format_speed(snap.down_speed_bps, fmt),
    ));
    lines.push(format!(
        "Today: ↑ {} / ↓ {} (Total {})",
        kbytes_to_string(snap.today_up_bytes / 1024),
        kbytes_to_string(snap.today_down_bytes / 1024),
        kbytes_to_string(snap.today_total_bytes() / 1024),
    ));

    let mem_gb = if snap.total_memory_kb > 0 {
        format!(
            " ({} / {})",
            kbytes_to_string(snap.used_memory_kb),
            kbytes_to_string(snap.total_memory_kb)
        )
    } else {
        String::new()
    };
    let freq = if snap.cpu_freq_ghz >= 0.0 {
        format!(" @ {}", freq_to_string(snap.cpu_freq_ghz, fmt))
    } else {
        String::new()
    };
    lines.push(format!(
        "CPU: {}{}   Mem: {}{}",
        usage_to_string(snap.cpu_usage, fmt),
        freq,
        usage_to_string(snap.memory_usage, fmt),
        mem_gb,
    ));

    if snap.gpu_usage >= 0 || snap.hdd_usage >= 0 {
        lines.push(format!(
            "GPU: {}   Disk: {}",
            usage_to_string(snap.gpu_usage, fmt),
            usage_to_string(snap.hdd_usage, fmt),
        ));
    }

    let mut temps = Vec::new();
    if snap.cpu_temperature > 0.0 {
        temps.push(format!("CPU {}", temperature_to_string(snap.cpu_temperature, fmt)));
    }
    if snap.gpu_temperature > 0.0 {
        temps.push(format!("GPU {}", temperature_to_string(snap.gpu_temperature, fmt)));
    }
    if snap.hdd_temperature > 0.0 {
        temps.push(format!("HDD {}", temperature_to_string(snap.hdd_temperature, fmt)));
    }
    if snap.main_board_temperature > 0.0 {
        temps.push(format!(
            "MBD {}",
            temperature_to_string(snap.main_board_temperature, fmt)
        ));
    }
    if !temps.is_empty() {
        lines.push(format!("Temps: {}", temps.join(" | ")));
    }

    for plugin in plugins.plugins() {
        if !plugin.is_loaded() {
            continue;
        }
        let tip = plugin.tooltip_info();
        for part in tip.lines() {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
    }

    lines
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

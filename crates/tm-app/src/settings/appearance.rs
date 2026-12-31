//! Tab 0: Appearance — Live WYSIWYG HUD Preview, Surface & Theme (DeskKeep-aligned),
//! Typography & Colors, and Standalone HUD Frame.

use super::{DeferredAction, SLD_RADIUS, SLD_TINT, SettingsState};
use crate::fluent_ui::{BtnVariant, FluentUi, RectF, Rgba, TextAlign, TextStyle};
use tm_config::{AcrylicBlur, ThemeMode, WindowMaterial, provider_capability};
use tm_core::MonitorSnapshot;
use tm_engine::Cell;

/// Builds a realistic preview snapshot: always prefers LIVE readings when present,
/// filling only uninitialized (-1 / empty) fields with clean sample values for WYSIWYG preview.
fn build_preview_snapshot(st: &SettingsState) -> MonitorSnapshot {
    let mut s = st.live_snap.clone();
    if s.cpu_usage < 0 {
        s.cpu_usage = 24;
    }
    if s.memory_usage < 0 {
        s.memory_usage = 58;
        s.total_memory_kb = 16 * 1024 * 1024;
        s.used_memory_kb = 9 * 1024 * 1024;
    }
    if s.gpu_usage < 0 {
        s.gpu_usage = 18;
    }
    if s.hdd_usage < 0 {
        s.hdd_usage = 6;
    }
    if s.cpu_temperature <= 0.0 {
        s.cpu_temperature = 52.0;
    }
    if s.gpu_temperature <= 0.0 {
        s.gpu_temperature = 46.0;
    }
    if s.hdd_temperature <= 0.0 {
        s.hdd_temperature = 41.0;
    }
    if s.main_board_temperature <= 0.0 {
        s.main_board_temperature = 34.0;
    }
    if s.cpu_freq_ghz < 0.0 {
        s.cpu_freq_ghz = 3.20;
    }
    if s.drives.is_empty() {
        s.drives = vec![tm_core::DriveSpaceInfo {
            mount: "C:".into(),
            label: "OS".into(),
            used_bytes: 342 * 1024 * 1024 * 1024,
            total_bytes: 476 * 1024 * 1024 * 1024,
            free_bytes: 134 * 1024 * 1024 * 1024,
            used_percent: 72,
        }];
    }
    s
}

/// Renders a real WYSIWYG HUD preview driven directly by `tm_engine::frame(&st.draft, ...)`.
pub(super) fn draw_live_hud_preview(ui: &FluentUi<'_>, st: &SettingsState, rect: RectF) {
    ui.section_card(rect);
    ui.p.fill_circle(
        rect.x + 14.0,
        rect.y + rect.h * 0.5,
        3.0,
        ui.pal.accent_hi,
    );
    ui.p.draw_text(
        "Live Preview",
        RectF::new(rect.x + 22.0, rect.y, 76.0, rect.h),
        TextStyle::Small,
        TextAlign::Left,
        ui.pal.text_muted,
    );

    let hud = RectF::new(
        rect.x + 102.0,
        rect.y + 7.0,
        (rect.w - 114.0).max(160.0),
        rect.h - 14.0,
    );
    let rad = (st.draft.panel.corner_radius as f32).clamp(0.0, 12.0);
    let tint_a =
        (f32::from(st.draft.appearance.tint_opacity.clamp(20, 95)) / 100.0).clamp(0.20, 0.95);
    let hud_bg = match (ui.pal.dark, st.draft.appearance.material) {
        (true, WindowMaterial::Plain) => Rgba::hex(0x1A1C1E, 1.0),
        (true, WindowMaterial::Mica) => Rgba::hex(0x202226, 0.92),
        (true, WindowMaterial::Acrylic) => Rgba::hex(0x121416, tint_a.max(0.35)),
        (false, WindowMaterial::Plain) => Rgba::hex(0xF9F9FC, 1.0),
        (false, WindowMaterial::Mica) => Rgba::hex(0xF3F3F5, 0.95),
        (false, WindowMaterial::Acrylic) => Rgba::hex(0xF9F9FC, tint_a.max(0.55)),
    };
    ui.p.fill_rounded(hud, rad.min(10.0), hud_bg);
    ui.p.stroke_rounded(hud, rad.min(10.0), 1.0, ui.pal.border);

    let snap = build_preview_snapshot(st);
    let extras: Vec<(Vec<Cell>, String)> = if !st.provider_cells.is_empty() {
        st.provider_cells.clone()
    } else if let Some(first_en) = st.draft.providers.sources.iter().position(|s| s.enabled) {
        let cap = provider_capability(first_en).unwrap();
        let o = &st.draft.providers.options[first_en];
        let mut cells = Vec::new();
        for (idx, b) in cap.buckets.iter().take(2).enumerate() {
            if st.draft.providers.sources[first_en]
                .hidden
                .iter()
                .any(|h| h == b.key)
            {
                continue;
            }
            let pct_v = if idx == 0 { 81u8 } else { 45u8 };
            let shown_pct = if o.count_up { 100 - pct_v } else { pct_v };
            cells.push(Cell {
                icon: if idx == 0 && st.draft.providers.sources[first_en].show_icon {
                    cap.name.into()
                } else {
                    String::new()
                },
                label: if o.hide_labels {
                    String::new()
                } else {
                    b.short_label.into()
                },
                value: format!("{shown_pct}{}", if o.hide_percent { "" } else { "%" }),
                timer: if o.hide_reset || o.style == 3 {
                    String::new()
                } else if o.short_reset {
                    if idx == 0 { "3h".into() } else { "2d".into() }
                } else if idx == 0 {
                    "3h 25m".into()
                } else {
                    "2d 8h".into()
                },
                style: o.style.min(4),
                pct: Some(shown_pct),
                dim: o.dim_secondary,
                fixed: o.tabular_digits,
                align: o.align_columns,
                single_line: !o.two_lines,
                span: 0,
            });
        }
        if cells.is_empty() {
            Vec::new()
        } else {
            vec![(cells, String::new())]
        }
    } else {
        Vec::new()
    };

    let frame = tm_engine::frame(&st.draft, &snap, &extras);
    let raw_col = Rgba::from_colorref(st.draft.taskbar.default_text_color, 1.0);
    let bg_lum = hud_bg.r * 0.299 + hud_bg.g * 0.587 + hud_bg.b * 0.114;
    let raw_lum = raw_col.r * 0.299 + raw_col.g * 0.587 + raw_col.b * 0.114;
    let text_col = if st.draft.taskbar.auto_adapt_light_theme || (bg_lum - raw_lum).abs() < 0.25 {
        ui.pal.text
    } else {
        raw_col
    };

    ui.p.push_clip(hud.inset(4.0, 2.0));
    let row_count = frame.rows.len().max(1);
    let row_h = (hud.h - 4.0) / row_count as f32;
    let col_count = frame.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut col_x = hud.x + 10.0;
    for col in 0..col_count {
        let mut col_w = frame
            .rows
            .iter()
            .filter_map(|r| r.get(col))
            .map(|c| {
                if c.span > 0 {
                    f32::from(c.span)
                } else {
                    c.width() as f32
                }
            })
            .fold(0.0f32, f32::max)
            .max(18.0);
        let col_has_icon = frame
            .rows
            .iter()
            .filter_map(|r| r.get(col))
            .any(|c| !c.icon.is_empty());

        let mut max_end_x = col_x + col_w;
        for (r_idx, row) in frame.rows.iter().enumerate() {
            let Some(cell) = row.get(col) else { continue };
            if cell.icon.is_empty()
                && cell.label.is_empty()
                && cell.value.is_empty()
                && cell.timer.is_empty()
            {
                continue;
            }
            let ry = hud.y + 2.0 + r_idx as f32 * row_h;
            let mut cx = col_x;
            if cell.style == 4 {
                ui.p.fill_rounded(
                    RectF::new(
                        cx - 2.0,
                        ry + 1.0,
                        (col_w + 4.0).min(hud.right() - cx),
                        row_h - 2.0,
                    ),
                    (row_h - 2.0) * 0.5,
                    ui.pal.control_hover,
                );
            }
            if col_has_icon {
                if !cell.icon.is_empty() {
                    ui.p.draw_icon(
                        &cell.icon,
                        ui.pal.dark,
                        RectF::new(cx, ry + (row_h - 12.0) * 0.5, 12.0, 12.0),
                    );
                }
                cx += 15.0;
            }
            if cell.style == 3 {
                ui.p.fill_circle(
                    cx + 4.0,
                    ry + row_h * 0.5,
                    3.2,
                    ui.pal.health(cell.pct.unwrap_or(80)),
                );
                cx += 11.0;
            }
            let muted = if cell.dim { ui.pal.text_muted } else { text_col };
            if !cell.label.is_empty() {
                let lw = (cell.label.chars().count() as f32 * 6.8 + 2.0).min(56.0);
                ui.p.draw_text(
                    &cell.label,
                    RectF::new(cx, ry, lw, row_h),
                    TextStyle::MonoSmall,
                    TextAlign::Left,
                    muted,
                );
                cx += lw + 2.0;
            }
            if !cell.value.is_empty() {
                let vw = (cell.value.chars().count() as f32 * 6.8 + 3.0).min(86.0);
                ui.p.draw_text(
                    &cell.value,
                    RectF::new(cx, ry, vw, row_h),
                    TextStyle::MonoSmall,
                    TextAlign::Left,
                    text_col,
                );
                cx += vw + 3.0;
            }
            if (cell.style == 2 || cell.style == 5)
                && let Some(pct) = cell.pct
            {
                let bw = if cell.style == 5 { 22.0 } else { 28.0 };
                let bh = if cell.style == 5 { 4.0 } else { 5.0 };
                let fill = if cell.style == 5 {
                    ui.pal.usage(pct)
                } else {
                    ui.pal.health(pct)
                };
                ui.p.draw_pill_bar(
                    RectF::new(cx, ry + (row_h - bh) * 0.5, bw, bh),
                    f32::from(pct) / 100.0,
                    ui.pal.border,
                    fill,
                );
                cx += bw + 4.0;
            }
            if !cell.timer.is_empty() {
                let t = if cell.style == 1 {
                    format!("· {}", cell.timer)
                } else {
                    cell.timer.clone()
                };
                let tw = (t.chars().count() as f32 * 6.6 + 4.0).min(68.0);
                ui.p.draw_text(
                    &t,
                    RectF::new(cx, ry, tw, row_h),
                    TextStyle::MonoSmall,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                cx += tw;
            }
            max_end_x = max_end_x.max(cx);
        }
        col_w = (max_end_x - col_x).max(col_w);
        col_x += col_w + 12.0;
        if col_x >= hud.right() - 8.0 {
            break;
        }
    }
    ui.p.pop_clip();
}

pub(super) fn draw_tab_appearance(
    ui: &mut FluentUi<'_>,
    st: &mut SettingsState,
    vp: RectF,
    pad: f32,
    action: &mut DeferredAction,
    appearance_changed: &mut bool,
) -> f32 {
    let cw = vp.w - pad * 2.0;
    let mut y = vp.y + 14.0 - ui.ui.scroll_y;
    let start_y = y;

    // Live WYSIWYG HUD Preview driven by actual `st.draft`
    draw_live_hud_preview(ui, st, RectF::new(pad, y, cw, 50.0));
    y += 64.0;

    // Group 1: Surface & Theme
    let is_acrylic = st.draft.appearance.material == WindowMaterial::Acrylic;
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Surface & Theme",
        "Applies live across Settings and Standalone HUD",
    );
    let g1_rows = if is_acrylic { 4 } else { 2 };
    let g1_h = g1_rows as f32 * 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, g1_h));
    let ix = pad + 14.0;
    let iw = cw - 28.0;
    let mut ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 210.0,
        "Theme",
        "Follow system/RustyFiles palette or lock Dark / Light",
    );
    let theme_idx = match st.draft.appearance.theme {
        ThemeMode::Auto => 0,
        ThemeMode::Dark => 1,
        ThemeMode::Light => 2,
    };
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 198.0, ry + 3.0, 198.0, 28.0),
        &["Auto", "Dark", "Light"],
        theme_idx,
    ) {
        st.draft.appearance.theme = match i {
            1 => ThemeMode::Dark,
            2 => ThemeMode::Light,
            _ => ThemeMode::Auto,
        };
        *appearance_changed = true;
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 210.0,
        "Window Material",
        "Frosted Acrylic, Windows 11 Mica, or flat Plain solid",
    );
    let mat_idx = match st.draft.appearance.material {
        WindowMaterial::Acrylic => 0,
        WindowMaterial::Mica => 1,
        WindowMaterial::Plain => 2,
    };
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 198.0, ry + 3.0, 198.0, 28.0),
        &["Acrylic", "Mica", "Plain"],
        mat_idx,
    ) {
        st.draft.appearance.material = match i {
            1 => WindowMaterial::Mica,
            2 => WindowMaterial::Plain,
            _ => WindowMaterial::Acrylic,
        };
        *appearance_changed = true;
    }

    if is_acrylic {
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 210.0,
            "Acrylic Blur",
            "Off = clear glass, Light = subtle frost, Full = heavy Acrylic",
        );
        let blur_idx = match st.draft.appearance.acrylic_blur {
            AcrylicBlur::Off => 0,
            AcrylicBlur::Light => 1,
            AcrylicBlur::Full => 2,
        };
        if let Some(i) = ui.segmented(
            RectF::new(ix + iw - 198.0, ry + 3.0, 198.0, 28.0),
            &["Off", "Light", "Full"],
            blur_idx,
        ) {
            st.draft.appearance.acrylic_blur = match i {
                0 => AcrylicBlur::Off,
                2 => AcrylicBlur::Full,
                _ => AcrylicBlur::Light,
            };
            *appearance_changed = true;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 230.0,
            "Tint Opacity",
            "Acrylic glass tint across Settings and Standalone HUD (lower = clearer)",
        );
        let tint_str = format!("{}%", st.draft.appearance.tint_opacity);
        if let Some(v) = ui.slider(
            SLD_TINT,
            RectF::new(ix + iw - 220.0, ry + 4.0, 220.0, 26.0),
            f32::from(st.draft.appearance.tint_opacity),
            20.0,
            95.0,
            &tint_str,
        ) {
            let pct = v.round().clamp(20.0, 95.0) as u8;
            st.draft.appearance.tint_opacity = pct;
            st.draft.panel.opacity = ((u16::from(pct) * 255) / 100).clamp(32, 240) as u8;
            *appearance_changed = true;
        }
    }
    y += g1_h + 16.0;

    // Group 2: Typography & Colors
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Typography & Colors",
        "Shared across Dock & Standalone HUD",
    );
    let g2_h = 2.0 * 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, g2_h));
    ry = y + 8.0;

    ui.row_label(ix, ry, iw - 230.0, "Panel Font", "Typeface and point size for HUD metrics");
    let font_lbl = format!(
        "{} · {} pt",
        st.draft.taskbar.font.name, st.draft.taskbar.font.size
    );
    if ui.button(
        RectF::new(ix + iw - 220.0, ry + 3.0, 220.0, 28.0),
        &font_lbl,
        BtnVariant::Secondary,
    ) {
        *action = DeferredAction::ChooseFont;
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 274.0,
        "Text & Bar Colors",
        "Swatches and automatic Light/Dark contrast adaptation",
    );
    ui.p.draw_text(
        "Text",
        RectF::new(ix + iw - 262.0, ry + 6.0, 28.0, 22.0),
        TextStyle::Small,
        TextAlign::Right,
        ui.pal.text_muted,
    );
    if ui.color_swatch(
        RectF::new(ix + iw - 228.0, ry + 6.0, 22.0, 22.0),
        st.draft.taskbar.default_text_color,
    ) {
        *action = DeferredAction::ChooseTextColor;
    }
    ui.p.draw_text(
        "Bar",
        RectF::new(ix + iw - 198.0, ry + 6.0, 24.0, 22.0),
        TextStyle::Small,
        TextAlign::Right,
        ui.pal.text_muted,
    );
    if ui.color_swatch(
        RectF::new(ix + iw - 168.0, ry + 6.0, 22.0, 22.0),
        st.draft.taskbar.status_bar_color,
    ) {
        *action = DeferredAction::ChooseBarColor;
    }
    if ui.inline_toggle(
        RectF::new(ix + iw - 134.0, ry + 3.0, 134.0, 28.0),
        "Auto-adapt",
        st.draft.taskbar.auto_adapt_light_theme,
    ) {
        st.draft.taskbar.auto_adapt_light_theme = !st.draft.taskbar.auto_adapt_light_theme;
    }
    y += g2_h + 16.0;

    // Group 3: Standalone HUD Frame
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Standalone HUD Frame",
        "Corner rounding for the independent Standalone HUD",
    );
    let g3_h = 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, g3_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 230.0,
        "Corner Radius",
        "0 px sharp · 1–5 px small · 6+ px native Windows 11 rounded",
    );
    let rad_str = format!("{} px", st.draft.panel.corner_radius);
    if let Some(v) = ui.slider(
        SLD_RADIUS,
        RectF::new(ix + iw - 220.0, ry + 4.0, 220.0, 26.0),
        st.draft.panel.corner_radius as f32,
        0.0,
        20.0,
        &rad_str,
    ) {
        st.draft.panel.corner_radius = v.round() as i32;
        *appearance_changed = true;
    }
    y += g3_h + 18.0;

    y - start_y + 8.0
}

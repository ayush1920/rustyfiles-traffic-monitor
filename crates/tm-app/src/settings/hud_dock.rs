//! Tab 1: Unified HUD & Dock — Independent RustyFiles Dock and Standalone HUD toggles,
//! merged Floating capabilities (custom TrafficMonitor skins, click-through, lock position,
//! hide in fullscreen, expanded skin info, swap up/down), multi-monitor Free-Flow placement
//! with reset-on-toggle safety, Display Items & Custom Labels, Layout/Units, and Interaction.

use super::{
    ALIGNMENTS, DD_HUD_SKIN, DD_HUD_SKIN_DARK, DD_HUD_SKIN_LIGHT, DD_PANEL_DBL, DeferredAction,
    EDGES, INP_CUSTOM_LABEL, INP_DBL_EXE, SLD_ITEM_SPACE, SettingsState, dbl_action_names,
    dbl_action_to_idx, idx_to_dbl_action, idx_to_layer, layer_to_idx, sync_items_to_draft,
};
use crate::fluent_ui::{BtnVariant, FluentUi, RectF, TextAlign, TextStyle};
use tm_config::{AppConfig, PanelPlacementMode};
use tm_core::{DisplayItem, DoubleClickAction, DriveSpaceDisplay, MemoryDisplay, SpeedUnit};

pub(super) fn draw_drive_picker_row(
    ui: &mut FluentUi<'_>,
    st: &mut SettingsState,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    ui.row_label(
        x,
        y,
        w - 230.0,
        "Storage Drives & Format",
        "Pick which drives appear when Drive Space is enabled",
    );
    let fmt_idx = st.draft.general.drive_space_display.as_i32().clamp(0, 2) as usize;
    if let Some(i) = ui.segmented(
        RectF::new(x + w - 222.0, y + 3.0, 222.0, 28.0),
        &["Percent %", "Used / Total", "Free"],
        fmt_idx,
    ) {
        st.draft.general.drive_space_display = DriveSpaceDisplay::from_i32(i as i32);
    }
    let chip_y = y + 40.0;
    let mut cx = x;
    let all_active = st.draft.general.selected_drives.is_empty();
    if ui.chip(RectF::new(cx, chip_y, 70.0, 26.0), "Auto", all_active) {
        st.draft.general.selected_drives.clear();
    }
    cx += 76.0;
    let drives = st.live_snap.drives.clone();
    if drives.is_empty() {
        ui.p.draw_text(
            "Fixed volumes will appear automatically",
            RectF::new(cx + 4.0, chip_y, (w - (cx - x)).max(60.0), 26.0),
            TextStyle::Small,
            TextAlign::Left,
            ui.pal.text_faint,
        );
    } else {
        for d in drives.iter().take(6) {
            let lbl = format!("{} {}%", d.mount, d.used_percent);
            let cw_chip = (lbl.chars().count() as f32 * 7.4 + 18.0).clamp(64.0, 120.0);
            if cx + cw_chip > x + w {
                break;
            }
            let selected = st
                .draft
                .general
                .selected_drives
                .iter()
                .any(|m| m.eq_ignore_ascii_case(&d.mount));
            if ui.chip(RectF::new(cx, chip_y, cw_chip, 26.0), &lbl, selected) {
                if selected {
                    st.draft
                        .general
                        .selected_drives
                        .retain(|m| !m.eq_ignore_ascii_case(&d.mount));
                } else {
                    st.draft.general.selected_drives.push(d.mount.clone());
                }
            }
            cx += cw_chip + 6.0;
        }
    }
    74.0
}

pub(super) fn draw_tab_hud_dock(
    ui: &mut FluentUi<'_>,
    st: &mut SettingsState,
    vp: RectF,
    pad: f32,
    action: &mut DeferredAction,
) -> f32 {
    let cw = vp.w - pad * 2.0;
    let mut y = vp.y + 14.0 - ui.ui.scroll_y;
    let start_y = y;
    let ix = pad + 14.0;
    let iw = cw - 28.0;

    // ---- Group 1A: RustyFiles Dock Output (Independent Toggle) ----
    let dock_on = st.draft.panel.enable_dock;
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Display Outputs",
        "Enable RustyFiles Dock, Standalone HUD, Taskbar Window, or any combination",
    );
    let dock_rows = if dock_on { 3 } else { 1 };
    let dock_h = dock_rows as f32 * 46.0 + 12.0;
    ui.section_card(RectF::new(pad, y, cw, dock_h));
    let mut ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 70.0,
        "RustyFiles Dock Module",
        "Embed live stats natively inside a RustyFiles Dock island slot",
    );
    if ui.toggle(ix + iw - 40.0, ry + 7.0, dock_on) {
        st.draft.panel.set_dock_enabled(!dock_on);
    }
    if dock_on {
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        let (seg, at_end) = st.draft.panel.dock_slot_parts();
        ui.row_label(
            ix,
            ry,
            iw - 332.0,
            "Dock Segment & Edge",
            "Left, Center, or Right island and Start or End slot",
        );
        if let Some(new_seg) = ui.segmented(
            RectF::new(ix + iw - 324.0, ry + 3.0, 184.0, 28.0),
            &["Left", "Center", "Right"],
            seg as usize,
        ) {
            st.draft.panel.set_dock_slot(new_seg as u8, at_end);
        }
        if let Some(side) = ui.segmented(
            RectF::new(ix + iw - 132.0, ry + 3.0, 132.0, 28.0),
            &["Start", "End"],
            usize::from(at_end),
        ) {
            st.draft.panel.set_dock_slot(seg, side == 1);
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 130.0,
            "Dock Target Monitor",
            "Zero-indexed display hosting the RustyFiles Dock",
        );
        if let Some(m) = ui.stepper(
            RectF::new(ix + iw - 116.0, ry + 3.0, 116.0, 28.0),
            st.draft.panel.monitor as i32,
            1,
            0,
            7,
            "",
        ) {
            st.draft.panel.monitor = m as u32;
        }
    }
    y += dock_h + 12.0;

    // ---- Group 1B: Standalone HUD Output (Independent Toggle + Merged Floating Settings) ----
    let hud_on = st.draft.panel.enable_standalone;
    let hud_mode = st.draft.panel.effective_standalone_mode();
    let is_edge = hud_mode == PanelPlacementMode::EdgeSnap;
    let skin_adapt = st.draft.panel.skin_auto_adapt;
    let hud_h = if !hud_on {
        46.0 + 12.0
    } else {
        let placement_rows = if is_edge { 3 } else { 2 }; // Mode + Edge/Align (if edge) + Layer
        let pos_row = 1; // Drag / Monitor status + Reset Position
        let behavior_block_h = 66.0; // 4 standalone toggles in 2 cols x 2 rows
        let skin_rows_h = 46.0 * 2.0 + if skin_adapt { 38.0 } else { 0.0 };
        46.0 // Enable toggle row
            + placement_rows as f32 * 46.0
            + pos_row as f32 * 46.0
            + behavior_block_h
            + skin_rows_h
            + 20.0
    };
    ui.section_card(RectF::new(pad, y, cw, hud_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 70.0,
        "Standalone HUD Module",
        "Independent desktop HUD (toggling resets location to primary screen)",
    );
    if ui.toggle(ix + iw - 40.0, ry + 7.0, hud_on) {
        st.draft.panel.set_standalone_enabled(!hud_on);
    }

    if hud_on {
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);

        ui.row_label(
            ix,
            ry,
            iw - 214.0,
            "HUD Placement",
            "Drag freely anywhere on desktop or snap cleanly along a screen edge",
        );
        if let Some(m) = ui.segmented(
            RectF::new(ix + iw - 206.0, ry + 3.0, 206.0, 28.0),
            &["Free-Flow", "Edge Snap"],
            usize::from(is_edge),
        ) {
            if m == 0 {
                st.draft.panel.placement_mode = PanelPlacementMode::FreeFlow;
            } else {
                st.draft.panel.placement_mode = PanelPlacementMode::EdgeSnap;
                if st.draft.panel.edge == "auto" {
                    st.draft.panel.edge = "bottom".into();
                }
            }
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);

        if is_edge {
            ui.row_label(
                ix,
                ry,
                iw - 246.0,
                "Screen Edge",
                "Monitor work-area edge (stays clear of taskbar)",
            );
            let e_idx = EDGES
                .iter()
                .position(|e| *e == st.draft.panel.edge)
                .unwrap_or(0);
            if let Some(i) = ui.segmented(
                RectF::new(ix + iw - 238.0, ry + 3.0, 238.0, 28.0),
                &["Bottom", "Top", "Left", "Right"],
                e_idx,
            ) {
                st.draft.panel.edge = EDGES[i].into();
            }
            ry += 46.0;
            ui.divider(ix, ry - 6.0, iw);

            ui.row_label(
                ix,
                ry,
                iw - 290.0,
                "Edge Alignment & Monitor",
                "Position along edge and display index (auto-recovers if unplugged)",
            );
            let a_idx = ALIGNMENTS
                .iter()
                .position(|a| *a == st.draft.panel.alignment)
                .unwrap_or(0);
            if let Some(i) = ui.segmented(
                RectF::new(ix + iw - 282.0, ry + 3.0, 174.0, 28.0),
                &["Left", "Center", "Right"],
                a_idx,
            ) {
                st.draft.panel.alignment = ALIGNMENTS[i].into();
            }
            if let Some(m) = ui.stepper(
                RectF::new(ix + iw - 100.0, ry + 3.0, 100.0, 28.0),
                st.draft.panel.monitor as i32,
                1,
                0,
                7,
                "Mon",
            ) {
                st.draft.panel.monitor = m as u32;
            }
            ry += 46.0;
            ui.divider(ix, ry - 6.0, iw);
        }

        ui.row_label(
            ix,
            ry,
            iw - 236.0,
            "Window Layer",
            "On Top floats above apps · Desktop pins behind apps (Rainmeter-style)",
        );
        if let Some(l) = ui.segmented(
            RectF::new(ix + iw - 228.0, ry + 3.0, 228.0, 28.0),
            &["On Top", "Normal", "Desktop"],
            layer_to_idx(st.draft.panel.window_layer),
        ) {
            st.draft.panel.window_layer = idx_to_layer(l);
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);

        // Remembered monitor & position + 1-click Reset Position
        let pos_sub = if st.draft.panel.free_x < 0 && st.draft.panel.free_y < 0 {
            "Auto-placed safely on primary screen · Drag HUD freely when unlocked".to_string()
        } else if !st.draft.panel.monitor_id.is_empty() {
            format!(
                "Screen {} at ({}, {}) · Auto-restores if display disconnects",
                st.draft.panel.monitor_id, st.draft.panel.free_x, st.draft.panel.free_y
            )
        } else {
            format!(
                "Position ({}, {}) · Strictly clamped inside active desktop",
                st.draft.panel.free_x, st.draft.panel.free_y
            )
        };
        ui.row_label(ix, ry, iw - 134.0, "Screen & Position Recovery", &pos_sub);
        if ui.button(
            RectF::new(ix + iw - 122.0, ry + 3.0, 122.0, 28.0),
            "Reset Position",
            BtnVariant::Secondary,
        ) {
            st.draft.panel.reset_position();
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);

        // Merged Floating Window behaviors (applied directly to Standalone HUD)
        let col_w = (iw - 16.0) * 0.5;
        let beh: [(&str, bool, fn(&mut AppConfig)); 4] = [
            ("Lock HUD Position", st.draft.panel.lock_position, |c| {
                c.panel.lock_position = !c.panel.lock_position
            }),
            ("Click-Through (Penetrate)", st.draft.panel.mouse_penetrate, |c| {
                c.panel.mouse_penetrate = !c.panel.mouse_penetrate
            }),
            (
                "Hide When Fullscreen",
                st.draft.panel.hide_when_fullscreen,
                |c| c.panel.hide_when_fullscreen = !c.panel.hide_when_fullscreen,
            ),
            (
                "Expanded Skin Layout",
                st.draft.panel.show_more_info,
                |c| c.panel.show_more_info = !c.panel.show_more_info,
            ),
        ];
        for (idx, (lbl, val, toggle_fn)) in beh.iter().enumerate() {
            let cx = ix + if idx % 2 == 0 { 0.0 } else { col_w + 16.0 };
            let cy = ry + (idx / 2) as f32 * 30.0;
            if ui.inline_toggle(RectF::new(cx, cy, col_w, 26.0), lbl, *val) {
                toggle_fn(&mut st.draft);
            }
        }
        ry += 64.0;
        ui.divider(ix, ry - 4.0, iw);

        // Custom Themes / TrafficMonitor Skins (merged from Floating into Standalone HUD!)
        ui.row_label(
            ix,
            ry + 2.0,
            iw - 336.0,
            "HUD Custom Theme / Skin",
            "Use built-in Fluent glass card or any TrafficMonitor XML/INI skin",
        );
        let sel_skin = if st.draft.panel.skin_selected.is_empty() {
            0
        } else {
            st.skins
                .iter()
                .position(|s| s == &st.draft.panel.skin_selected)
                .unwrap_or(0)
        };
        if let Some(idx) = ui.dropdown(
            DD_HUD_SKIN,
            RectF::new(ix + iw - 328.0, ry + 5.0, 200.0, 28.0),
            &st.skins,
            sel_skin,
        ) {
            st.draft.panel.skin_selected = if idx == 0 {
                String::new()
            } else {
                st.skins[idx].clone()
            };
        }
        if ui.button(
            RectF::new(ix + iw - 120.0, ry + 5.0, 120.0, 28.0),
            "Skins Folder",
            BtnVariant::Secondary,
        ) {
            *action = DeferredAction::OpenSkinsFolder;
        }
        ry += 46.0;
        ui.divider(ix, ry - 4.0, iw);

        ui.row_label(
            ix,
            ry + 2.0,
            iw - 60.0,
            "Auto-Adapt Skin to Dark / Light",
            "Switch custom HUD skin automatically when theme polarity changes",
        );
        if ui.toggle(ix + iw - 40.0, ry + 9.0, skin_adapt) {
            st.draft.panel.skin_auto_adapt = !st.draft.panel.skin_auto_adapt;
        }
        if skin_adapt {
            ry += 44.0;
            let half = (iw - 16.0) * 0.5;
            ui.p.draw_text(
                "Dark Skin",
                RectF::new(ix, ry + 2.0, 68.0, 24.0),
                TextStyle::Small,
                TextAlign::Left,
                ui.pal.text_muted,
            );
            let d_sel = st
                .skins
                .iter()
                .position(|s| s == &st.draft.panel.skin_name_dark_mode)
                .unwrap_or(0);
            if let Some(i) = ui.dropdown(
                DD_HUD_SKIN_DARK,
                RectF::new(ix + 72.0, ry, half - 76.0, 26.0),
                &st.skins,
                d_sel,
            ) {
                st.draft.panel.skin_name_dark_mode = if i == 0 {
                    String::new()
                } else {
                    st.skins[i].clone()
                };
            }
            ui.p.draw_text(
                "Light Skin",
                RectF::new(ix + half + 16.0, ry + 2.0, 68.0, 24.0),
                TextStyle::Small,
                TextAlign::Left,
                ui.pal.text_muted,
            );
            let l_sel = st
                .skins
                .iter()
                .position(|s| s == &st.draft.panel.skin_name_light_mode)
                .unwrap_or(0);
            if let Some(i) = ui.dropdown(
                DD_HUD_SKIN_LIGHT,
                RectF::new(ix + half + 88.0, ry, half - 88.0, 26.0),
                &st.skins,
                l_sel,
            ) {
                st.draft.panel.skin_name_light_mode = if i == 0 {
                    String::new()
                } else {
                    st.skins[i].clone()
                };
            }
        }
    }
    y += hud_h + 16.0;

    // ---- Group 1C: Explorer Taskbar Window ----
    let tb_on = st.draft.taskbar.show_taskbar_wnd;
    let tb_h = if tb_on { 8.0 * 46.0 + 12.0 } else { 46.0 + 12.0 };
    ui.section_card(RectF::new(pad, y, cw, tb_h));
    ry = y + 8.0;
    ui.row_label(
        ix,
        ry,
        iw - 70.0,
        "Show Taskbar Window",
        "Embed a compact 2-line meter in the Explorer taskbar",
    );
    if ui.toggle(ix + iw - 40.0, ry + 7.0, tb_on) {
        st.draft.taskbar.show_taskbar_wnd = !tb_on;
        st.draft.taskbar.taskbar_wnd_schema = true;
    }
    if tb_on {
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 214.0,
            "Taskbar Side",
            "Right is the default; Win11 left-aligned bars keep the window on the right",
        );
        if let Some(m) = ui.segmented(
            RectF::new(ix + iw - 206.0, ry + 3.0, 206.0, 28.0),
            &["Right", "Left"],
            usize::from(st.draft.taskbar.tbar_wnd_on_left),
        ) {
            st.draft.taskbar.tbar_wnd_on_left = m == 1;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 70.0,
            "Snap Next To Start",
            "Place a left-side window beside the Start button",
        );
        if ui.toggle(ix + iw - 40.0, ry + 7.0, st.draft.taskbar.tbar_wnd_snap) {
            st.draft.taskbar.tbar_wnd_snap = !st.draft.taskbar.tbar_wnd_snap;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 70.0,
            "Avoid Widgets Overlap",
            "Leave Win11 widget space when the taskbar is left-aligned",
        );
        if ui.toggle(
            ix + iw - 40.0,
            ry + 7.0,
            st.draft.taskbar.avoid_overlap_with_widgets,
        ) {
            st.draft.taskbar.avoid_overlap_with_widgets =
                !st.draft.taskbar.avoid_overlap_with_widgets;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 70.0,
            "Secondary Display",
            "Show the taskbar window on a secondary monitor instead of the primary bar",
        );
        if ui.toggle(
            ix + iw - 40.0,
            ry + 7.0,
            st.draft.taskbar.show_taskbar_wnd_in_secondary_display,
        ) {
            st.draft.taskbar.show_taskbar_wnd_in_secondary_display =
                !st.draft.taskbar.show_taskbar_wnd_in_secondary_display;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 130.0,
            "Secondary Display Index",
            "Zero-based secondary taskbar index",
        );
        if let Some(m) = ui.stepper(
            RectF::new(ix + iw - 116.0, ry + 3.0, 116.0, 28.0),
            st.draft.taskbar.secondary_display_index as i32,
            1,
            0,
            7,
            "",
        ) {
            st.draft.taskbar.secondary_display_index = m as usize;
        }
        ry += 46.0;
        ui.divider(ix, ry - 6.0, iw);
        ui.row_label(
            ix,
            ry,
            iw - 250.0,
            "Horizontal / Vertical Offset",
            "Nudge the embedded window after automatic placement",
        );
        if let Some(v) = ui.stepper(
            RectF::new(ix + iw - 242.0, ry + 3.0, 116.0, 28.0),
            st.draft.taskbar.window_offset_left,
            1,
            -800,
            800,
            "x",
        ) {
            st.draft.taskbar.window_offset_left = v;
        }
        if let Some(v) = ui.stepper(
            RectF::new(ix + iw - 118.0, ry + 3.0, 118.0, 28.0),
            st.draft.taskbar.window_offset_top,
            1,
            -20,
            20,
            "y",
        ) {
            st.draft.taskbar.window_offset_top = v;
        }
    }
    y += tb_h + 16.0;

    // ---- Group 2: Display Items, Order & Exact Labels ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Display Items & Custom Labels",
        "Blank = no label · Exact text & colons preserved",
    );
    let drive_space_on = st.draft.display_item_set().contains(DisplayItem::DriveSpace);
    let item_h = 27.0;
    let list_inner_h = st.item_entries.len() as f32 * item_h;
    let g2_h = list_inner_h + 56.0 + if drive_space_on { 82.0 } else { 0.0 };
    ui.section_card(RectF::new(pad, y, cw, g2_h));

    let mut swap_op: Option<(usize, usize)> = None;
    for i in 0..st.item_entries.len() {
        let row_y = y + 6.0 + i as f32 * item_h;
        let rr = RectF::new(pad + 6.0, row_y, cw - 12.0, item_h);
        let is_sel = i == st.selected_item;
        let hov = ui.hovered(rr);
        if is_sel {
            ui.p.fill_rounded(rr, 5.0, ui.pal.control_active);
        } else if hov {
            ui.p.fill_rounded(rr, 5.0, ui.pal.control_hover);
        }

        let chk = RectF::new(rr.x + 8.0, row_y + 5.5, 16.0, 16.0);
        let en = st.item_entries[i].enabled;
        ui.p.fill_rounded(
            chk,
            4.0,
            if en { ui.pal.accent_fill } else { ui.pal.control },
        );
        ui.p.stroke_rounded(
            chk,
            4.0,
            1.0,
            if en { ui.pal.accent_hi } else { ui.pal.border },
        );
        if en {
            ui.p.draw_checkmark(chk, ui.pal.on_accent);
        }
        if ui.clicked_in(chk) {
            st.item_entries[i].enabled = !en;
            if !en
                && let Some(bi) = st.item_entries[i].builtin
                && let Some(req) = bi.required_hardware()
            {
                let mut hw = st.draft.hardware_items();
                hw.set_enabled(req, true);
                st.draft.general.hardware_monitor_item = hw.0;
            }
            st.selected_item = i;
            st.custom_label_buf = st.item_entries[i].label.clone();
            sync_items_to_draft(st);
        }

        let title_r = RectF::new(chk.right() + 10.0, row_y, 186.0, item_h);
        ui.p.draw_text(
            &st.item_entries[i].title,
            title_r,
            if en {
                TextStyle::Control
            } else {
                TextStyle::RowSub
            },
            TextAlign::Left,
            if en {
                ui.pal.text
            } else {
                ui.pal.text_muted
            },
        );

        let is_blank = st.item_entries[i].label.is_empty();
        let lbl_shown = if is_blank {
            "No label"
        } else {
            st.item_entries[i].label.as_str()
        };
        let badge = RectF::new(title_r.right() + 8.0, row_y + 3.5, 134.0, 20.0);
        ui.p.fill_rounded(badge, 4.0, ui.pal.control);
        ui.p.draw_text(
            lbl_shown,
            badge.inset(7.0, 0.0),
            if is_blank {
                TextStyle::Small
            } else {
                TextStyle::MonoSmall
            },
            TextAlign::Left,
            if is_blank {
                ui.pal.text_faint
            } else {
                ui.pal.text_muted
            },
        );

        let up_r = RectF::new(rr.right() - 56.0, row_y + 2.5, 24.0, 22.0);
        let dn_r = RectF::new(rr.right() - 28.0, row_y + 2.5, 24.0, 22.0);
        if ui.button(up_r, "↑", BtnVariant::Ghost) && i > 0 {
            swap_op = Some((i, i - 1));
        }
        if ui.button(dn_r, "↓", BtnVariant::Ghost) && i + 1 < st.item_entries.len() {
            swap_op = Some((i, i + 1));
        }
        let row_hit = RectF::new(
            chk.right() + 4.0,
            row_y,
            (up_r.x - chk.right() - 8.0).max(10.0),
            item_h,
        );
        if ui.clicked_in(row_hit) {
            st.selected_item = i;
            st.custom_label_buf = st.item_entries[i].label.clone();
        }
    }
    if let Some((a, b)) = swap_op {
        st.item_entries.swap(a, b);
        st.selected_item = b;
        sync_items_to_draft(st);
    }

    let mut ey = y + list_inner_h + 12.0;
    ui.divider(ix, ey - 4.0, iw);
    let sel_title = st
        .item_entries
        .get(st.selected_item)
        .map(|e| e.title.as_str())
        .unwrap_or("Item");
    ui.p.draw_text(
        &format!("Label · {sel_title}"),
        RectF::new(ix, ey + 2.0, 158.0, 28.0),
        TextStyle::Small,
        TextAlign::Left,
        ui.pal.text_muted,
    );
    ui.text_input(
        INP_CUSTOM_LABEL,
        RectF::new(ix + 160.0, ey + 3.0, (iw - 418.0).max(110.0), 26.0),
        &st.custom_label_buf,
        "Empty = no label",
    );
    if ui.button(
        RectF::new(ix + iw - 250.0, ey + 3.0, 74.0, 26.0),
        "No Label",
        BtnVariant::Secondary,
    ) && let Some(e) = st.item_entries.get_mut(st.selected_item)
    {
        st.custom_label_buf.clear();
        e.label.clear();
        sync_items_to_draft(st);
    }
    if ui.button(
        RectF::new(ix + iw - 170.0, ey + 3.0, 72.0, 26.0),
        "All Blank",
        BtnVariant::Ghost,
    ) {
        for e in &mut st.item_entries {
            e.label.clear();
        }
        st.custom_label_buf.clear();
        sync_items_to_draft(st);
    }
    if ui.button(
        RectF::new(ix + iw - 92.0, ey + 3.0, 92.0, 26.0),
        "Reset All",
        BtnVariant::Ghost,
    ) {
        for e in &mut st.item_entries {
            if let Some(bi) = e.builtin {
                e.label = bi.default_label(false).to_string();
            }
        }
        if let Some(e) = st.item_entries.get(st.selected_item) {
            st.custom_label_buf = e.label.clone();
        }
        sync_items_to_draft(st);
    }
    ey += 40.0;

    if drive_space_on {
        ui.divider(ix, ey - 4.0, iw);
        draw_drive_picker_row(ui, st, ix, ey + 2.0, iw);
    }
    y += g2_h + 16.0;

    // ---- Group 3: Layout, Units & Graphs ----
    y = ui.section_heading(
        pad,
        y,
        cw,
        "Layout, Units & Graphs",
        "Compact formatting for HUD & Dock",
    );
    let extra_bar_h = if st.draft.taskbar.show_status_bar {
        44.0
    } else {
        0.0
    };
    let extra_net_h = if st.draft.taskbar.show_netspeed_figure {
        44.0
    } else {
        0.0
    };
    let g3_h = 46.0 * 3.0 + 154.0 + extra_bar_h + extra_net_h + 22.0;
    ui.section_card(RectF::new(pad, y, cw, g3_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 310.0,
        "Row Layout & Memory",
        "Two-row compact stack vs single row, plus RAM mode",
    );
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 302.0, ry + 3.0, 128.0, 28.0),
        &["2 Rows", "1 Row"],
        usize::from(st.draft.taskbar.horizontal_arrange),
    ) {
        st.draft.taskbar.horizontal_arrange = i == 1;
    }
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 166.0, ry + 3.0, 166.0, 28.0),
        &["%", "Used", "Free"],
        st.draft.taskbar.format.memory_display.as_i32().clamp(0, 2) as usize,
    ) {
        st.draft.taskbar.format.memory_display = MemoryDisplay::from_i32(i as i32);
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    ui.row_label(
        ix,
        ry,
        iw - 320.0,
        "Speed Units & Scale",
        "Bytes (B/s) vs bits (b/s) and automatic or fixed scaling",
    );
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 312.0, ry + 3.0, 146.0, 28.0),
        &["Bytes B/s", "Bits b/s"],
        usize::from(!st.draft.taskbar.format.unit_byte),
    ) {
        st.draft.taskbar.format.unit_byte = i == 0;
    }
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 158.0, ry + 3.0, 158.0, 28.0),
        &["Auto", "KB/s", "MB/s"],
        st.draft.taskbar.format.speed_unit.as_i32().clamp(0, 2) as usize,
    ) {
        st.draft.taskbar.format.speed_unit = SpeedUnit::from_i32(i as i32);
    }
    ry += 46.0;
    ui.divider(ix, ry - 6.0, iw);

    let col_w = (iw - 16.0) * 0.5;
    let toggles: [(&str, bool, fn(&mut AppConfig)); 9] = [
        (
            "Short Speed Mode (K/s)",
            st.draft.taskbar.format.speed_short_mode,
            |c| c.taskbar.format.speed_short_mode = !c.taskbar.format.speed_short_mode,
        ),
        (
            "Space Before Unit",
            st.draft.taskbar.format.separate_value_unit_with_space,
            |c| {
                c.taskbar.format.separate_value_unit_with_space =
                    !c.taskbar.format.separate_value_unit_with_space
            },
        ),
        (
            "Hide Fixed Speed Unit",
            st.draft.taskbar.format.hide_unit,
            |c| c.taskbar.format.hide_unit = !c.taskbar.format.hide_unit,
        ),
        ("Hide % Symbol", st.draft.taskbar.format.hide_percent, |c| {
            c.taskbar.format.hide_percent = !c.taskbar.format.hide_percent
        }),
        ("Right-Align Values", st.draft.taskbar.value_right_align, |c| {
            c.taskbar.value_right_align = !c.taskbar.value_right_align
        }),
        ("Hover Tooltip (Dock & HUD)", st.draft.taskbar.show_tool_tip, |c| {
            c.taskbar.show_tool_tip = !c.taskbar.show_tool_tip
        }),
        ("Resource Usage Bars", st.draft.taskbar.show_status_bar, |c| {
            c.taskbar.show_status_bar = !c.taskbar.show_status_bar
        }),
        (
            "Rolling Net Speed Graph",
            st.draft.taskbar.show_netspeed_figure,
            |c| c.taskbar.show_netspeed_figure = !c.taskbar.show_netspeed_figure,
        ),
        (
            "Swap Upload / Download",
            st.draft.main_wnd.swap_up_down,
            |c| c.main_wnd.swap_up_down = !c.main_wnd.swap_up_down,
        ),
    ];
    for (idx, (lbl, val, toggle_fn)) in toggles.iter().enumerate() {
        let cx = ix + if idx % 2 == 0 { 0.0 } else { col_w + 16.0 };
        let cy = ry + (idx / 2) as f32 * 30.0;
        if ui.inline_toggle(RectF::new(cx, cy, col_w, 26.0), lbl, *val) {
            toggle_fn(&mut st.draft);
        }
    }
    ry += 154.0;
    if st.draft.taskbar.show_status_bar {
        ui.divider(ix, ry - 4.0, iw);
        ui.row_label(
            ix,
            ry + 2.0,
            iw - 300.0,
            "Usage Bar Style & Frame",
            "Bar vs line plot and optional dashed box",
        );
        if let Some(m) = ui.segmented(
            RectF::new(ix + iw - 292.0, ry + 5.0, 140.0, 28.0),
            &["Bar", "Line Plot"],
            usize::from(st.draft.taskbar.cm_graph_type),
        ) {
            st.draft.taskbar.cm_graph_type = m == 1;
        }
        if ui.inline_toggle(
            RectF::new(ix + iw - 144.0, ry + 5.0, 144.0, 28.0),
            "Dashed Outline",
            st.draft.taskbar.show_graph_dashed_box,
        ) {
            st.draft.taskbar.show_graph_dashed_box = !st.draft.taskbar.show_graph_dashed_box;
        }
        ry += 44.0;
    }
    if st.draft.taskbar.show_netspeed_figure {
        ui.divider(ix, ry - 4.0, iw);
        ui.row_label(
            ix,
            ry + 2.0,
            iw - 250.0,
            "Net Speed Graph Scale",
            "Ceiling for the rolling traffic chart",
        );
        if let Some(v) = ui.stepper(
            RectF::new(ix + iw - 242.0, ry + 5.0, 120.0, 28.0),
            st.draft.taskbar.netspeed_figure_max_value as i32,
            64,
            16,
            100_000,
            "",
        ) {
            st.draft.taskbar.netspeed_figure_max_value = v as u64;
        }
        if let Some(u) = ui.segmented(
            RectF::new(ix + iw - 114.0, ry + 5.0, 114.0, 28.0),
            &["KB/s", "MB/s"],
            usize::from(st.draft.taskbar.netspeed_figure_max_value_unit != 0),
        ) {
            st.draft.taskbar.netspeed_figure_max_value_unit = u as u8;
        }
        ry += 44.0;
    }
    ui.divider(ix, ry - 4.0, iw);
    ui.row_label(
        ix,
        ry + 2.0,
        iw - 414.0,
        "Spacing, Margin & Digits",
        "Column gap, vertical offset, and speed width",
    );
    let sp_str = format!("{} px", st.draft.taskbar.item_space);
    if let Some(v) = ui.slider(
        SLD_ITEM_SPACE,
        RectF::new(ix + iw - 408.0, ry + 6.0, 148.0, 26.0),
        st.draft.taskbar.item_space as f32,
        0.0,
        24.0,
        &sp_str,
    ) {
        st.draft.taskbar.item_space = v.round() as i32;
    }
    if let Some(vm) = ui.stepper(
        RectF::new(ix + iw - 252.0, ry + 5.0, 110.0, 28.0),
        st.draft.taskbar.vertical_margin,
        1,
        -10,
        10,
        "px",
    ) {
        st.draft.taskbar.vertical_margin = vm;
    }
    let dig_idx = st.draft.taskbar.digits_number.clamp(3, 5) - 3;
    if let Some(i) = ui.segmented(
        RectF::new(ix + iw - 134.0, ry + 5.0, 134.0, 28.0),
        &["3 ch", "4 ch", "5 ch"],
        dig_idx,
    ) {
        st.draft.taskbar.digits_number = i + 3;
    }
    y += g3_h + 16.0;

    // ---- Group 4: Interaction ----
    y = ui.section_heading(pad, y, cw, "Interaction", "Double-click behavior on HUD");
    let spec_app = st.draft.taskbar.double_click_action == DoubleClickAction::SpecificApp;
    let g4_h = 46.0 + if spec_app { 38.0 } else { 0.0 } + 10.0;
    ui.section_card(RectF::new(pad, y, cw, g4_h));
    ry = y + 8.0;

    ui.row_label(
        ix,
        ry,
        iw - 230.0,
        "Double-Click Action",
        "Action triggered when double-clicking the HUD panel",
    );
    let actions = dbl_action_names();
    if let Some(idx) = ui.dropdown(
        DD_PANEL_DBL,
        RectF::new(ix + iw - 220.0, ry + 3.0, 220.0, 28.0),
        &actions,
        dbl_action_to_idx(st.draft.taskbar.double_click_action),
    ) {
        st.draft.taskbar.double_click_action = idx_to_dbl_action(idx);
    }
    if spec_app {
        ry += 44.0;
        ui.p.draw_text(
            "App Path",
            RectF::new(ix, ry + 3.0, 74.0, 24.0),
            TextStyle::Small,
            TextAlign::Left,
            ui.pal.text_muted,
        );
        ui.text_input(
            INP_DBL_EXE,
            RectF::new(ix + 78.0, ry + 1.0, (iw - 168.0).max(120.0), 26.0),
            &st.draft.taskbar.double_click_exe,
            r"C:\Windows\System32\Taskmgr.exe",
        );
        if ui.button(
            RectF::new(ix + iw - 82.0, ry + 1.0, 82.0, 26.0),
            "Browse...",
            BtnVariant::Secondary,
        ) {
            *action = DeferredAction::BrowsePanelApp;
        }
    }
    y += g4_h + 18.0;

    y - start_y + 8.0
}

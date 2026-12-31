//! Tab 2: Plugins — Capability-driven AI Quota Providers (Auto/Manual credential detection,
//! unified Weekly/Monthly/Bonus/Overage controls, 1-click visible quota chips), Legacy DLLs,
//! and Portable Extensions.

use super::{
    DD_PROV_PROFILE, DeferredAction, INP_PORTABLE_JSON, INP_PROV_ACCOUNT, INP_PROV_CREDS,
    INP_PROV_HUB, INP_PROV_LABELS, INP_PROV_PROXY, PluginSelection, SettingsState,
    commit_provider_buffers, sync_provider_buffers,
};
use crate::fluent_ui::{BtnVariant, FluentUi, RectF, TextAlign, TextStyle};
use tm_config::{CredentialMode, PLATFORMS, ProviderFeatures, provider_capability};
use tm_engine::inspect_credentials;
use tm_engine::plugins::Extension;

struct DllView {
    name: String,
    loaded: bool,
}

pub(super) fn draw_tab_plugins(
    ui: &mut FluentUi<'_>,
    st: &mut SettingsState,
    vp: RectF,
    pad: f32,
    action: &mut DeferredAction,
) -> f32 {
    let rail_w = 190.0;
    let rail_r = RectF::new(0.0, vp.y, rail_w, vp.h);
    ui.p.fill_rect(
        rail_r,
        ui.pal.header_bg.with_alpha(ui.pal.header_bg.a * 0.58),
    );
    ui.p.line(rail_w, vp.y, rail_w, vp.bottom(), 1.0, ui.pal.hairline);

    // ---- Left Rail ----
    let mut ry = vp.y + 12.0;
    ui.p.draw_text(
        "AI QUOTA PROVIDERS",
        RectF::new(14.0, ry, rail_w - 28.0, 16.0),
        TextStyle::Small,
        TextAlign::Left,
        ui.pal.text_faint,
    );
    ry += 22.0;

    for (i, name) in PLATFORMS.iter().enumerate() {
        let item_r = RectF::new(10.0, ry, rail_w - 20.0, 32.0);
        let selected = matches!(st.plugin_sel, PluginSelection::Builtin(x) if x == i);
        let enabled = st.draft.providers.sources[i].enabled;
        let live_st = st.provider_statuses.get(i);
        let dot_col = if !enabled {
            ui.pal.text_faint.with_alpha(0.45)
        } else if let Some(ls) = live_st {
            if ls.status == "Connected" {
                ui.pal.green
            } else if ls.status == "Stale" || ls.status == "Loading" {
                ui.pal.amber
            } else {
                ui.pal.red
            }
        } else {
            ui.pal.green
        };

        let hov = ui.hovered(item_r);
        if selected {
            ui.p.fill_rounded(item_r, 6.0, ui.pal.control_active);
            ui.p.stroke_rounded(item_r, 6.0, 1.0, ui.pal.accent_hi);
        } else if hov {
            ui.p.fill_rounded(item_r, 6.0, ui.pal.control_hover);
        }
        ui.p.draw_icon(
            name,
            ui.pal.dark,
            RectF::new(item_r.x + 10.0, item_r.y + 9.0, 14.0, 14.0),
        );
        ui.p.draw_text(
            name,
            RectF::new(item_r.x + 30.0, item_r.y, item_r.w - 48.0, item_r.h),
            if selected {
                TextStyle::ControlBold
            } else {
                TextStyle::Control
            },
            TextAlign::Left,
            if selected || enabled {
                ui.pal.text
            } else {
                ui.pal.text_muted
            },
        );
        ui.p.fill_circle(
            item_r.right() - 12.0,
            item_r.y + item_r.h * 0.5,
            3.2,
            dot_col,
        );
        if ui.clicked_in(item_r) {
            commit_provider_buffers(st);
            st.plugin_sel = PluginSelection::Builtin(i);
            ui.ui.scroll_y = 0.0;
            ui.ui.focused_input = None;
            sync_provider_buffers(st);
        }
        ry += 36.0;
    }

    ry += 8.0;
    ui.divider(14.0, ry, rail_w - 28.0);
    ry += 10.0;
    ui.p.draw_text(
        "LEGACY & PORTABLE",
        RectF::new(14.0, ry, rail_w - 28.0, 16.0),
        TextStyle::Small,
        TextAlign::Left,
        ui.pal.text_faint,
    );
    ry += 22.0;

    if st.dlls.is_empty() && st.extensions.is_empty() {
        ui.p.draw_text(
            "No external plugins",
            RectF::new(14.0, ry, rail_w - 28.0, 22.0),
            TextStyle::Small,
            TextAlign::Left,
            ui.pal.text_faint,
        );
    } else {
        for idx in 0..st.dlls.len() {
            let dll = DllView {
                name: st.dlls[idx].name.clone(),
                loaded: st.dlls[idx].loaded,
            };
            let item_r = RectF::new(10.0, ry, rail_w - 20.0, 30.0);
            let selected = matches!(st.plugin_sel, PluginSelection::Dll(x) if x == idx);
            if selected {
                ui.p.fill_rounded(item_r, 6.0, ui.pal.control_active);
                ui.p.stroke_rounded(item_r, 6.0, 1.0, ui.pal.accent_hi);
            } else if ui.hovered(item_r) {
                ui.p.fill_rounded(item_r, 6.0, ui.pal.control_hover);
            }
            ui.p.draw_text(
                &dll.name,
                RectF::new(item_r.x + 10.0, item_r.y, item_r.w - 26.0, item_r.h),
                if selected {
                    TextStyle::ControlBold
                } else {
                    TextStyle::Control
                },
                TextAlign::Left,
                if dll.loaded {
                    ui.pal.text
                } else {
                    ui.pal.text_muted
                },
            );
            ui.p.fill_circle(
                item_r.right() - 11.0,
                item_r.y + item_r.h * 0.5,
                3.0,
                if dll.loaded {
                    ui.pal.green
                } else {
                    ui.pal.text_faint
                },
            );
            if ui.clicked_in(item_r) {
                commit_provider_buffers(st);
                st.plugin_sel = PluginSelection::Dll(idx);
                ui.ui.scroll_y = 0.0;
                ui.ui.focused_input = None;
            }
            ry += 34.0;
        }
        for idx in 0..st.extensions.len() {
            let ext = st.extensions[idx].clone();
            if let Extension::Process { name, path } = &ext {
                let item_r = RectF::new(10.0, ry, rail_w - 20.0, 30.0);
                let selected = matches!(st.plugin_sel, PluginSelection::Portable(x) if x == idx);
                let enabled = st.draft.providers.plugins.contains(path);
                if selected {
                    ui.p.fill_rounded(item_r, 6.0, ui.pal.control_active);
                    ui.p.stroke_rounded(item_r, 6.0, 1.0, ui.pal.accent_hi);
                } else if ui.hovered(item_r) {
                    ui.p.fill_rounded(item_r, 6.0, ui.pal.control_hover);
                }
                ui.p.draw_text(
                    name,
                    RectF::new(item_r.x + 10.0, item_r.y, item_r.w - 26.0, item_r.h),
                    if selected {
                        TextStyle::ControlBold
                    } else {
                        TextStyle::Control
                    },
                    TextAlign::Left,
                    ui.pal.text,
                );
                ui.p.fill_circle(
                    item_r.right() - 11.0,
                    item_r.y + item_r.h * 0.5,
                    3.0,
                    if enabled {
                        ui.pal.green
                    } else {
                        ui.pal.text_faint
                    },
                );
                if ui.clicked_in(item_r) {
                    commit_provider_buffers(st);
                    st.plugin_sel = PluginSelection::Portable(idx);
                    ui.ui.scroll_y = 0.0;
                    ui.ui.focused_input = None;
                    sync_provider_buffers(st);
                }
                ry += 34.0;
            }
        }
    }

    if ui.button(
        RectF::new(12.0, vp.bottom() - 40.0, rail_w - 24.0, 28.0),
        "Open Plugins Folder",
        BtnVariant::Secondary,
    ) {
        *action = DeferredAction::OpenPluginsFolder;
    }

    // ---- Right Detail Pane ----
    let px = rail_w + pad;
    let pw = (vp.w - rail_w - pad * 2.0).max(260.0);
    let mut y = vp.y + 14.0 - ui.ui.scroll_y;
    let start_y = y;

    match st.plugin_sel.clone() {
        PluginSelection::Builtin(i) => {
            let cap = provider_capability(i).unwrap();
            let ix = px + 12.0;
            let iw = pw - 24.0;

            ui.p.draw_icon(cap.name, ui.pal.dark, RectF::new(px, y + 4.0, 18.0, 18.0));
            ui.p.draw_text(
                cap.name,
                RectF::new(px + 24.0, y, pw - 216.0, 18.0),
                TextStyle::Title,
                TextAlign::Left,
                ui.pal.text,
            );
            ui.p.draw_text(
                cap.description,
                RectF::new(px + 24.0, y + 19.0, pw - 216.0, 16.0),
                TextStyle::RowSub,
                TextAlign::Left,
                ui.pal.text_muted,
            );

            if ui.inline_toggle(
                RectF::new(px + pw - 196.0, y + 4.0, 92.0, 26.0),
                "Icon",
                st.draft.providers.sources[i].show_icon,
            ) {
                st.draft.providers.sources[i].show_icon = !st.draft.providers.sources[i].show_icon;
            }
            if ui.inline_toggle(
                RectF::new(px + pw - 98.0, y + 4.0, 98.0, 26.0),
                "Enable",
                st.draft.providers.sources[i].enabled,
            ) {
                st.draft.providers.sources[i].enabled = !st.draft.providers.sources[i].enabled;
            }
            y += 44.0;

            // Live Multi-Window Provider Style Preview Strip
            let prev = RectF::new(px, y, pw, 44.0);
            ui.section_card(prev);
            let o = &st.draft.providers.options[i];
            let s = &st.draft.providers.sources[i];
            let visible_specs: Vec<_> = cap
                .buckets
                .iter()
                .filter(|b| {
                    !s.hidden.iter().any(|h| h == b.key)
                        && !(b.period == tm_config::BucketPeriod::Weekly
                            && o.hide_weekly
                            && b.key != "a_wk")
                        && !(b.period == tm_config::BucketPeriod::Monthly
                            && o.hide_monthly
                            && cap
                                .buckets
                                .iter()
                                .any(|x| x.period != tm_config::BucketPeriod::Monthly))
                        && !(b.period == tm_config::BucketPeriod::Overage && !o.show_overage)
                })
                .take(if o.two_lines { 2 } else { 1 })
                .collect();
            let row_h = if visible_specs.len() > 1 { 19.0 } else { 36.0 };
            for (r_idx, bspec) in visible_specs.iter().enumerate() {
                let mut cx = prev.x + 12.0;
                let row_y = prev.y + 3.0 + r_idx as f32 * row_h;
                if s.show_icon {
                    if r_idx == 0 {
                        ui.p.draw_icon(
                            cap.name,
                            ui.pal.dark,
                            RectF::new(cx, row_y + (row_h - 14.0) * 0.5, 14.0, 14.0),
                        );
                    }
                    cx += 20.0;
                }
                let pct_v = if r_idx == 0 { 81u8 } else { 45u8 };
                let shown_pct = if o.count_up { 100 - pct_v } else { pct_v };
                if o.style == 3 {
                    ui.p.fill_circle(
                        cx + 4.0,
                        row_y + row_h * 0.5,
                        3.5,
                        ui.pal.health(shown_pct),
                    );
                    cx += 13.0;
                }
                let lbl = if o.hide_labels || (r_idx == 0 && s.show_icon && i == 2) {
                    ""
                } else {
                    bspec.short_label
                };
                let suffix = if o.hide_percent { "" } else { "%" };
                let amt = if o.show_amounts && cap.features.has(ProviderFeatures::AMOUNTS) {
                    " (162/200)"
                } else {
                    ""
                };
                let val_txt = if lbl.is_empty() {
                    format!("{shown_pct}{suffix}{amt}")
                } else {
                    format!("{lbl} {shown_pct}{suffix}{amt}")
                };
                let val_w = (val_txt.chars().count() as f32 * 7.2 + 8.0).max(38.0);
                if o.style == 4 {
                    let pill_w = val_w + if !o.hide_reset { 54.0 } else { 8.0 };
                    ui.p.fill_rounded(
                        RectF::new(cx - 4.0, row_y + 1.0, pill_w, row_h - 2.0),
                        (row_h - 2.0) * 0.5,
                        ui.pal.control_hover,
                    );
                }
                ui.p.draw_text(
                    &val_txt,
                    RectF::new(cx, row_y, val_w + 8.0, row_h),
                    TextStyle::MonoBold,
                    TextAlign::Left,
                    ui.pal.text,
                );
                cx += val_w + 4.0;
                if o.style == 2 {
                    ui.p.draw_pill_bar(
                        RectF::new(cx, row_y + (row_h - 5.0) * 0.5, 36.0, 5.0),
                        f32::from(shown_pct) / 100.0,
                        ui.pal.border,
                        ui.pal.health(shown_pct),
                    );
                    cx += 44.0;
                }
                if !o.hide_reset && o.style != 3 {
                    let t = if o.short_reset {
                        if r_idx == 0 { "3h" } else { "2d" }
                    } else if o.style == 1 {
                        if r_idx == 0 {
                            "· 3h 25m"
                        } else {
                            "· 2d 8h"
                        }
                    } else if r_idx == 0 {
                        "3h 25m"
                    } else {
                        "2d 8h"
                    };
                    ui.p.draw_text(
                        t,
                        RectF::new(cx, row_y, 76.0, row_h),
                        TextStyle::MonoSmall,
                        TextAlign::Left,
                        ui.pal.text_muted,
                    );
                }
            }
            y += 54.0;

            // ---- Group 1: Account & Credentials ----
            let cred_info =
                inspect_credentials(i, &st.draft.providers.sources[i], &st.draft.providers.hub_url);
            let live_status = st.provider_statuses.get(i).cloned();
            let status_badge = live_status.as_ref().map(|s| s.status.as_str()).unwrap_or(
                if cred_info.detected {
                    "Detected"
                } else {
                    "Not Linked"
                },
            );
            let is_manual = st.draft.providers.sources[i].uses_manual_credentials();
            let has_profiles = !cred_info.available_profiles.is_empty();
            let has_hub = cap.features.has(ProviderFeatures::HUB_URL);

            y = ui.section_heading(px, y, pw, "Account & Credentials", status_badge);
            let mut g1_h = 84.0;
            if is_manual {
                g1_h += 36.0;
            }
            if cap.features.has(ProviderFeatures::ACCOUNT_PICKER) {
                g1_h += if has_profiles { 38.0 } else { 34.0 };
            }
            if has_hub {
                g1_h += 34.0;
            }
            ui.section_card(RectF::new(px, y, pw, g1_h));
            let mut cy = y + 8.0;

            ui.row_label(ix, cy, iw - 236.0, "Credential Source", &cred_info.detail);
            if let Some(m) = ui.segmented(
                RectF::new(ix + iw - 228.0, cy + 3.0, 134.0, 28.0),
                &["Auto", "Manual"],
                usize::from(is_manual),
            ) {
                let src = &mut st.draft.providers.sources[i];
                if m == 0 {
                    src.credential_mode = CredentialMode::Auto;
                    src.credentials_path.clear();
                    src.snapshot.clear();
                } else {
                    src.credential_mode = CredentialMode::Manual;
                }
            }
            if ui.button(
                RectF::new(ix + iw - 86.0, cy + 3.0, 86.0, 28.0),
                "Refresh",
                BtnVariant::Secondary,
            ) {
                *action = DeferredAction::RefreshProviders;
            }
            cy += 42.0;

            let src_pill = RectF::new(ix, cy, iw, 26.0);
            ui.p.fill_rounded(src_pill, 5.0, ui.pal.control);
            ui.p.fill_circle(
                src_pill.x + 10.0,
                src_pill.y + 13.0,
                3.2,
                if cred_info.detected {
                    ui.pal.green
                } else {
                    ui.pal.amber
                },
            );
            let source_prefix = if is_manual {
                "Manual: "
            } else if cred_info.detected {
                "Detected: "
            } else {
                "Expected: "
            };
            ui.p.draw_text(
                &format!("{source_prefix}{}", cred_info.resolved_source),
                RectF::new(
                    src_pill.x + 20.0,
                    src_pill.y,
                    (src_pill.w - 26.0).max(40.0),
                    src_pill.h,
                ),
                TextStyle::MonoSmall,
                TextAlign::Left,
                ui.pal.text_muted,
            );
            cy += 34.0;

            if is_manual {
                let cur_path = st.draft.providers.sources[i]
                    .effective_manual_path()
                    .unwrap_or("")
                    .to_string();
                ui.p.draw_text(
                    "Cred / File",
                    RectF::new(ix, cy + 3.0, 74.0, 22.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                ui.text_input(
                    INP_PROV_CREDS,
                    RectF::new(ix + 78.0, cy, (iw - 216.0).max(100.0), 26.0),
                    &cur_path,
                    cap.auth.manual_hint,
                );
                if ui.button(
                    RectF::new(ix + iw - 130.0, cy, 74.0, 26.0),
                    "Browse...",
                    BtnVariant::Secondary,
                ) {
                    *action = DeferredAction::BrowseProviderCreds(i);
                }
                if ui.button(
                    RectF::new(ix + iw - 50.0, cy, 50.0, 26.0),
                    "Clear",
                    BtnVariant::Ghost,
                ) {
                    st.draft.providers.sources[i].credentials_path.clear();
                    st.draft.providers.sources[i].snapshot.clear();
                    st.draft.providers.sources[i].credential_mode = CredentialMode::Auto;
                }
                cy += 34.0;
            }

            if cap.features.has(ProviderFeatures::ACCOUNT_PICKER) {
                ui.p.draw_text(
                    cap.auth.account_label,
                    RectF::new(ix, cy + 4.0, 96.0, 22.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                if has_profiles {
                    let mut prof_items = vec!["Auto (Active Profile)".to_string()];
                    for p in &cred_info.available_profiles {
                        if !prof_items.iter().any(|x| x == p) {
                            prof_items.push(p.clone());
                        }
                    }
                    let cur_acc = st.draft.providers.sources[i].account.trim();
                    if !cur_acc.is_empty() && !prof_items.iter().any(|x| x == cur_acc) {
                        prof_items.push(cur_acc.to_string());
                    }
                    let sel_idx = if cur_acc.is_empty() {
                        0
                    } else {
                        prof_items.iter().position(|x| x == cur_acc).unwrap_or(0)
                    };
                    if let Some(picked) = ui.dropdown(
                        DD_PROV_PROFILE,
                        RectF::new(ix + 100.0, cy, (iw - 100.0).max(120.0), 28.0),
                        &prof_items,
                        sel_idx,
                    ) {
                        st.draft.providers.sources[i].account = if picked == 0 {
                            String::new()
                        } else {
                            prof_items[picked].clone()
                        };
                    }
                    cy += 36.0;
                } else {
                    let acc_val = st.draft.providers.sources[i].account.clone();
                    ui.text_input(
                        INP_PROV_ACCOUNT,
                        RectF::new(ix + 100.0, cy, (iw - 100.0).max(120.0), 26.0),
                        &acc_val,
                        cap.auth.account_placeholder,
                    );
                    cy += 32.0;
                }
            }

            if has_hub {
                let hub_val = st.draft.providers.hub_url.clone();
                ui.p.draw_text(
                    "Hub URL",
                    RectF::new(ix, cy + 3.0, 96.0, 22.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                ui.text_input(
                    INP_PROV_HUB,
                    RectF::new(ix + 100.0, cy, (iw - 100.0).max(120.0), 26.0),
                    &hub_val,
                    "Optional https://your-antigravity-hub",
                );
            }
            y += g1_h + 14.0;

            // ---- Group 2: Quota Windows & Presentation ----
            y = ui.section_heading(
                px,
                y,
                pw,
                "Quota Windows & Presentation",
                "Unified options + provider capabilities",
            );

            let o = &st.draft.providers.options[i];
            let mut opts: Vec<(&str, bool, u8)> = Vec::new();
            if cap.features.has(ProviderFeatures::DYNAMIC_SWITCHING) {
                opts.push(("Dynamic Switch (Active Only)", o.smart_mode, 0));
            }
            if cap.features.has(ProviderFeatures::WEEKLY_WINDOW) {
                opts.push(("Hide Weekly Limit (Wk)", o.hide_weekly, 1));
            }
            if cap.features.has(ProviderFeatures::MONTHLY_WINDOW) {
                opts.push(("Hide Monthly Limit (Mo)", o.hide_monthly, 12));
            }
            if cap.features.has(ProviderFeatures::AMOUNTS) {
                opts.push(("Show Amounts (used/limit)", o.show_amounts, 2));
            }
            if cap.features.has(ProviderFeatures::OVERAGE) {
                opts.push(("Show Overage Cap (Ov)", o.show_overage, 3));
            }
            opts.push(("Two Rows", o.two_lines, 10));
            opts.push(("Show Used Instead of Left", o.count_up, 9));
            opts.push(("Align Columns", o.align_columns, 4));
            opts.push(("Fixed-Width Digits", o.tabular_digits, 5));
            opts.push(("Dim Secondary Text", o.dim_secondary, 6));
            opts.push(("Hide Labels", o.hide_labels, 7));
            opts.push(("Hide % Symbol", o.hide_percent, 8));
            opts.push((
                if i == 0 {
                    "Profile in Tooltip"
                } else {
                    "Plan in Tooltip"
                },
                o.show_account,
                11,
            ));

            let mut chip_rows = 1usize;
            let mut sim_x = ix;
            for bspec in cap.buckets {
                let bw = (bspec.display_name.chars().count() as f32 * 6.8 + 18.0).clamp(74.0, 146.0);
                if sim_x + bw > ix + iw && sim_x > ix {
                    sim_x = ix;
                    chip_rows += 1;
                }
                sim_x += bw + 6.0;
            }
            let chips_block_h = 24.0 + chip_rows as f32 * 30.0;
            let toggles_rows = opts.len().div_ceil(2);
            let g2_h = 44.0 + 44.0 + chips_block_h + toggles_rows as f32 * 28.0 + 24.0;
            ui.section_card(RectF::new(px, y, pw, g2_h));
            cy = y + 8.0;

            ui.row_label(ix, cy, iw - 266.0, "Visual Style", "HUD presentation style");
            if let Some(sv) = ui.segmented(
                RectF::new(ix + iw - 258.0, cy + 3.0, 258.0, 28.0),
                &["Classic", "Typo", "Bars", "Dots", "Pills"],
                st.draft.providers.options[i].style.min(4) as usize,
            ) {
                st.draft.providers.options[i].style = sv as u8;
            }
            cy += 44.0;
            ui.divider(ix, cy - 5.0, iw);

            ui.row_label(
                ix,
                cy,
                iw - 190.0,
                "Reset Countdown",
                "Full timer, compact unit, or hidden",
            );
            let r_idx = if st.draft.providers.options[i].hide_reset {
                2
            } else if st.draft.providers.options[i].short_reset {
                1
            } else {
                0
            };
            if let Some(r) = ui.segmented(
                RectF::new(ix + iw - 182.0, cy + 3.0, 182.0, 28.0),
                &["Show", "Short", "Hide"],
                r_idx,
            ) {
                st.draft.providers.options[i].hide_reset = r == 2;
                st.draft.providers.options[i].short_reset = r == 1;
            }
            cy += 44.0;
            ui.divider(ix, cy - 5.0, iw);

            ui.p.draw_text(
                "Visible Quotas",
                RectF::new(ix, cy, 140.0, 18.0),
                TextStyle::Small,
                TextAlign::Left,
                ui.pal.text_muted,
            );
            ui.p.draw_text(
                "Click to show or hide bucket",
                RectF::new(ix + iw - 190.0, cy, 190.0, 18.0),
                TextStyle::Small,
                TextAlign::Right,
                ui.pal.text_faint,
            );
            cy += 22.0;
            let mut bx = ix;
            let mut by = cy;
            for bspec in cap.buckets {
                let bw = (bspec.display_name.chars().count() as f32 * 6.8 + 18.0).clamp(74.0, 146.0);
                if bx + bw > ix + iw && bx > ix {
                    bx = ix;
                    by += 30.0;
                }
                let visible = !st.draft.providers.sources[i]
                    .hidden
                    .iter()
                    .any(|h| h == bspec.key);
                if ui.chip(RectF::new(bx, by, bw, 24.0), bspec.display_name, visible) {
                    let hid = &mut st.draft.providers.sources[i].hidden;
                    if visible {
                        hid.push(bspec.key.to_string());
                    } else {
                        hid.retain(|h| h != bspec.key);
                    }
                }
                bx += bw + 6.0;
            }
            cy = by + 34.0;
            ui.divider(ix, cy - 4.0, iw);

            let half = (iw - 12.0) * 0.5;
            for (idx, (lbl, val, code)) in opts.iter().enumerate() {
                let tx = ix + if idx % 2 == 0 { 0.0 } else { half + 12.0 };
                let ty = cy + (idx / 2) as f32 * 28.0;
                if ui.inline_toggle(RectF::new(tx, ty, half, 25.0), lbl, *val) {
                    let opt = &mut st.draft.providers.options[i];
                    match *code {
                        0 => opt.smart_mode = !opt.smart_mode,
                        1 => opt.hide_weekly = !opt.hide_weekly,
                        12 => opt.hide_monthly = !opt.hide_monthly,
                        2 => opt.show_amounts = !opt.show_amounts,
                        3 => opt.show_overage = !opt.show_overage,
                        4 => opt.align_columns = !opt.align_columns,
                        5 => opt.tabular_digits = !opt.tabular_digits,
                        6 => opt.dim_secondary = !opt.dim_secondary,
                        7 => opt.hide_labels = !opt.hide_labels,
                        8 => opt.hide_percent = !opt.hide_percent,
                        9 => opt.count_up = !opt.count_up,
                        10 => opt.two_lines = !opt.two_lines,
                        _ => opt.show_account = !opt.show_account,
                    }
                }
            }
            y += g2_h + 14.0;

            // ---- Group 3: Sync & Overrides ----
            let has_proxy = cap.features.has(ProviderFeatures::PROXY);
            y = ui.section_heading(
                px,
                y,
                pw,
                "Sync & Label Overrides",
                "Polling interval and optional overrides",
            );
            let g3_h = 44.0 + if has_proxy { 34.0 } else { 0.0 } + 36.0 + 10.0;
            ui.section_card(RectF::new(px, y, pw, g3_h));
            cy = y + 8.0;

            ui.row_label(ix, cy, iw - 134.0, "Refresh Interval", "How often to poll quota usage");
            if let Some(sec) = ui.stepper(
                RectF::new(ix + iw - 126.0, cy + 3.0, 126.0, 26.0),
                st.draft.providers.sources[i].refresh_seconds as i32,
                15,
                15,
                3600,
                "s",
            ) {
                st.draft.providers.sources[i].refresh_seconds = sec as u32;
            }
            cy += 42.0;

            if has_proxy {
                let proxy_val = st.draft.providers.sources[i].proxy.clone();
                ui.p.draw_text(
                    "Proxy URL",
                    RectF::new(ix, cy + 3.0, 96.0, 22.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                ui.text_input(
                    INP_PROV_PROXY,
                    RectF::new(ix + 100.0, cy, (iw - 100.0).max(120.0), 26.0),
                    &proxy_val,
                    "Optional e.g. http://127.0.0.1:7890",
                );
                cy += 34.0;
            }

            let lbls_val = st.prov_labels_buf.clone();
            ui.p.draw_text(
                "Custom Labels",
                RectF::new(ix, cy + 3.0, 96.0, 22.0),
                TextStyle::Small,
                TextAlign::Left,
                ui.pal.text_muted,
            );
            ui.text_input(
                INP_PROV_LABELS,
                RectF::new(ix + 100.0, cy, (iw - 100.0).max(120.0), 26.0),
                &lbls_val,
                "Optional key=label e.g. primary=5h, codex_wk=Wk",
            );
            y += g3_h + 18.0;
        }
        PluginSelection::Dll(idx) => {
            if let Some(dll) = st.dlls.get(idx).cloned() {
                ui.row_label(
                    px,
                    y,
                    pw - 100.0,
                    &dll.name,
                    &format!("Legacy Windows DLL · {} · {} items", dll.file_name, dll.item_count),
                );
                let badge = RectF::new(px + pw - 86.0, y + 4.0, 86.0, 24.0);
                ui.p.fill_rounded(
                    badge,
                    5.0,
                    if dll.loaded {
                        ui.pal.green.with_alpha(0.16)
                    } else {
                        ui.pal.control
                    },
                );
                ui.p.draw_text(
                    &dll.state_label,
                    badge,
                    TextStyle::Small,
                    TextAlign::Center,
                    if dll.loaded {
                        ui.pal.green
                    } else {
                        ui.pal.text_muted
                    },
                );
                y += 48.0;
                ui.section_card(RectF::new(px, y, pw, 154.0));
                let ix = px + 12.0;
                let iw = pw - 24.0;
                let mut cy = y + 8.0;
                ui.row_label(
                    ix,
                    cy,
                    iw - 60.0,
                    "Enable DLL Plugin",
                    "Restart required after toggling legacy DLL modules",
                );
                if ui.toggle(ix + iw - 40.0, cy + 7.0, !dll.disabled_in_cfg) {
                    *action = DeferredAction::ToggleDllEnabled(dll.index);
                }
                cy += 46.0;
                ui.divider(ix, cy - 6.0, iw);
                ui.row_label(
                    ix,
                    cy,
                    iw - 60.0,
                    "Out-of-Process Isolation",
                    "Run legacy DLLs inside --dll-helper sandbox (recommended)",
                );
                if ui.toggle(ix + iw - 40.0, cy + 7.0, !st.draft.plugins.in_process) {
                    st.draft.plugins.in_process = !st.draft.plugins.in_process;
                }
                cy += 50.0;
                if ui.button(RectF::new(ix, cy, 118.0, 30.0), "Options...", BtnVariant::Primary) {
                    *action = DeferredAction::DllOptions(dll.index);
                }
                if ui.button(
                    RectF::new(ix + 128.0, cy, 118.0, 30.0),
                    "Plugin Details...",
                    BtnVariant::Secondary,
                ) {
                    *action = DeferredAction::DllDetails(dll.index);
                }
                y += 170.0;
            }
        }
        PluginSelection::Portable(idx) => {
            if let Some(Extension::Process { name, path }) = st.extensions.get(idx).cloned() {
                let enabled = st.draft.providers.plugins.contains(&path);
                ui.section_card(RectF::new(px, y, pw, 162.0));
                let ix = px + 12.0;
                let iw = pw - 24.0;
                let mut cy = y + 10.0;
                ui.row_label(
                    ix,
                    cy,
                    iw - 60.0,
                    &name,
                    &format!("Portable manifest extension · {path}"),
                );
                if ui.toggle(ix + iw - 40.0, cy + 7.0, enabled) {
                    if enabled {
                        st.draft.providers.plugins.retain(|p| p != &path);
                    } else {
                        st.draft.providers.plugins.push(path.clone());
                    }
                }
                cy += 48.0;
                ui.p.draw_text(
                    "Options (JSON object)",
                    RectF::new(ix, cy, iw, 20.0),
                    TextStyle::Small,
                    TextAlign::Left,
                    ui.pal.text_muted,
                );
                cy += 22.0;
                ui.text_input(
                    INP_PORTABLE_JSON,
                    RectF::new(ix, cy, iw, 28.0),
                    &st.portable_json_buf,
                    "{}",
                );
                cy += 36.0;
                if ui.button(
                    RectF::new(ix, cy, 136.0, 28.0),
                    "Save JSON Options",
                    BtnVariant::Secondary,
                ) {
                    let raw = st.portable_json_buf.trim().to_string();
                    if raw.len() <= 4096
                        && serde_json::from_str::<serde_json::Value>(&raw)
                            .is_ok_and(|v| v.is_object())
                    {
                        st.draft.providers.plugin_options.insert(path, raw);
                        st.status_text = "Portable plugin JSON saved · Apply & Save".into();
                    } else {
                        st.status_text = "Invalid JSON object for plugin options".into();
                    }
                }
                y += 178.0;
            }
        }
    }

    y - start_y + 14.0
}

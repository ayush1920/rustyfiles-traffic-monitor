use tm_config::{AppConfig, LookConfig};
use tm_core::{
    ColorRef, CommonDisplayItem, DisplayItem, MonitorSnapshot, format_item_value,
    sample_value_text,
};
use tm_plugin_host::PluginManager;

#[derive(Clone, Debug, PartialEq)]
pub struct PanelRenderItem {
    pub id: CommonDisplayItem,
    pub label: String,
    pub value: String,
    pub label_color: ColorRef,
    pub value_color: ColorRef,
    pub is_custom_draw: bool,
    pub is_double_line_exclusive: bool,
    pub draw_resource_graph: bool,
    pub resource_graph_ratio: Option<f32>,
    pub plugin_indices: Option<(usize, usize)>,
    pub width: i32,
    pub label_width: i32,
    pub value_width: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedPanelItem {
    pub item: PanelRenderItem,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelLayoutPlan {
    pub width: i32,
    pub height: i32,
    pub items: Vec<PlacedPanelItem>,
    pub graph_rect: Option<(i32, i32, i32, i32)>,
}

impl PanelLayoutPlan {
    pub fn hit_test(&self, x: i32, y: i32) -> Option<&PlacedPanelItem> {
        self.items.iter().find(|p| {
            x >= p.x && x < p.x + p.width && y >= p.y && y < p.y + p.height
        })
    }
}

pub trait TextMeasurer {
    fn measure_text_width(&mut self, text: &str) -> i32;
    fn line_height(&self) -> i32;
}

pub struct FixedMeasurer {
    pub char_w: i32,
    pub line_h: i32,
}

impl TextMeasurer for FixedMeasurer {
    fn measure_text_width(&mut self, text: &str) -> i32 {
        (text.chars().count() as i32) * self.char_w
    }

    fn line_height(&self) -> i32 {
        self.line_h
    }
}

fn builtin_resource_ratio(item: DisplayItem, snap: &MonitorSnapshot) -> Option<f32> {
    match item {
        DisplayItem::Cpu => (snap.cpu_usage >= 0).then_some(snap.cpu_usage as f32 / 100.0),
        DisplayItem::Memory => (snap.memory_usage >= 0).then_some(snap.memory_usage as f32 / 100.0),
        DisplayItem::GpuUsage => (snap.gpu_usage >= 0).then_some(snap.gpu_usage as f32 / 100.0),
        DisplayItem::HddUsage => (snap.hdd_usage >= 0).then_some(snap.hdd_usage as f32 / 100.0),
        _ => None,
    }
}

/// Resolves the panel's default text color, adapting to `look.json` light/dark themes
/// when `auto_adapt_light_theme` is enabled or `default_text_color` is still a stock default.
pub fn resolve_panel_default_text_color(cfg: &AppConfig, look: &LookConfig) -> ColorRef {
    let is_stock_default = cfg.taskbar.default_text_color == ColorRef::WHITE
        || cfg.taskbar.default_text_color == ColorRef::BLACK;
    if cfg.taskbar.auto_adapt_light_theme || is_stock_default {
        if let Some(look_txt) = look.text_color_ref() {
            return look_txt;
        }
        return if look.is_dark() {
            ColorRef::WHITE
        } else {
            ColorRef::from_rgb(24, 26, 30)
        };
    }
    cfg.taskbar.default_text_color
}

fn colors_for_builtin(
    cfg: &AppConfig,
    look: &LookConfig,
    item: DisplayItem,
) -> (ColorRef, ColorRef) {
    if cfg.taskbar.specify_each_item_color
        && let Some(c) = cfg.taskbar.text_colors.get(item.ini_key_name())
    {
        return (c.label, c.value);
    }
    let def = resolve_panel_default_text_color(cfg, look);
    (def, def)
}

fn colors_for_plugin(
    cfg: &AppConfig,
    look: &LookConfig,
    plugin_idx: usize,
) -> (ColorRef, ColorRef) {
    if cfg.taskbar.specify_each_item_color
        && let Some(c) = cfg
            .taskbar
            .text_colors
            .get(&format!("plugin_{plugin_idx}"))
    {
        return (c.label, c.value);
    }
    let def = resolve_panel_default_text_color(cfg, look);
    (def, def)
}

/// Builds the ordered list of active panel items from `AppConfig`, `MonitorSnapshot`, and `PluginManager`.
pub fn collect_render_items<M: TextMeasurer>(
    cfg: &AppConfig,
    look: &LookConfig,
    snap: &MonitorSnapshot,
    plugins: &PluginManager,
    measurer: &mut M,
    dpi: i32,
    hdc_opt: Option<isize>,
    font_opt: Option<isize>,
) -> Vec<PanelRenderItem> {
    let plugin_items = plugins.all_items();
    let plugin_ids: Vec<String> = plugin_items
        .iter()
        .map(|(_, _, it)| it.id().to_string())
        .collect();
    let order = cfg.taskbar_item_order(&plugin_ids);
    let ordered_common = order.resolve(&plugin_ids, Some(cfg.hardware_items()));
    let enabled_builtins = cfg.display_item_set();

    let mut out = Vec::new();
    for entry in ordered_common {
        match entry {
            CommonDisplayItem::BuiltIn(bi) => {
                if !enabled_builtins.contains(bi) {
                    continue;
                }
                let label = cfg.taskbar_label(bi);
                let value = format_item_value(
                    bi,
                    snap,
                    &cfg.taskbar.format,
                    false,
                    cfg.main_wnd.swap_up_down,
                );
                let sample_val = sample_value_text(
                    bi,
                    snap.total_memory_kb,
                    &cfg.taskbar.format,
                    false,
                    cfg.taskbar.digits_number,
                );
                let (label_color, value_color) = colors_for_builtin(cfg, look, bi);
                let label_width = measurer.measure_text_width(&label);
                let live_value_width = measurer.measure_text_width(&value);
                let sample_value_width = measurer.measure_text_width(&sample_val);
                let draw_resource_graph =
                    cfg.taskbar.show_status_bar && builtin_resource_ratio(bi, snap).is_some();
                let bar_extra = if draw_resource_graph {
                    ((26 * dpi + 48) / 96) + ((5 * dpi + 48) / 96)
                } else {
                    0
                };
                let value_width = live_value_width.max(sample_value_width) + bar_extra;
                let width = (label_width + value_width).max(12);
                out.push(PanelRenderItem {
                    id: CommonDisplayItem::BuiltIn(bi),
                    label,
                    value,
                    label_color,
                    value_color,
                    is_custom_draw: false,
                    is_double_line_exclusive: false,
                    draw_resource_graph,
                    resource_graph_ratio: builtin_resource_ratio(bi, snap),
                    plugin_indices: None,
                    width,
                    label_width,
                    value_width,
                });
            }
            CommonDisplayItem::Plugin(pid) => {
                if !cfg.taskbar.plugin_display_items.iter().any(|x| x == &pid) {
                    continue;
                }
                let Some((global_idx, (p_idx, i_idx, item))) = plugin_items
                    .iter()
                    .enumerate()
                    .find(|(_, (_, _, it))| it.id() == pid)
                else {
                    continue;
                };
                let (label_color, value_color) = colors_for_plugin(cfg, look, global_idx);
                let is_custom = item.is_custom_draw();
                let is_double_excl = is_custom && item.is_double_line_exclusive();
                let (label, value, label_width, value_width, width) = if is_custom {
                    let w = item.measure_width(hdc_opt, font_opt, value_color, dpi).max(12);
                    (String::new(), String::new(), 0, 0, w)
                } else {
                    let lbl = cfg
                        .taskbar
                        .plugin_display_strings
                        .get(&pid)
                        .cloned()
                        .unwrap_or_else(|| item.label_text());
                    let val = item.value_text();
                    let lw = measurer.measure_text_width(&lbl);
                    let vw = measurer.measure_text_width(&val);
                    (lbl, val, lw, vw, (lw + vw).max(12))
                };
                let draw_graph = item.is_draw_resource_usage_graph();
                let graph_ratio = if draw_graph {
                    Some(item.resource_usage_graph_value().clamp(0.0, 1.0))
                } else {
                    None
                };

                out.push(PanelRenderItem {
                    id: CommonDisplayItem::Plugin(pid),
                    label,
                    value,
                    label_color,
                    value_color,
                    is_custom_draw: is_custom,
                    is_double_line_exclusive: is_double_excl,
                    draw_resource_graph: draw_graph,
                    resource_graph_ratio: graph_ratio,
                    plugin_indices: Some((*p_idx, *i_idx)),
                    width,
                    label_width,
                    value_width,
                });
            }
        }
    }

    out
}

/// Computes exact `(x, y, width, height)` positions for all items in the detached panel,
/// supporting 2-row stacked layout, `IsDoubleLineExclusive`, horizontal mode, and optional
/// rolling netspeed graph slot.
pub fn compute_panel_layout(
    items: Vec<PanelRenderItem>,
    horizontal: bool,
    item_space: i32,
    line_height: i32,
    dpi: i32,
    show_netspeed_figure: bool,
) -> PanelLayoutPlan {
    let scale = |v: i32| ((v as i64 * dpi.max(96) as i64) / 96) as i32;
    let pad_x = scale(8).max(4);
    let pad_y = scale(3).max(2);
    let gap_x = scale(item_space.max(1)).max(2);
    let row_h = line_height.max(12);
    let row_gap = scale(1).max(1);

    if items.is_empty() && !show_netspeed_figure {
        return PanelLayoutPlan {
            width: scale(64),
            height: row_h * 2 + row_gap + pad_y * 2,
            items: Vec::new(),
            graph_rect: None,
        };
    }

    let mut placed = Vec::with_capacity(items.len());
    let mut cursor_x = pad_x;

    if horizontal {
        let total_h = row_h + pad_y * 2;
        for item in items {
            let w = item.width;
            placed.push(PlacedPanelItem {
                item,
                x: cursor_x,
                y: pad_y,
                width: w,
                height: row_h,
            });
            cursor_x += w + gap_x;
        }
        let graph_rect = if show_netspeed_figure {
            let gw = scale(42).max(24);
            let rect = (cursor_x, pad_y, gw, row_h);
            cursor_x += gw + gap_x;
            Some(rect)
        } else {
            None
        };
        let width = (cursor_x - gap_x + pad_x).max(pad_x * 2 + 24);
        return PanelLayoutPlan {
            width,
            height: total_h,
            items: placed,
            graph_rect,
        };
    }

    // 2-row stacked column packing:
    // - Double-line exclusive items occupy a full-height column on their own.
    // - Regular items fill row 0 then row 1 in the current column.
    let double_h = row_h * 2 + row_gap;
    let total_h = double_h + pad_y * 2;

    let mut pending_top: Option<PanelRenderItem> = None;
    let flush_single_top = |top_opt: &mut Option<PanelRenderItem>,
                            cx: &mut i32,
                            placed: &mut Vec<PlacedPanelItem>| {
        if let Some(top_item) = top_opt.take() {
            let w = top_item.width;
            placed.push(PlacedPanelItem {
                item: top_item,
                x: *cx,
                y: pad_y,
                width: w,
                height: row_h,
            });
            *cx += w + gap_x;
        }
    };

    for item in items {
        if item.is_double_line_exclusive {
            flush_single_top(&mut pending_top, &mut cursor_x, &mut placed);
            let w = item.width;
            placed.push(PlacedPanelItem {
                item,
                x: cursor_x,
                y: pad_y,
                width: w,
                height: double_h,
            });
            cursor_x += w + gap_x;
        } else if let Some(top_item) = pending_top.take() {
            let col_w = top_item.width.max(item.width);
            placed.push(PlacedPanelItem {
                item: top_item,
                x: cursor_x,
                y: pad_y,
                width: col_w,
                height: row_h,
            });
            placed.push(PlacedPanelItem {
                item,
                x: cursor_x,
                y: pad_y + row_h + row_gap,
                width: col_w,
                height: row_h,
            });
            cursor_x += col_w + gap_x;
        } else {
            pending_top = Some(item);
        }
    }
    flush_single_top(&mut pending_top, &mut cursor_x, &mut placed);

    let graph_rect = if show_netspeed_figure {
        let gw = scale(48).max(28);
        let rect = (cursor_x, pad_y, gw, double_h);
        cursor_x += gw + gap_x;
        Some(rect)
    } else {
        None
    };

    let width = (cursor_x - gap_x + pad_x).max(pad_x * 2 + 24);
    PanelLayoutPlan {
        width,
        height: total_h,
        items: placed,
        graph_rect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_item(id: CommonDisplayItem, width: i32, double_excl: bool) -> PanelRenderItem {
        PanelRenderItem {
            id,
            label: "L:".into(),
            value: "10".into(),
            label_color: ColorRef::WHITE,
            value_color: ColorRef::WHITE,
            is_custom_draw: double_excl,
            is_double_line_exclusive: double_excl,
            draw_resource_graph: false,
            resource_graph_ratio: None,
            plugin_indices: None,
            width,
            label_width: 12,
            value_width: width - 12,
        }
    }

    #[test]
    fn two_row_layout_handles_columns_and_double_line_exclusive() {
        let items = vec![
            mk_item(CommonDisplayItem::BuiltIn(DisplayItem::Up), 70, false),
            mk_item(CommonDisplayItem::BuiltIn(DisplayItem::Down), 80, false),
            mk_item(CommonDisplayItem::Plugin("antigravity_argon".into()), 40, true),
            mk_item(CommonDisplayItem::BuiltIn(DisplayItem::Cpu), 60, false),
        ];

        let plan = compute_panel_layout(items, false, 6, 16, 96, true);
        assert_eq!(plan.items.len(), 4);
        // Up & Down share column 0 with width max(70, 80) = 80
        assert_eq!(plan.items[0].x, 8);
        assert_eq!(plan.items[0].y, 3);
        assert_eq!(plan.items[0].width, 80);
        assert_eq!(plan.items[1].x, 8);
        assert_eq!(plan.items[1].y, 20);
        assert_eq!(plan.items[1].width, 80);

        // Double-line exclusive plugin sits in column 1 with full height
        assert_eq!(plan.items[2].x, 8 + 80 + 6);
        assert_eq!(plan.items[2].height, 33);
        assert_eq!(plan.items[2].width, 40);

        // CPU sits in column 2 top row
        assert_eq!(plan.items[3].x, 8 + 80 + 6 + 40 + 6);
        assert!(plan.graph_rect.is_some());

        // Hit testing works
        let hit = plan.hit_test(plan.items[2].x + 5, plan.items[2].y + 10).unwrap();
        assert_eq!(
            hit.item.id,
            CommonDisplayItem::Plugin("antigravity_argon".into())
        );
    }

    #[test]
    fn horizontal_layout_places_items_in_single_row() {
        let items = vec![
            mk_item(CommonDisplayItem::BuiltIn(DisplayItem::Up), 60, false),
            mk_item(CommonDisplayItem::BuiltIn(DisplayItem::Down), 70, false),
        ];
        let plan = compute_panel_layout(items, true, 5, 16, 96, false);
        assert_eq!(plan.items[0].y, plan.items[1].y);
        assert_eq!(plan.items[1].x, plan.items[0].x + 60 + 5);
        assert_eq!(plan.height, 22);
    }

    #[test]
    fn light_theme_look_resolves_dark_panel_text_color() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.taskbar.default_text_color, ColorRef::WHITE);

        // Light look without explicit colors.text falls back to dark text
        let mut light_look = LookConfig::default();
        light_look.theme = "light".to_string();
        let resolved_fallback = resolve_panel_default_text_color(&cfg, &light_look);
        assert_ne!(resolved_fallback, ColorRef::WHITE);
        assert!(!resolved_fallback.is_bright_trafficmonitor());

        // Light look with explicit colors.text uses that color
        light_look.colors.text = "#1E2229".to_string();
        let resolved_explicit = resolve_panel_default_text_color(&cfg, &light_look);
        assert_eq!(resolved_explicit, ColorRef::from_rgb(0x1E, 0x22, 0x29));

        // Non-stock custom user color is preserved when auto_adapt_light_theme is false
        cfg.taskbar.default_text_color = ColorRef::from_rgb(0, 200, 100);
        cfg.taskbar.auto_adapt_light_theme = false;
        assert_eq!(
            resolve_panel_default_text_color(&cfg, &light_look),
            ColorRef::from_rgb(0, 200, 100)
        );
    }
}

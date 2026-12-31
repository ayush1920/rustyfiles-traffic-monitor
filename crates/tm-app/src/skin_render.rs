//! TrafficMonitor XML/INI custom skin discovery, caching, and premultiplied-BGRA rendering.
//!
//! Shared cleanly by the unified Standalone HUD (`panel_wnd.rs`) and Settings (`settings/hud_dock.rs`).

use crate::gdi_util::{LayeredSurface, create_font_for_dpi, load_image_premul_bgra};
use std::path::Path;
use tm_config::{AppConfig, LookConfig, PanelConfig};
use tm_core::{
    ColorRef, MonitorSnapshot, SkinAlignment, SkinFile, SkinLayout, format_item_value,
};
use tm_plugin_host::PluginManager;
use windows::Win32::Graphics::Gdi::{DeleteObject, HFONT, HGDIOBJ};

#[derive(Clone, Debug)]
pub struct SkinPluginHit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub p_idx: usize,
    pub i_idx: usize,
}

#[derive(Clone, Debug)]
struct CachedSkin {
    skin_name: String,
    skin_file: SkinFile,
    bg_s: Option<(i32, i32, Vec<u8>)>,
    bg_l: Option<(i32, i32, Vec<u8>)>,
}

/// Discovers all valid TrafficMonitor skin folders (`skin.xml` or `skin.ini`) under
/// `config_dir/skins` and `<exe_dir>/skins`.
pub fn list_available_skins(config_dir: &Path) -> Vec<String> {
    let mut dirs = vec![config_dir.join("skins")];
    if let Ok(exe) = std::env::current_exe()
        && let Some(p) = exe.parent()
    {
        dirs.push(p.join("skins"));
    }
    let mut out = Vec::new();
    for root in dirs {
        if let Ok(entries) = std::fs::read_dir(root) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir()
                    && (p.join("skin.xml").exists() || p.join("skin.ini").exists())
                    && let Some(name) = p.file_name().and_then(|n| n.to_str())
                    && !out.iter().any(|x| x == name)
                {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

/// Resolves the active custom skin folder name for the Standalone HUD (empty => built-in Fluent card).
pub fn resolve_active_skin_name(panel: &PanelConfig, is_dark: bool) -> String {
    if panel.skin_auto_adapt {
        if is_dark && !panel.skin_name_dark_mode.is_empty() {
            return panel.skin_name_dark_mode.clone();
        }
        if !is_dark && !panel.skin_name_light_mode.is_empty() {
            return panel.skin_name_light_mode.clone();
        }
    }
    panel.skin_selected.clone()
}

/// Cached custom skin loader & renderer for the Standalone HUD.
#[derive(Default)]
pub struct SkinRenderer {
    cached: Option<CachedSkin>,
}

impl SkinRenderer {
    pub fn invalidate(&mut self) {
        self.cached = None;
    }

    pub fn ensure_loaded(&mut self, config_dir: &Path, skin_name: &str) -> bool {
        if skin_name.is_empty() {
            self.cached = None;
            return false;
        }
        if let Some(ref c) = self.cached
            && c.skin_name == skin_name
        {
            return true;
        }
        let mut candidates = vec![config_dir.join("skins").join(skin_name)];
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            candidates.push(dir.join("skins").join(skin_name));
        }
        for dir in candidates {
            if dir.is_dir()
                && let Ok(skin_file) = SkinFile::load_from_dir(&dir)
            {
                let bg_s = skin_file
                    .background_s
                    .as_deref()
                    .and_then(load_image_premul_bgra);
                let bg_l = skin_file
                    .background_l
                    .as_deref()
                    .and_then(load_image_premul_bgra);
                self.cached = Some(CachedSkin {
                    skin_name: skin_name.to_string(),
                    skin_file,
                    bg_s,
                    bg_l,
                });
                return true;
            }
        }
        self.cached = None;
        false
    }

    /// Measures `(width, height)` in physical pixels for the currently loaded custom skin.
    pub fn measure(&self, show_more_info: bool, dpi: i32) -> Option<(i32, i32)> {
        let skin = self.cached.as_ref()?;
        let scale = |v: i32| ((v as i64 * dpi.max(96) as i64) / 96) as i32;
        let scaled = skin.skin_file.layout_info.scaled(dpi.max(96) as u32);
        let layout: &SkinLayout = scaled.active_layout(show_more_info);
        Some((layout.width.max(scale(140)), layout.height.max(scale(32))))
    }

    /// Paints the active custom skin onto `surf` (already cleared with `window_bg`) and returns
    /// clickable plugin hit boxes.
    pub fn render_into(
        &self,
        surf: &mut LayeredSurface,
        dpi: i32,
        cfg: &AppConfig,
        look: &LookConfig,
        snap: &MonitorSnapshot,
        plugins: &PluginManager,
    ) -> Vec<SkinPluginHit> {
        let mut hits = Vec::new();
        let Some(ref skin) = self.cached else {
            return hits;
        };
        let scale = |v: i32| ((v as i64 * dpi.max(96) as i64) / 96) as i32;
        let scaled = skin.skin_file.layout_info.scaled(dpi.max(96) as u32);
        let layout: &SkinLayout = scaled.active_layout(cfg.panel.show_more_info);
        let w = surf.width;
        let h = surf.height;

        let bg_opt = if cfg.panel.show_more_info {
            skin.bg_l.as_ref().or(skin.bg_s.as_ref())
        } else {
            skin.bg_s.as_ref().or(skin.bg_l.as_ref())
        };
        if let Some((bw, bh, bg_px)) = bg_opt {
            surf.blend_scaled_premul_bgra(bg_px, *bw, *bh, 0, 0, w, h);
        }

        let font = create_font_for_dpi(&skin.skin_file.skin_info.font, dpi);
        let text_h = scaled.text_height.max(scale(16));

        for (item, item_layout) in &layout.items {
            if !item_layout.show || item_layout.width <= 0 {
                continue;
            }
            let color = if cfg.taskbar.specify_each_item_color {
                cfg.taskbar
                    .text_colors
                    .get(item.ini_key_name())
                    .map(|c| c.value)
                    .unwrap_or_else(|| skin.skin_file.skin_info.text_color_for_item(*item))
            } else {
                skin.skin_file.skin_info.text_color_for_item(*item)
            };
            let val = format_item_value(
                *item,
                snap,
                &cfg.taskbar.format,
                true,
                cfg.main_wnd.swap_up_down,
            );
            let label = if scaled.no_label {
                String::new()
            } else {
                skin.skin_file
                    .skin_info
                    .display_text
                    .get(item)
                    .cloned()
                    .unwrap_or_else(|| cfg.taskbar_label(*item))
            };
            draw_skin_item(
                surf,
                item_layout.x,
                item_layout.y,
                item_layout.width,
                text_h,
                item_layout.align,
                &label,
                &val,
                font,
                color,
            );
        }

        for (pid, item_layout) in &layout.plugin_items {
            if !item_layout.show || item_layout.width <= 0 {
                continue;
            }
            let Some((p_idx, i_idx, p_item)) = plugins.item_by_id(pid) else {
                continue;
            };
            let color = skin.skin_file.skin_info.text_color_for_index(0);
            if p_item.is_custom_draw() {
                if let Ok(bmp) = p_item.render_custom(
                    item_layout.width,
                    text_h,
                    look.is_dark(),
                    Some(font.0 as isize),
                    color,
                ) {
                    surf.blend_premul_bgra(
                        &bmp.bgra_premul,
                        bmp.width,
                        bmp.height,
                        item_layout.x,
                        item_layout.y,
                    );
                }
            } else {
                let lbl = if scaled.no_label {
                    String::new()
                } else {
                    skin.skin_file
                        .skin_info
                        .plugin_display_text
                        .get(pid)
                        .cloned()
                        .or_else(|| cfg.taskbar.plugin_display_strings.get(pid).cloned())
                        .unwrap_or_else(|| p_item.label_text())
                };
                let val = p_item.value_text();
                draw_skin_item(
                    surf,
                    item_layout.x,
                    item_layout.y,
                    item_layout.width,
                    text_h,
                    item_layout.align,
                    &lbl,
                    &val,
                    font,
                    color,
                );
            }
            hits.push(SkinPluginHit {
                x: item_layout.x,
                y: item_layout.y,
                w: item_layout.width,
                h: text_h,
                p_idx,
                i_idx,
            });
        }

        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
        hits
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_skin_item(
    surf: &mut LayeredSurface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    align: SkinAlignment,
    label: &str,
    value: &str,
    font: HFONT,
    color: ColorRef,
) {
    match align {
        SkinAlignment::Side if !label.is_empty() => {
            surf.draw_text(label, x, y, w, h, font, color, SkinAlignment::Left);
            surf.draw_text(value, x, y, w, h, font, color, SkinAlignment::Right);
        }
        _ => {
            let combined = format!("{label}{value}");
            surf.draw_text(&combined, x, y, w, h, font, color, align);
        }
    }
}

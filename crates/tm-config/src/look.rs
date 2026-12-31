use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tm_core::ColorRef;

use crate::app_config::ConfigError;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookMaterial {
    Mica,
    MicaAlt,
    #[default]
    Acrylic,
    Solid,
    Glass,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassLook {
    pub frost: u8,
    pub tint: u8,
    pub refraction: u8,
    pub saturation: u8,
    pub surface: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LookColors {
    pub window: String,
    pub sidebar: String,
    pub content: String,
    pub card: String,
    pub text: String,
    pub text_secondary: String,
    pub text_tertiary: String,
    pub border: String,
    pub divider: String,
    pub accent: String,
    pub accent_text: String,
    pub hover: String,
    pub pressed: String,
    pub selection: String,
    pub danger: String,
}

/// Exact `look.json` schema produced by `rustyfiles/crates/rf-app/src/addon_look.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LookConfig {
    pub version: u32,
    pub theme: String,
    pub theme_setting: String,
    pub language: String,
    pub accent: String,
    pub font: String,
    pub text_percent: u32,
    pub material: LookMaterial,
    pub glass: Option<GlassLook>,
    pub colors: LookColors,
}

impl Default for LookConfig {
    fn default() -> Self {
        Self {
            version: 1,
            theme: "dark".to_string(),
            theme_setting: "system".to_string(),
            language: "en".to_string(),
            accent: "#0067C0".to_string(),
            font: "Segoe UI Variable".to_string(),
            text_percent: 100,
            material: LookMaterial::Acrylic,
            glass: None,
            colors: LookColors::default(),
        }
    }
}

impl LookConfig {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn from_json_str(text: &str) -> Result<Self, ConfigError> {
        Ok(serde_json::from_str(text)?)
    }

    pub fn is_dark(&self) -> bool {
        self.theme.eq_ignore_ascii_case("dark") || self.theme.eq_ignore_ascii_case("black")
    }

    pub fn text_color_ref(&self) -> Option<ColorRef> {
        parse_hex_rgba(&self.colors.text).map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
    }

    pub fn secondary_text_color_ref(&self) -> Option<ColorRef> {
        parse_hex_rgba(&self.colors.text_secondary).map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
    }

    pub fn accent_color_ref(&self) -> Option<ColorRef> {
        parse_hex_rgba(&self.accent).map(|[r, g, b, _]| ColorRef::from_rgb(r, g, b))
    }
}

/// Parses `#RRGGBB` or `#RRGGBBAA` into `[r, g, b, a]`.
pub fn parse_hex_rgba(s: &str) -> Option<[u8; 4]> {
    let hex = s.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some([r, g, b, a])
        }
        _ => None,
    }
}

/// Resolves `look.json`: checks `RUSTYFILES_LOOK` first, else `<exe_dir>/../../look.json`.
pub fn resolve_look_path(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(val) = std::env::var_os("RUSTYFILES_LOOK")
        && !val.is_empty()
    {
        return Some(PathBuf::from(val));
    }
    let dir = exe_dir?;
    // Executable lives in <addons_root>/<addon_id>/<version>/rustyfiles-traffic-monitor.exe
    let candidate = dir.parent()?.parent()?.join("look.json");
    if candidate.is_file() {
        return Some(candidate);
    }
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        return Some(
            PathBuf::from(base)
                .join("rustyfiles-addons")
                .join("look.json"),
        );
    }
    Some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_look_json_matching_addon_look_rs() {
        let json = r##"{
            "version": 1,
            "theme": "dark",
            "theme_setting": "system",
            "language": "en",
            "accent": "#60CDFF",
            "font": "Segoe UI Variable",
            "text_percent": 110,
            "material": "glass",
            "glass": {
                "frost": 45,
                "tint": 20,
                "refraction": 70,
                "saturation": 60,
                "surface": 15
            },
            "colors": {
                "window": "#20202080",
                "sidebar": "#1E1E1E80",
                "content": "#242424",
                "card": "#2D2D2D",
                "text": "#FFFFFF",
                "text_secondary": "#CCCCCC",
                "text_tertiary": "#999999",
                "border": "#3A3A3A",
                "divider": "#333333",
                "accent": "#60CDFF",
                "accent_text": "#000000",
                "hover": "#FFFFFF14",
                "pressed": "#FFFFFF0A",
                "selection": "#60CDFF33",
                "danger": "#FF99A4"
            }
        }"##;
        let look = LookConfig::from_json_str(json).unwrap();
        assert_eq!(look.version, 1);
        assert_eq!(look.material, LookMaterial::Glass);
        assert!(look.is_dark());
        assert_eq!(
            look.glass,
            Some(GlassLook {
                frost: 45,
                tint: 20,
                refraction: 70,
                saturation: 60,
                surface: 15,
            })
        );
        assert_eq!(
            parse_hex_rgba(&look.colors.window),
            Some([0x20, 0x20, 0x20, 0x80])
        );
        assert_eq!(
            look.accent_color_ref(),
            Some(ColorRef::from_rgb(0x60, 0xCD, 0xFF))
        );
    }
}

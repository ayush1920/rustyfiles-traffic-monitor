use crate::display::{ColorRef, DisplayItem, FontInfo};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SkinError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("No skin.xml or skin.ini found in {0}")]
    NotFound(PathBuf),
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinAlignment {
    #[default]
    Left = 0,
    Right = 1,
    Center = 2,
    Side = 3,
}

impl SkinAlignment {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Right,
            2 => Self::Center,
            3 => Self::Side,
            _ => Self::Left,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinLayoutItem {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub align: SkinAlignment,
    pub show: bool,
}

const fn scale_dpi(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

impl SkinLayoutItem {
    pub const fn scaled(&self, dpi: u32) -> Self {
        Self {
            x: scale_dpi(self.x, dpi),
            y: scale_dpi(self.y, dpi),
            width: scale_dpi(self.width, dpi),
            align: self.align,
            show: self.show,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinLayout {
    pub width: i32,
    pub height: i32,
    pub items: BTreeMap<DisplayItem, SkinLayoutItem>,
    pub plugin_items: BTreeMap<String, SkinLayoutItem>,
}

impl SkinLayout {
    pub fn item(&self, display_item: DisplayItem) -> Option<&SkinLayoutItem> {
        self.items.get(&display_item)
    }

    pub fn scaled(&self, dpi: u32) -> Self {
        let scale = |v: i32| (v as i64 * dpi as i64 / 96) as i32;
        Self {
            width: scale(self.width),
            height: scale(self.height),
            items: self
                .items
                .iter()
                .map(|(k, v)| (*k, v.scaled(dpi)))
                .collect(),
            plugin_items: self
                .plugin_items
                .iter()
                .map(|(k, v)| (k.clone(), v.scaled(dpi)))
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinLayoutInfo {
    pub text_height: i32,
    pub no_label: bool,
    pub layout_l: SkinLayout,
    pub layout_s: SkinLayout,
}

impl SkinLayoutInfo {
    pub fn active_layout(&self, show_more_info: bool) -> &SkinLayout {
        if show_more_info {
            &self.layout_l
        } else {
            &self.layout_s
        }
    }

    pub fn scaled(&self, dpi: u32) -> Self {
        Self {
            text_height: (self.text_height as i64 * dpi as i64 / 96) as i32,
            no_label: self.no_label,
            layout_l: self.layout_l.scaled(dpi),
            layout_s: self.layout_s.scaled(dpi),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinPreviewInfo {
    pub width: i32,
    pub height: i32,
    pub l_pos: (i32, i32),
    pub s_pos: (i32, i32),
}

impl SkinPreviewInfo {
    pub fn scaled(&self, dpi: u32) -> Self {
        let scale = |v: i32| (v as i64 * dpi as i64 / 96) as i32;
        Self {
            width: scale(self.width),
            height: scale(self.height),
            l_pos: (scale(self.l_pos.0), scale(self.l_pos.1)),
            s_pos: (scale(self.s_pos.0), scale(self.s_pos.1)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinInfo {
    pub text_colors: Vec<ColorRef>,
    pub specify_each_item_color: bool,
    pub skin_author: String,
    pub font: FontInfo,
    pub display_text: BTreeMap<DisplayItem, String>,
    pub plugin_display_text: BTreeMap<String, String>,
}

impl SkinInfo {
    pub fn text_color_for_index(&self, index: usize) -> ColorRef {
        self.text_colors
            .get(index)
            .copied()
            .or_else(|| self.text_colors.first().copied())
            .unwrap_or(ColorRef::BLACK)
    }

    pub fn text_color_for_item(&self, item: DisplayItem) -> ColorRef {
        if self.specify_each_item_color {
            self.text_color_for_index(item.index())
        } else {
            self.text_colors.first().copied().unwrap_or(ColorRef::BLACK)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinFile {
    pub skin_info: SkinInfo,
    pub layout_info: SkinLayoutInfo,
    pub preview_info: SkinPreviewInfo,
    pub plugin_map: BTreeMap<String, String>,
    pub background_s: Option<PathBuf>,
    pub background_l: Option<PathBuf>,
    pub is_png: bool,
}

impl SkinFile {
    pub fn load_from_dir(dir: &Path) -> Result<Self, SkinError> {
        let xml_path = dir.join("skin.xml");
        let ini_path = dir.join("skin.ini");

        let mut skin = if xml_path.exists() {
            let content = decode_text_file(&xml_path)?;
            parse_skin_xml(&content)?
        } else if ini_path.exists() {
            let content = decode_text_file(&ini_path)?;
            parse_skin_ini(&content)
        } else {
            return Err(SkinError::NotFound(dir.to_path_buf()));
        };

        let png_s = dir.join("background.png");
        let png_l = dir.join("background_l.png");
        let bmp_s = dir.join("background.bmp");
        let bmp_l = dir.join("background_l.bmp");

        if png_s.exists() && png_l.exists() {
            skin.is_png = true;
            skin.background_s = Some(png_s);
            skin.background_l = Some(png_l);
        } else {
            skin.is_png = false;
            skin.background_s = bmp_s.exists().then_some(bmp_s);
            skin.background_l = bmp_l.exists().then_some(bmp_l);
        }

        Ok(skin)
    }
}

fn decode_text_file(path: &Path) -> Result<String, std::io::Error> {
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&u16s));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&u16s));
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(slice).into_owned())
}

fn xml_bool(s: &str) -> bool {
    !s.is_empty() && s != "0" && !s.eq_ignore_ascii_case("false")
}

fn attr_i32(e: &quick_xml::events::BytesStart<'_>, name: &[u8]) -> i32 {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            if let Ok(val) = std::str::from_utf8(&attr.value) {
                return val.trim().parse::<i32>().unwrap_or(0);
            }
        }
    }
    0
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, name: &[u8]) -> String {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            if let Ok(val) = attr.unescape_value() {
                return val.into_owned();
            }
        }
    }
    String::new()
}

fn parse_layout_item_attrs(e: &quick_xml::events::BytesStart<'_>) -> SkinLayoutItem {
    let show_raw = attr_str(e, b"show");
    SkinLayoutItem {
        x: attr_i32(e, b"x"),
        y: attr_i32(e, b"y"),
        width: attr_i32(e, b"width"),
        align: SkinAlignment::from_i32(attr_i32(e, b"align")),
        show: xml_bool(show_raw.trim()),
    }
}

pub fn parse_skin_xml(xml: &str) -> Result<SkinFile, SkinError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut skin_file = SkinFile::default();
    let mut raw_display_text: BTreeMap<String, String> = BTreeMap::new();
    let mut raw_layout_l: Vec<(String, SkinLayoutItem)> = Vec::new();
    let mut raw_layout_s: Vec<(String, SkinLayoutItem)> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut current_text = String::new();

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let parent = stack.last().map(String::as_str);
                match (parent, name.as_str()) {
                    (Some("skin"), "font") => {
                        skin_file.skin_info.font = FontInfo::from_style_bits(
                            attr_str(&e, b"name"),
                            attr_i32(&e, b"size"),
                            attr_i32(&e, b"style").max(0) as u32,
                        );
                    }
                    (Some("layout"), "layout_l") => {
                        skin_file.layout_info.layout_l.width = attr_i32(&e, b"width");
                        skin_file.layout_info.layout_l.height = attr_i32(&e, b"height");
                    }
                    (Some("layout"), "layout_s") => {
                        skin_file.layout_info.layout_s.width = attr_i32(&e, b"width");
                        skin_file.layout_info.layout_s.height = attr_i32(&e, b"height");
                    }
                    (_, "layout") => {
                        skin_file.layout_info.text_height = attr_i32(&e, b"text_height");
                        skin_file.layout_info.no_label = xml_bool(attr_str(&e, b"no_label").trim());
                    }
                    (_, "preview") => {
                        skin_file.preview_info.width = attr_i32(&e, b"width");
                        skin_file.preview_info.height = attr_i32(&e, b"height");
                    }
                    (Some("layout_l"), _) => {
                        raw_layout_l.push((name.clone(), parse_layout_item_attrs(&e)));
                    }
                    (Some("layout_s"), _) => {
                        raw_layout_s.push((name.clone(), parse_layout_item_attrs(&e)));
                    }
                    (Some("preview"), "l") => {
                        skin_file.preview_info.l_pos = (attr_i32(&e, b"x"), attr_i32(&e, b"y"));
                    }
                    (Some("preview"), "s") => {
                        skin_file.preview_info.s_pos = (attr_i32(&e, b"x"), attr_i32(&e, b"y"));
                    }
                    _ => {}
                }
                stack.push(name);
                current_text.clear();
            }
            Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let parent = stack.last().map(String::as_str);
                match (parent, name.as_str()) {
                    (Some("skin"), "font") => {
                        skin_file.skin_info.font = FontInfo::from_style_bits(
                            attr_str(&e, b"name"),
                            attr_i32(&e, b"size"),
                            attr_i32(&e, b"style").max(0) as u32,
                        );
                    }
                    (Some("layout_l"), _) => {
                        raw_layout_l.push((name, parse_layout_item_attrs(&e)));
                    }
                    (Some("layout_s"), _) => {
                        raw_layout_s.push((name, parse_layout_item_attrs(&e)));
                    }
                    (Some("preview"), "l") => {
                        skin_file.preview_info.l_pos = (attr_i32(&e, b"x"), attr_i32(&e, b"y"));
                    }
                    (Some("preview"), "s") => {
                        skin_file.preview_info.s_pos = (attr_i32(&e, b"x"), attr_i32(&e, b"y"));
                    }
                    _ => {}
                }
            }
            Event::Text(t) => {
                if let Ok(decoded) = t.unescape() {
                    current_text.push_str(&decoded);
                }
            }
            Event::End(_) => {
                if let Some(name) = stack.pop() {
                    let parent = stack.last().map(String::as_str);
                    match (parent, name.as_str()) {
                        (Some("skin"), "text_color") => {
                            skin_file.skin_info.text_colors = current_text
                                .split(',')
                                .filter(|s| !s.trim().is_empty())
                                .filter_map(|s| s.trim().parse::<u32>().ok())
                                .map(ColorRef::from)
                                .collect();
                        }
                        (Some("skin"), "specify_each_item_color") => {
                            skin_file.skin_info.specify_each_item_color =
                                xml_bool(current_text.trim());
                        }
                        (Some("skin"), "skin_author") => {
                            skin_file.skin_info.skin_author = current_text.clone();
                        }
                        (Some("display_text"), _) => {
                            raw_display_text.insert(name, current_text.clone());
                        }
                        (Some("plugin_map"), _) => {
                            skin_file.plugin_map.insert(name, current_text.trim().to_string());
                        }
                        _ => {}
                    }
                }
                current_text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }

    // Pad text_colors to DisplayItem::COUNT if non-empty
    if !skin_file.skin_info.text_colors.is_empty()
        && skin_file.skin_info.text_colors.len() < DisplayItem::COUNT
    {
        let fill = skin_file.skin_info.text_colors[0];
        skin_file
            .skin_info
            .text_colors
            .resize(DisplayItem::COUNT, fill);
    }

    // Resolve display_text and layouts against built-in items and plugin_map
    for (node_name, text) in raw_display_text {
        if let Some(builtin) = DisplayItem::from_xml_node_name(&node_name) {
            skin_file.skin_info.display_text.insert(builtin, text);
        } else if let Some(plugin_id) = skin_file.plugin_map.get(&node_name) {
            if !plugin_id.is_empty() {
                skin_file
                    .skin_info
                    .plugin_display_text
                    .insert(plugin_id.clone(), text);
            }
        }
    }

    let assign_layout = |raw: Vec<(String, SkinLayoutItem)>,
                         layout: &mut SkinLayout,
                         plugin_map: &BTreeMap<String, String>| {
        for (node_name, item) in raw {
            if let Some(builtin) = DisplayItem::from_xml_node_name(&node_name) {
                layout.items.insert(builtin, item);
            } else if let Some(plugin_id) = plugin_map.get(&node_name) {
                if !plugin_id.is_empty() {
                    layout.plugin_items.insert(plugin_id.clone(), item);
                }
            }
        }
    };

    assign_layout(
        raw_layout_l,
        &mut skin_file.layout_info.layout_l,
        &skin_file.plugin_map,
    );
    assign_layout(
        raw_layout_s,
        &mut skin_file.layout_info.layout_s,
        &skin_file.plugin_map,
    );

    Ok(skin_file)
}

/// Parses legacy `skin.ini` matching `CSkinFile::LoadFromIni`.
pub fn parse_skin_ini(ini_str: &str) -> SkinFile {
    let sections = parse_simple_ini(ini_str);
    let get_str = |sec: &str, key: &str| -> Option<String> {
        sections
            .get(sec)
            .and_then(|m| m.get(key))
            .map(|s| strip_ini_quotes(s))
    };
    let get_i32 = |sec: &str, key: &str, default: i32| -> i32 {
        get_str(sec, key)
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(default)
    };
    let get_bool = |sec: &str, key: &str, default: bool| -> bool {
        match get_str(sec, key) {
            Some(s) => {
                let t = s.trim();
                if t.eq_ignore_ascii_case("true") {
                    true
                } else if t.eq_ignore_ascii_case("false") {
                    false
                } else {
                    t.parse::<i32>().map(|n| n != 0).unwrap_or(default)
                }
            }
            None => default,
        }
    };

    let mut skin = SkinFile::default();

    // [skin]
    let raw_colors = get_str("skin", "text_color").unwrap_or_else(|| "0".to_string());
    let mut parsed_colors: Vec<ColorRef> = raw_colors
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .map(ColorRef::from)
        .collect();
    if parsed_colors.is_empty() {
        parsed_colors.push(ColorRef::BLACK);
    }
    let first_color = parsed_colors[0];
    while parsed_colors.len() < 4 {
        parsed_colors.push(first_color);
    }
    skin.skin_info.text_colors = parsed_colors;
    skin.skin_info.specify_each_item_color = get_bool("skin", "specify_each_item_color", false);
    skin.skin_info.font = FontInfo::from_style_bits(
        get_str("skin", "font_name").unwrap_or_else(|| "Segoe UI".to_string()),
        get_i32("skin", "font_size", 10),
        get_i32("skin", "font_style", 0).max(0) as u32,
    );
    skin.skin_info.skin_author = get_str("skin", "skin_author").unwrap_or_else(|| "unknow".to_string());

    for (item, key) in [
        (DisplayItem::Up, "up_string"),
        (DisplayItem::Down, "down_string"),
        (DisplayItem::Cpu, "cpu_string"),
        (DisplayItem::Memory, "memory_string"),
    ] {
        if let Some(val) = get_str("skin", key) {
            skin.skin_info.display_text.insert(item, val);
        }
    }

    // [layout]
    skin.preview_info.width = get_i32("layout", "preview_width", 238);
    skin.preview_info.height = get_i32("layout", "preview_height", 105);
    skin.preview_info.l_pos = (
        get_i32("layout", "preview_x_l", 0),
        get_i32("layout", "preview_y_l", 47),
    );
    skin.preview_info.s_pos = (
        get_i32("layout", "preview_x_s", 0),
        get_i32("layout", "preview_y_s", 0),
    );

    skin.layout_info.text_height = get_i32("layout", "text_height", 20);
    skin.layout_info.no_label = get_bool("layout", "no_text", false);

    skin.layout_info.layout_l.width = get_i32("layout", "width_l", 220);
    skin.layout_info.layout_l.height = get_i32("layout", "height_l", 43);
    skin.layout_info.layout_l.items.insert(
        DisplayItem::Up,
        SkinLayoutItem {
            x: get_i32("layout", "up_x_l", 6),
            y: get_i32("layout", "up_y_l", 2),
            width: get_i32("layout", "up_width_l", 108),
            align: SkinAlignment::from_i32(get_i32("layout", "up_align_l", 0)),
            show: get_bool("layout", "show_up_l", true),
        },
    );
    skin.layout_info.layout_l.items.insert(
        DisplayItem::Down,
        SkinLayoutItem {
            x: get_i32("layout", "down_x_l", 114),
            y: get_i32("layout", "down_y_l", 2),
            width: get_i32("layout", "down_width_l", 110),
            align: SkinAlignment::from_i32(get_i32("layout", "down_align_l", 0)),
            show: get_bool("layout", "show_down_l", true),
        },
    );
    skin.layout_info.layout_l.items.insert(
        DisplayItem::Cpu,
        SkinLayoutItem {
            x: get_i32("layout", "cpu_x_l", 6),
            y: get_i32("layout", "cpu_y_l", 21),
            width: get_i32("layout", "cpu_width_l", 108),
            align: SkinAlignment::from_i32(get_i32("layout", "cpu_align_l", 0)),
            show: get_bool("layout", "show_cpu_l", true),
        },
    );
    skin.layout_info.layout_l.items.insert(
        DisplayItem::Memory,
        SkinLayoutItem {
            x: get_i32("layout", "memory_x_l", 114),
            y: get_i32("layout", "memory_y_l", 21),
            width: get_i32("layout", "memory_width_l", 110),
            align: SkinAlignment::from_i32(get_i32("layout", "memory_align_l", 0)),
            show: get_bool("layout", "show_memory_l", true),
        },
    );

    skin.layout_info.layout_s.width = get_i32("layout", "width_s", 220);
    skin.layout_info.layout_s.height = get_i32("layout", "height_s", 28);
    skin.layout_info.layout_s.items.insert(
        DisplayItem::Up,
        SkinLayoutItem {
            x: get_i32("layout", "up_x_s", 6),
            y: get_i32("layout", "up_y_s", 4),
            width: get_i32("layout", "up_width_s", 108),
            align: SkinAlignment::from_i32(get_i32("layout", "up_align_s", 0)),
            show: get_bool("layout", "show_up_s", true),
        },
    );
    skin.layout_info.layout_s.items.insert(
        DisplayItem::Down,
        SkinLayoutItem {
            x: get_i32("layout", "down_x_s", 114),
            y: get_i32("layout", "down_y_s", 4),
            width: get_i32("layout", "down_width_s", 110),
            align: SkinAlignment::from_i32(get_i32("layout", "down_align_s", 0)),
            show: get_bool("layout", "show_down_s", true),
        },
    );
    skin.layout_info.layout_s.items.insert(
        DisplayItem::Cpu,
        SkinLayoutItem {
            x: get_i32("layout", "cpu_x_s", 0),
            y: get_i32("layout", "cpu_y_s", 0),
            width: get_i32("layout", "cpu_width_s", 0),
            align: SkinAlignment::from_i32(get_i32("layout", "cpu_align_s", 0)),
            show: get_bool("layout", "show_cpu_s", false),
        },
    );
    skin.layout_info.layout_s.items.insert(
        DisplayItem::Memory,
        SkinLayoutItem {
            x: get_i32("layout", "memory_x_s", 0),
            y: get_i32("layout", "memory_y_s", 0),
            width: get_i32("layout", "memory_width_s", 0),
            align: SkinAlignment::from_i32(get_i32("layout", "memory_align_s", 0)),
            show: get_bool("layout", "show_memory_s", false),
        },
    );

    skin
}

fn parse_simple_ini(ini_str: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut map: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current_section = String::new();

    for raw_line in ini_str.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[')
            && let Some(end) = line.find(']')
        {
            current_section = line[1..end].trim().to_string();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            map.entry(current_section.clone())
                .or_default()
                .insert(key, val);
        }
    }
    map
}

fn strip_ini_quotes(s: &str) -> String {
    let mut out = s.trim().to_string();
    if out.len() >= 2
        && ((out.starts_with('"') && out.ends_with('"'))
            || (out.starts_with('$') && out.ends_with('$')))
    {
        out = out[1..out.len() - 1].to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_real_xml_test_skin() {
        let Some(skins_dir) = std::env::var_os("TRAFFICMONITOR_SKINS_DIR") else {
            return;
        };
        let path = std::path::PathBuf::from(skins_dir).join("xml_test");
        if path.exists() {
            let skin = SkinFile::load_from_dir(&path).unwrap();
            assert_eq!(skin.skin_info.skin_author, "zy");
            assert!(skin.skin_info.specify_each_item_color);
            assert_eq!(skin.skin_info.font.name, "Microsoft YaHei");
            assert_eq!(skin.skin_info.font.size, 9);
            assert_eq!(skin.layout_info.text_height, 20);
            assert!(!skin.layout_info.no_label);
            assert_eq!(skin.layout_info.layout_l.width, 232);
            assert_eq!(skin.layout_info.layout_l.height, 107);
            assert_eq!(skin.layout_info.layout_s.width, 232);
            assert_eq!(skin.layout_info.layout_s.height, 50);
            assert_eq!(skin.preview_info.width, 250);
            assert_eq!(skin.preview_info.height, 170);
            assert_eq!(skin.preview_info.s_pos, (0, 112));
            assert_eq!(
                skin.plugin_map.get("time").map(String::as_str),
                Some("ra1YX2g1")
            );
            assert!(skin.layout_info.layout_l.plugin_items.contains_key("ra1YX2g1"));
            assert_eq!(
                skin.layout_info
                    .layout_l
                    .item(DisplayItem::TotalSpeed)
                    .unwrap()
                    .width,
                94
            );
        }
    }

    #[test]
    fn parse_real_default_ini_skin() {
        let Some(skins_dir) = std::env::var_os("TRAFFICMONITOR_SKINS_DIR") else {
            return;
        };
        let path = std::path::PathBuf::from(skins_dir).join("0默认皮肤");
        if path.exists() {
            let skin = SkinFile::load_from_dir(&path).unwrap();
            assert_eq!(skin.skin_info.skin_author, "zy");
            assert_eq!(skin.skin_info.text_colors[0], ColorRef(16384));
            assert_eq!(skin.layout_info.layout_l.width, 232);
            assert_eq!(skin.layout_info.layout_l.height, 55);
            assert_eq!(skin.layout_info.layout_s.width, 232);
            assert_eq!(skin.layout_info.layout_s.height, 40);
            assert!(skin.layout_info.layout_l.item(DisplayItem::Cpu).unwrap().show);
            assert!(!skin.layout_info.layout_s.item(DisplayItem::Cpu).unwrap().show);
            assert!(skin.background_s.is_some());
            assert!(skin.background_l.is_some());
        }
    }

    #[test]
    fn synthetic_skin_xml_and_ini_and_dpi_scaling() {
        let xml = r#"<root>
            <skin>
                <text_color>16777215,255</text_color>
                <specify_each_item_color>1</specify_each_item_color>
                <skin_author>Tester</skin_author>
                <font name="Segoe UI" size="10" style="5"/>
                <display_text>
                    <up>UP: </up>
                    <down>DN: </down>
                    <my_plugin>P: </my_plugin>
                </display_text>
            </skin>
            <plugin_map>
                <my_plugin>plugin_abc</my_plugin>
            </plugin_map>
            <layout text_height="20" no_label="0">
                <layout_l width="200" height="80">
                    <up x="10" y="5" width="90" align="3" show="1"/>
                    <my_plugin x="10" y="30" width="120" align="1" show="1"/>
                </layout_l>
                <layout_s width="200" height="40">
                    <up x="10" y="5" width="90" align="0" show="1"/>
                </layout_s>
            </layout>
            <preview width="240" height="140">
                <l x="0" y="0"/>
                <s x="0" y="90"/>
            </preview>
        </root>"#;

        let parsed = parse_skin_xml(xml).unwrap();
        assert_eq!(parsed.skin_info.skin_author, "Tester");
        assert!(parsed.skin_info.font.bold);
        assert!(!parsed.skin_info.font.italic);
        assert!(parsed.skin_info.font.underline);
        assert_eq!(parsed.skin_info.text_colors.len(), DisplayItem::COUNT);
        assert_eq!(parsed.skin_info.text_colors[0], ColorRef(16777215));
        assert_eq!(parsed.skin_info.text_colors[1], ColorRef(255));
        assert_eq!(
            parsed.skin_info.plugin_display_text.get("plugin_abc").map(String::as_str),
            Some("P: ")
        );
        assert_eq!(
            parsed.layout_info.layout_l.item(DisplayItem::Up).unwrap().align,
            SkinAlignment::Side
        );

        let scaled = parsed.layout_info.scaled(144); // 150%
        assert_eq!(scaled.text_height, 30);
        assert_eq!(scaled.layout_l.width, 300);

        let ini = "\
[skin]
text_color=255
specify_each_item_color=0
font_name=Consolas
font_size=11
font_style=3
skin_author=\"IniAuthor\"
up_string=\"U:\"
[layout]
text_height=24
width_l=240
height_l=60
show_cpu_s=1
";
        let ini_skin = parse_skin_ini(ini);
        assert_eq!(ini_skin.skin_info.skin_author, "IniAuthor");
        assert_eq!(ini_skin.skin_info.font.name, "Consolas");
        assert!(ini_skin.skin_info.font.bold && ini_skin.skin_info.font.italic);
        assert_eq!(
            ini_skin.skin_info.display_text.get(&DisplayItem::Up).map(String::as_str),
            Some("U:")
        );
        assert!(ini_skin.layout_info.layout_s.item(DisplayItem::Cpu).unwrap().show);
    }
}

/// Small bounded cache to avoid re-parsing SVG during metrics or placement updates.
pub fn raster(icon: &str, light_ink: bool, n: u32) -> Option<Vec<u8>> {
    use std::sync::Mutex;
    type Entry = (String, bool, u32, Vec<u8>);
    static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    if icon.is_empty() || !(1..=256).contains(&n) {
        return None;
    }
    if let Some((_, _, _, data)) = CACHE
        .lock()
        .ok()?
        .iter()
        .find(|(id, color, size, _)| id == icon && *color == light_ink && *size == n)
    {
        return Some(data.clone());
    }
    let data = render(icon, light_ink, n)?;
    let mut cache = CACHE.lock().ok()?;
    if cache.len() >= 32 {
        cache.remove(0);
    }
    cache.push((icon.to_string(), light_ink, n, data.clone()));
    Some(data)
}

fn render(icon: &str, light_ink: bool, n: u32) -> Option<Vec<u8>> {
    let svg = match icon {
        "App" => include_str!("../../../assets/icon.svg"),
        "Kiro" => include_str!("../../../assets/providers/kiro.svg"),
        "Antigravity" => include_str!("../../../assets/providers/antigravity.svg"),
        "Copilot" => include_str!("../../../assets/providers/githubcopilot.svg"),
        "Codex" => include_str!("../../../assets/providers/codex.svg"),
        "Temp" => include_str!("../../../assets/providers/thermometer.svg"),
        _ => return None,
    }
    .replace("1em", "24")
    .replace(
        "currentColor",
        if light_ink { "#fafafa" } else { "#171717" },
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
    let mut image = resvg::tiny_skia::Pixmap::new(n, n)?;
    let s = n as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(s, s),
        &mut image.as_mut(),
    );
    let mut bytes = image.take();
    for p in bytes.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(bytes)
}
#[test]
fn all_brands_have_pixels() {
    for id in tm_config::PLATFORMS.iter().copied().chain(["Temp", "App"]) {
        assert!(
            raster(id, true, 24)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] > 0)
        );
    }
}

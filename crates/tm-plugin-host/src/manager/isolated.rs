//! A native DLL stays inside its own instance of the monitor executable.
//! Handles and vtable pointers never cross process boundaries.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};
const MAX_FRAME: usize = 3 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
pub(super) enum Request {
    Poll(Box<MonitorSnapshot>, ExtendedInfoSettings, bool),
    Options,
    Command(usize),
    Mouse(String, i32, i32, i32, bool),
    Key(String, i32, bool, bool, bool, bool),
}
#[derive(Serialize, Deserialize)]
pub(super) struct WireItem {
    pub id: String,
    pub name: String,
    pub label: String,
    pub value: String,
    pub sample: String,
    pub width: i32,
    pub custom: bool,
    pub double: bool,
    pub graph: Option<f32>,
    pixels: Option<RenderedBitmap>,
}
impl WireItem {
    pub fn bitmap(&self, w: i32, h: i32) -> Result<RenderedBitmap, PluginError> {
        let b = self
            .pixels
            .as_ref()
            .ok_or(PluginError::GdiFailure("No helper frame"))?;
        if !(1..=2048).contains(&w)
            || !(1..=256).contains(&h)
            || !(1..=512).contains(&b.width)
            || !(1..=64).contains(&b.height)
            || b.bgra_premul.len() != (b.width * b.height * 4) as usize
        {
            return Err(PluginError::GdiFailure("Invalid helper bitmap"));
        }
        if b.width == w && b.height == h {
            return Ok(b.clone());
        }
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let start = (((y * b.height / h) * b.width + x * b.width / w) * 4) as usize;
                data.extend_from_slice(&b.bgra_premul[start..start + 4]);
            }
        }
        Ok(RenderedBitmap {
            width: w,
            height: h,
            bgra_premul: data,
        })
    }
}
#[derive(Serialize, Deserialize)]
struct Update {
    api: i32,
    metadata: PluginMetadata,
    items: Vec<WireItem>,
    commands: Vec<(String, bool)>,
    tip: String,
}
pub(super) struct Remote {
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<Option<Update>>,
    pub items: HashMap<String, WireItem>,
    pub commands: Vec<(String, bool)>,
    pub tip: String,
}
impl Remote {
    pub fn send(&self, r: Request) {
        let _ = self.tx.try_send(r);
    }
    pub fn spawn(path: &Path) -> Self {
        let path = path.to_path_buf();
        let (tx, requests) = mpsc::sync_channel::<Request>(4);
        let (output, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            for attempt in 0..3 {
                let Ok(mut proc) = Command::new(&exe)
                    .arg("--dll-helper")
                    .arg(&path)
                    .creation_flags(0x08000000)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return;
                };
                let mut input = proc.stdin.take().unwrap();
                let mut reader = BufReader::new(proc.stdout.take().unwrap());
                let (response, results) = mpsc::sync_channel(1);
                std::thread::spawn(move || {
                    loop {
                        let mut line = Vec::new();
                        if reader
                            .by_ref()
                            .take((MAX_FRAME + 1) as u64)
                            .read_until(b'\n', &mut line)
                            .is_err()
                            || line.len() > MAX_FRAME
                            || !line.ends_with(b"\n")
                        {
                            break;
                        }
                        let Ok(u) = serde_json::from_slice::<Update>(&line) else {
                            break;
                        };
                        if u.items.len() > 64
                            || u.commands.len() > 128
                            || u.items.iter().any(|i| !(1..=512).contains(&i.width))
                            || response.send(u).is_err()
                        {
                            break;
                        }
                    }
                });
                let mut done = false;
                loop {
                    let Ok(req) = requests.recv() else {
                        done = true;
                        break;
                    };
                    let modal = matches!(
                        req,
                        Request::Options | Request::Command(_) | Request::Mouse(..)
                    );
                    if serde_json::to_writer(&mut input, &req).is_err()
                        || input.write_all(b"\n").is_err()
                    {
                        break;
                    }
                    let Ok(u) =
                        results.recv_timeout(Duration::from_secs(if modal { 1800 } else { 6 }))
                    else {
                        break;
                    };
                    if output.send(Some(u)).is_err() {
                        done = true;
                        break;
                    }
                }
                drop(input);
                let _ = proc.kill();
                let _ = proc.wait();
                if done || output.send(None).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1 << attempt));
            }
        });
        Self {
            tx,
            rx,
            items: HashMap::new(),
            commands: vec![],
            tip: String::new(),
        }
    }
}
impl PluginManager {
    /// Copy only completed frames into the UI cache. No waiting on plugin code.
    pub fn refresh_helpers(&mut self) -> bool {
        let mut changed = false;
        for p in &mut self.plugins {
            let Some(r) = p.remote.as_mut() else { continue };
            while let Ok(update) = r.rx.try_recv() {
                changed = true;
                p.items.clear();
                r.items.clear();
                r.commands.clear();
                r.tip.clear();
                let Some(u) = update else {
                    p.state = PluginState::ModuleLoadFailed("Helper stopped or timed out".into());
                    continue;
                };
                p.state = PluginState::Loaded;
                p.api_version = u.api;
                p.metadata = u.metadata;
                r.commands = u.commands;
                r.tip = u.tip;
                for i in u.items {
                    if i.id.is_empty() || r.items.contains_key(&i.id) {
                        continue;
                    }
                    p.items.push(CachedItemEntry {
                        raw: std::ptr::null_mut(),
                        name: i.name.clone(),
                        id: i.id.clone(),
                    });
                    r.items.insert(i.id.clone(), i);
                }
            }
        }
        changed
    }
    pub fn poll_helpers(&self, snap: &MonitorSnapshot, dark: bool) {
        for p in &self.plugins {
            if let Some(r) = &p.remote {
                r.send(Request::Poll(
                    Box::new(snap.clone()),
                    self.extended_info.clone(),
                    dark,
                ));
            }
        }
    }
}
fn collect(host: &PluginManager, dark: bool) -> Option<Update> {
    let plugin = host.plugin(0).filter(|p| p.is_loaded())?;
    let color = host.extended_info.value_text_color;
    let mut budget = 150_000usize;
    let items = plugin
        .items()
        .take(64)
        .map(|i| {
            let custom = i.is_custom_draw();
            let double = custom && i.is_double_line_exclusive();
            let width = if custom {
                i.measure_width(None, None, color, 96).clamp(12, 512)
            } else {
                80
            };
            let height = if double { 36 } else { 18 };
            let pixels = if custom && budget >= (width * height) as usize {
                budget -= (width * height) as usize;
                i.render_custom(width, height, dark, None, color).ok()
            } else {
                None
            };
            WireItem {
                id: i.id().into(),
                name: i.name().into(),
                label: i.label_text(),
                value: i.value_text(),
                sample: i.sample_text(),
                width,
                custom,
                double,
                graph: if plugin.api_version >= 6 && i.is_draw_resource_usage_graph() {
                    Some(i.resource_usage_graph_value())
                } else {
                    None
                },
                pixels,
            }
        })
        .collect();
    let commands = (0..plugin.command_count().min(128))
        .map(|n| {
            (
                plugin.command_name(n).unwrap_or_default(),
                plugin.is_command_checked(n),
            )
        })
        .collect();
    Some(Update {
        api: plugin.api_version,
        metadata: plugin.metadata.clone(),
        tip: plugin.tooltip_info(),
        commands,
        items,
    })
}
pub fn helper(path: &Path) -> Option<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    if path.parent()?.file_name()? != "plugins" || !path.extension()?.eq_ignore_ascii_case("dll") {
        return None;
    }
    let root = path.parent()?.parent()?;
    let cfg = AppConfig::load_or_default(&root.join("config.toml")).ok()?;
    let mut host = PluginManager::from_app_config(root, &cfg, None, None);
    host.load_plugin_file(path).ok()?;
    if !host.plugin(0)?.is_loaded() {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut r = stdin.lock();
        loop {
            let mut line = Vec::new();
            if r.by_ref()
                .take(131072)
                .read_until(b'\n', &mut line)
                .is_err()
                || !line.ends_with(b"\n")
            {
                break;
            }
            let Ok(req) = serde_json::from_slice::<Request>(&line) else {
                break;
            };
            if tx.send(req).is_err() {
                break;
            }
        }
        // A modal third-party dialog may still be open after the parent exited.
        std::process::exit(0)
    });
    let mut dark = true;
    loop {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let req = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => return Some(()),
        };
        match req {
            Request::Poll(snap, info, theme) => {
                dark = theme;
                if info != host.extended_info {
                    host.push_extended_info(info);
                }
                host.poll_all(&snap);
            }
            Request::Options => {
                host.plugin(0)?.show_options_dialog(0);
            }
            Request::Command(n) => host.plugin(0)?.on_plugin_command(n, 0, 0),
            Request::Mouse(id, n, x, y, t) => {
                if let Some((_, _, i)) = host.item_by_id(&id) {
                    let e = match n {
                        0 => MouseEventType::LeftClick,
                        1 => MouseEventType::RightClick,
                        2 => MouseEventType::DoubleClick,
                        3 => MouseEventType::WheelUp,
                        _ => MouseEventType::WheelDown,
                    };
                    i.on_mouse_event(
                        e,
                        x,
                        y,
                        0,
                        if t {
                            MouseEventFlag::TaskbarWnd
                        } else {
                            MouseEventFlag::None
                        },
                    );
                }
            }
            Request::Key(id, key, ctrl, shift, alt, t) => {
                if let Some((_, _, i)) = host.item_by_id(&id) {
                    i.on_keyboard_event(
                        key,
                        ctrl,
                        shift,
                        alt,
                        0,
                        if t {
                            KeyboardEventFlag::TaskbarWnd
                        } else {
                            KeyboardEventFlag::None
                        },
                    );
                }
            }
        }
        let mut line = serde_json::to_vec(&collect(&host, dark)?).ok()?;
        if line.len() >= MAX_FRAME {
            return None;
        }
        line.push(b'\n');
        let mut out = std::io::stdout().lock();
        out.write_all(&line).ok()?;
        out.flush().ok()?;
    }
}

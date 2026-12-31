//! Explicitly enabled, unprivileged JSON Lines workers. A plugin has the user's OS rights.
use crate::Cell;
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
#[derive(Deserialize)]
struct Manifest {
    v: u8,
    id: String,
    executable: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    interval: u64,
}
#[derive(Deserialize)]
struct Output {
    v: u8,
    items: Vec<Cell>,
    #[serde(default)]
    tip: String,
}
pub struct Plugin(Arc<Mutex<Option<Output>>>);
impl Plugin {
    pub fn cells(&self) -> Option<(Vec<Cell>, String)> {
        self.0
            .lock()
            .ok()?
            .as_ref()
            .map(|o| (o.items.clone(), o.tip.clone()))
    }
}
fn parse(line: &str) -> Option<Output> {
    let o = serde_json::from_str::<Output>(line).ok()?;
    (o.v == 1
        && o.items.len() <= 8
        && o.tip.len() < 768
        && o.items.iter().all(|c| {
            c.style <= 4
                && c.pct.is_none_or(|v| v <= 100)
                && [&c.value, &c.label, &c.timer, &c.icon]
                    .iter()
                    .all(|x| x.len() <= 64 && !x.chars().any(char::is_control))
        }))
    .then_some(o)
}
#[derive(Clone, Debug)]
pub enum Extension {
    Native(usize),
    Process { path: String, name: String },
    Legacy(usize),
}

pub fn extensions(dir: &Path, enabled: &[String], dlls: usize) -> Vec<Extension> {
    let mut rows: Vec<_> = (0..dlls).map(Extension::Legacy).collect();
    rows.extend((0..tm_config::PLATFORMS.len()).map(Extension::Native));
    let mut paths = enabled.to_vec();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let manifest = if path.is_dir() {
            path.join("plugin.toml")
        } else {
            path
        };
        if manifest.extension().is_some_and(|s| s == "toml") && manifest.is_file() {
            paths.push(manifest.to_string_lossy().into_owned());
        }
    }
    paths.sort();
    paths.dedup();
    for path in paths {
        let name = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| toml::from_str::<Manifest>(&text).ok())
            .map(|m| m.id);
        if let Some(name) = name {
            rows.push(Extension::Process { path, name });
        }
    }
    rows
}

pub fn start(path: &str, settings: Option<&String>) -> Option<Plugin> {
    let options: serde_json::Value =
        serde_json::from_str(settings.map_or("{}", String::as_str)).ok()?;
    if !options.is_object() {
        return None;
    }
    let path = Path::new(path).canonicalize().ok()?;
    let m: Manifest = toml::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    if m.v != 1
        || !m.id.contains('.')
        || !m
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return None;
    }
    let dir = path.parent()?.to_path_buf();
    let exe = dir.join(m.executable).canonicalize().ok()?;
    if !exe.starts_with(&dir) {
        return None;
    }
    let p = Plugin(Default::default());
    let weak = Arc::downgrade(&p.0);
    std::thread::spawn(move || {
        let mut attempts = 0;
        while weak.strong_count() > 0 && attempts < 4 {
            attempts += 1;
            let Ok(mut child) = crate::providers::command(exe.to_str().unwrap_or(""))
                .args(&m.args)
                .current_dir(&dir)
                .spawn()
            else {
                break;
            };
            let mut stdin = child.stdin.take().unwrap();
            let mut reader = BufReader::new(child.stdout.take().unwrap());
            let (tx, rx) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                loop {
                    let mut line = String::new();
                    if reader.by_ref().take(8193).read_line(&mut line).is_err()
                        || line.len() > 8192
                        || !line.ends_with('\n')
                    {
                        break;
                    }
                    let Some(o) = parse(&line) else { break };
                    if tx.send(o).is_err() {
                        break;
                    }
                }
            });
            'poll: while weak.strong_count() > 0 {
                if writeln!(
                    stdin,
                    "{}",
                    serde_json::json!({"v":1,"method":"poll","id":m.id,"options":options})
                )
                .is_err()
                {
                    break;
                }
                let Ok(o) = rx.recv_timeout(Duration::from_secs(4)) else {
                    break;
                };
                if let Some(state) = weak.upgrade() {
                    *state.lock().unwrap() = Some(o);
                }
                for _ in 0..m.interval.clamp(1, 3600) {
                    std::thread::sleep(Duration::from_secs(1));
                    if weak.strong_count() == 0 {
                        break 'poll;
                    }
                }
            }
            drop(rx);
            let _ = child.kill();
            let _ = child.wait();
            if let Some(state) = weak.upgrade() {
                *state.lock().unwrap() = None;
            }
            std::thread::sleep(Duration::from_secs(1 << attempts));
        }
    });
    Some(p)
}
#[test]
fn rejects_bad_frames() {
    assert!(parse(r#"{"v":2,"items":[]}"#).is_none());
    assert!(parse(r#"{"v":1,"items":[{"value":"ok"}]}"#).is_some());
}

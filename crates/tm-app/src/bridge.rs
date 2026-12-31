//! Send only the display projection. No vault, account secrets, executable paths or host commands.
use std::os::windows::fs::OpenOptionsExt;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tm_engine::Frame;

pub fn pipe(root: &Path) -> String {
    let key = root
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64));
    format!(r"\\.\pipe\rustyfiles-monitor-v1-{key:016x}")
}
fn exchange(root: &Path, frame: &Frame) -> Option<[u8; 3]> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::Pipes::PeekNamedPipe};
    let data = serde_json::to_vec(frame).ok()?;
    if data.len() > 16384 {
        return None;
    }
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0x10000)
        .open(pipe(root))
        .ok()?;
    f.write_all(&data).ok()?;
    for _ in 0..50 {
        let mut n = 0;
        unsafe { PeekNamedPipe(HANDLE(f.as_raw_handle()), None, 0, None, Some(&mut n), None) }
            .ok()?;
        if n >= 3 {
            let mut reply = [0; 3];
            f.read_exact(&mut reply).ok()?;
            return (reply[0] == 1).then_some(reply);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}
#[derive(Default)]
struct Exchange {
    current: Option<(PathBuf, Frame)>,
    last_ack: Option<(Instant, u8, u32)>,
    action: u8,
}
pub struct Bridge(Arc<Mutex<Exchange>>);
impl Bridge {
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(Exchange::default()));
        let weak = Arc::downgrade(&state);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(750));
                let Some(state) = weak.upgrade() else { break };
                let current = state.lock().unwrap().current.clone();
                if let Some((root, frame)) = current
                    && let Some([_, shown, action]) = exchange(&root, &frame)
                {
                    let mut s = state.lock().unwrap();
                    if shown == 1 {
                        s.last_ack = Some((Instant::now(), frame.slot, frame.monitor));
                    } else {
                        s.last_ack = None;
                    }
                    if action > 0 {
                        s.action = action;
                    }
                }
            }
        });
        Self(state)
    }
    pub fn submit(&self, root: Option<&Path>, frame: &Frame, enabled: bool) -> bool {
        let mut s = self.0.lock().unwrap();
        s.current = root
            .filter(|_| enabled && (1..=6).contains(&frame.slot))
            .map(|r| (r.to_owned(), frame.clone()));
        if s.current.is_none() {
            s.last_ack = None;
        }
        s.last_ack.is_some_and(|(t, slot, mon)| {
            t.elapsed() < Duration::from_millis(2200) && slot == frame.slot && mon == frame.monitor
        })
    }
    pub fn action(&self) -> u8 {
        std::mem::take(&mut self.0.lock().unwrap().action)
    }
}

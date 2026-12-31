use std::collections::HashMap;
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileWatchEvent {
    Changed(PathBuf),
}

/// Watches one or more files (e.g. `look.json`, `dock-state.json`) in a parent directory
/// using Win32 `ReadDirectoryChangesW` on Windows with a 1-second mtime fallback so atomic
/// `.tmp` + rename replacements are always detected without busy polling.
pub struct ConfigFileWatcher {
    stop: Arc<AtomicBool>,
    #[cfg(windows)]
    stop_event_raw: usize,
    handle: Option<JoinHandle<()>>,
}

impl ConfigFileWatcher {
    pub fn watch<F>(paths: Vec<PathBuf>, mut on_change: F) -> std::io::Result<Self>
    where
        F: FnMut(FileWatchEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        #[cfg(windows)]
        let stop_event_handle = create_manual_reset_event()?;
        #[cfg(windows)]
        let stop_event_raw = stop_event_handle.as_raw();

        let handle = std::thread::Builder::new()
            .name("tm-config-watcher".to_string())
            .spawn(move || {
                #[cfg(windows)]
                {
                    let _ = run_windows_watch_loop(paths, stop_bg, stop_event_raw, &mut on_change);
                }
                #[cfg(not(windows))]
                {
                    run_mtime_poll_loop(&paths, &stop_bg, &mut on_change);
                }
            })?;

        #[cfg(windows)]
        let stop_event_raw = stop_event_handle.into_raw();

        Ok(Self {
            stop,
            #[cfg(windows)]
            stop_event_raw,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        if self.stop_event_raw != 0 {
            unsafe {
                let _ = windows::Win32::System::Threading::SetEvent(
                    windows::Win32::Foundation::HANDLE(self.stop_event_raw as *mut _),
                );
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        #[cfg(windows)]
        if self.stop_event_raw != 0 {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(self.stop_event_raw as *mut _),
                );
            }
            self.stop_event_raw = 0;
        }
    }
}

impl Drop for ConfigFileWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn snapshot_mtimes(paths: &[PathBuf]) -> HashMap<PathBuf, Option<(SystemTime, u64)>> {
    let mut map = HashMap::with_capacity(paths.len());
    for p in paths {
        let meta = std::fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
        map.insert(p.clone(), meta);
    }
    map
}

fn check_mtimes<F: FnMut(FileWatchEvent)>(
    paths: &[PathBuf],
    prev: &mut HashMap<PathBuf, Option<(SystemTime, u64)>>,
    on_change: &mut F,
) {
    for p in paths {
        let cur = std::fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
        let changed = prev.get(p) != Some(&cur);
        if changed {
            prev.insert(p.clone(), cur);
            if cur.is_some() {
                on_change(FileWatchEvent::Changed(p.clone()));
            }
        }
    }
}

#[cfg(not(windows))]
fn run_mtime_poll_loop<F: FnMut(FileWatchEvent)>(
    paths: &[PathBuf],
    stop: &AtomicBool,
    on_change: &mut F,
) {
    let mut prev = snapshot_mtimes(paths);
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        if stop.load(Ordering::Relaxed) {
            break;
        }
        check_mtimes(paths, &mut prev, on_change);
    }
}

#[cfg(windows)]
struct OwnedHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl OwnedHandle {
    fn as_raw(&self) -> usize {
        self.0.0 as usize
    }

    fn into_raw(self) -> usize {
        let raw = self.0.0 as usize;
        std::mem::forget(self);
        raw
    }
}

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.0.is_null() && !self.0.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn create_manual_reset_event() -> std::io::Result<OwnedHandle> {
    use windows::Win32::System::Threading::CreateEventW;
    let h = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(OwnedHandle(h))
}

#[cfg(windows)]
fn run_windows_watch_loop<F: FnMut(FileWatchEvent)>(
    paths: Vec<PathBuf>,
    stop: Arc<AtomicBool>,
    stop_event_raw: usize,
    on_change: &mut F,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING, ReadDirectoryChangesW,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForMultipleObjects};
    use windows::core::PCWSTR;

    let mut prev_mtimes = snapshot_mtimes(&paths);
    let watch_dir = paths
        .first()
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    // Ensure directory handle can be opened; if parent dir doesn't exist yet, fall back to mtime poll until it exists.
    let mut wide_dir: Vec<u16> = watch_dir.as_os_str().encode_wide().collect();
    wide_dir.push(0);

    let dir_handle = unsafe {
        CreateFileW(
            PCWSTR(wide_dir.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    };

    let Ok(dir_handle) = dir_handle else {
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(1));
            if stop.load(Ordering::Relaxed) {
                break;
            }
            check_mtimes(&paths, &mut prev_mtimes, on_change);
        }
        return Ok(());
    };

    let io_event = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let stop_event = HANDLE(stop_event_raw as *mut _);

    let mut buffer = [0u8; 4096];
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_CREATION;

    while !stop.load(Ordering::Relaxed) {
        let mut overlapped = OVERLAPPED {
            hEvent: io_event,
            ..Default::default()
        };
        unsafe {
            let _ = ResetEvent(io_event);
        }
        let issued = unsafe {
            ReadDirectoryChangesW(
                dir_handle,
                buffer.as_mut_ptr() as *mut _,
                buffer.len() as u32,
                false,
                filter,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        if issued.is_err() {
            std::thread::sleep(Duration::from_secs(1));
            check_mtimes(&paths, &mut prev_mtimes, on_change);
            continue;
        }

        let wait_handles = [stop_event, io_event];
        let wait_res = unsafe { WaitForMultipleObjects(&wait_handles, false, 1000) };

        if wait_res == WAIT_OBJECT_0 {
            unsafe {
                let _ = CancelIoEx(dir_handle, Some(&overlapped));
            }
            let mut bytes_transferred = 0u32;
            let _ = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut bytes_transferred, true) };
            break;
        } else if wait_res.0 == WAIT_OBJECT_0.0 + 1 {
            let mut bytes_transferred = 0u32;
            let ok = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut bytes_transferred, false) };
            if ok.is_ok() {
                check_mtimes(&paths, &mut prev_mtimes, on_change);
            }
        } else if wait_res == WAIT_TIMEOUT {
            unsafe {
                let _ = CancelIoEx(dir_handle, Some(&overlapped));
            }
            let mut bytes_transferred = 0u32;
            let _ = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut bytes_transferred, true) };
            check_mtimes(&paths, &mut prev_mtimes, on_change);
        } else {
            unsafe {
                let _ = CancelIoEx(dir_handle, Some(&overlapped));
            }
            let mut bytes_transferred = 0u32;
            let _ = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut bytes_transferred, true) };
            break;
        }
    }

    unsafe {
        let _ = CloseHandle(io_event);
        let _ = CloseHandle(dir_handle);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn watcher_detects_atomic_replace_and_stops_cleanly() {
        let dir = std::env::temp_dir().join("tm_config_watcher_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("look.json");
        std::fs::write(&target, br#"{"version":1}"#).unwrap();

        let (tx, rx) = mpsc::channel();
        let mut watcher = ConfigFileWatcher::watch(vec![target.clone()], move |ev| {
            let _ = tx.send(ev);
        })
        .unwrap();

        std::thread::sleep(Duration::from_millis(100));
        let tmp = dir.join("look.json.tmp");
        std::fs::write(&tmp, br#"{"version":1,"theme":"light"}"#).unwrap();
        std::fs::rename(&tmp, &target).unwrap();

        let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(received, FileWatchEvent::Changed(target));
        watcher.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_repeated_start_stop_cycles_are_safe() {
        let dir = std::env::temp_dir().join("tm_config_watcher_cycles_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("look.json");
        std::fs::write(&target, br#"{"version":1}"#).unwrap();

        for i in 0..25 {
            let mut watcher = ConfigFileWatcher::watch(vec![target.clone()], |_| {}).unwrap();
            if i % 3 == 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
            if i % 2 == 0 {
                watcher.stop();
            }
            // Odd iterations exercise Drop::drop -> stop() without explicit stop().
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

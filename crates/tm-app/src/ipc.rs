use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_COPYDATA,
};
use windows::core::PCWSTR;

pub const IPC_COPYDATA_MAGIC: usize = 0x5246_544D; // "RFTM"

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcCommand {
    OpenSettings,
    Place(u8),
    Attach(std::path::PathBuf),
    Quit,
    Uninstall,
    ApplyCli {
        theme: Option<String>,
        lang: Option<String>,
    },
}

impl IpcCommand {
    pub fn encode_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

/// Computes a stable 64-bit FNV-1a hash of the normalized `config_dir` path so isolated
/// `--config-dir <temp>` test instances do not collide with the user's primary instance.
pub fn config_dir_scope_hash(config_dir: &Path) -> u64 {
    let canonical = std::fs::canonicalize(config_dir).unwrap_or_else(|_| config_dir.to_path_buf());
    let mut normalized = canonical.to_string_lossy().to_ascii_lowercase();
    while normalized.ends_with('\\') || normalized.ends_with('/') {
        normalized.pop();
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub fn mutex_name_for_config_dir(config_dir: &Path) -> String {
    format!(
        "Local\\RustyFilesTrafficMonitor_{:016x}",
        config_dir_scope_hash(config_dir)
    )
}

pub fn ipc_window_name_for_config_dir(config_dir: &Path) -> String {
    format!(
        "RustyFilesTrafficMonitor_IPC_{:016x}",
        config_dir_scope_hash(config_dir)
    )
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct SingleInstanceGuard {
    mutex_handle: HANDLE,
    pub already_running: bool,
}

impl SingleInstanceGuard {
    pub fn acquire(config_dir: &Path) -> Result<Self, String> {
        let name = to_wide_null(&mutex_name_for_config_dir(config_dir));
        let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }
            .map_err(|e| format!("CreateMutexW failed: {e}"))?;
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        Ok(Self {
            mutex_handle: handle,
            already_running,
        })
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.mutex_handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.mutex_handle);
            }
            self.mutex_handle = HANDLE::default();
        }
    }
}

pub fn find_running_ipc_window(config_dir: &Path) -> Option<HWND> {
    let win_name = to_wide_null(&ipc_window_name_for_config_dir(config_dir));
    let hwnd = unsafe { FindWindowW(PCWSTR(win_name.as_ptr()), PCWSTR(win_name.as_ptr())) };
    match hwnd {
        Ok(h) if !h.0.is_null() => Some(h),
        _ => None,
    }
}

pub fn send_ipc_command(config_dir: &Path, cmd: &IpcCommand) -> bool {
    let Some(target) = find_running_ipc_window(config_dir) else {
        return false;
    };
    let mut payload = cmd.encode_bytes();
    let cds = COPYDATASTRUCT {
        dwData: IPC_COPYDATA_MAGIC,
        cbData: payload.len() as u32,
        lpData: payload.as_mut_ptr() as *mut c_void,
    };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let mut result: usize = 0;
        let sent = SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&cds as *const COPYDATASTRUCT) as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut result),
        );
        sent.0 != 0
    }
}

/// Extracts an `IpcCommand` from a `WM_COPYDATA` `LPARAM` pointer.
///
/// # Safety
/// `lparam` must be a valid `COPYDATASTRUCT` pointer delivered by Win32 `WM_COPYDATA`.
pub unsafe fn decode_wm_copydata(lparam: LPARAM) -> Option<IpcCommand> {
    if lparam.0 == 0 {
        return None;
    }
    let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    if cds.dwData != IPC_COPYDATA_MAGIC || cds.lpData.is_null() || cds.cbData == 0 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
    IpcCommand::decode_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn ipc_command_roundtrip_and_scoped_names() {
        let cmd = IpcCommand::ApplyCli {
            theme: Some("black".to_string()),
            lang: Some("en".to_string()),
        };
        let bytes = cmd.encode_bytes();
        assert_eq!(IpcCommand::decode_bytes(&bytes), Some(cmd));

        let q = IpcCommand::Quit;
        assert_eq!(
            IpcCommand::decode_bytes(&q.encode_bytes()),
            Some(IpcCommand::Quit)
        );

        let dir_a = PathBuf::from(r"C:\Temp\instance_a");
        let dir_b = PathBuf::from(r"C:\Temp\instance_b");
        assert_ne!(
            mutex_name_for_config_dir(&dir_a),
            mutex_name_for_config_dir(&dir_b)
        );
        assert_ne!(
            ipc_window_name_for_config_dir(&dir_a),
            ipc_window_name_for_config_dir(&dir_b)
        );
        // Trailing slash equivalence
        assert_eq!(
            config_dir_scope_hash(&PathBuf::from(r"C:\Temp\instance_a\")),
            config_dir_scope_hash(&dir_a)
        );
    }
}

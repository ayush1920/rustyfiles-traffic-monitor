use crate::ipc::to_wide_null;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "RustyFilesTrafficMonitor";
const TASK_NAME: &str = "RustyFilesTrafficMonitor";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn set_registry_autorun(enable: bool) -> Result<(), String> {
    let subkey_w = to_wide_null(RUN_SUBKEY);
    let value_w = to_wide_null(RUN_VALUE_NAME);
    unsafe {
        let mut hkey = Default::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        );
        if status.is_err() {
            return Err(format!("RegOpenKeyExW failed: {:?}", status));
        }
        let res = if enable {
            let exe = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            let quoted = format!("\"{exe}\"");
            let data_w = to_wide_null(&quoted);
            let byte_slice = std::slice::from_raw_parts(
                data_w.as_ptr() as *const u8,
                data_w.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                Some(0),
                REG_SZ,
                Some(byte_slice),
            )
        } else {
            RegDeleteValueW(hkey, PCWSTR(value_w.as_ptr()))
        };
        let _ = RegCloseKey(hkey);
        if res.is_err() && enable {
            return Err(format!("RegSetValueExW failed: {:?}", res));
        }
    }
    Ok(())
}

pub fn set_task_scheduler_autorun(enable: bool) -> Result<(), String> {
    if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let tr = format!("\"{}\"", exe.to_string_lossy());
        let output = Command::new("schtasks.exe")
            .args([
                "/Create",
                "/TN",
                TASK_NAME,
                "/TR",
                &tr,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("failed to invoke schtasks: {e}"))?;
        if !output.status.success() {
            // Fallback without /RL HIGHEST for standard non-elevated accounts
            let output_std = Command::new("schtasks.exe")
                .args([
                    "/Create",
                    "/TN",
                    TASK_NAME,
                    "/TR",
                    &tr,
                    "/SC",
                    "ONLOGON",
                    "/F",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("failed to invoke schtasks: {e}"))?;
            if !output_std.status.success() {
                return Err(String::from_utf8_lossy(&output_std.stderr).into_owned());
            }
        }
    } else {
        let _ = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", TASK_NAME, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    Ok(())
}

pub fn remove_all_autostart() {
    let _ = set_registry_autorun(false);
    let _ = set_task_scheduler_autorun(false);
}

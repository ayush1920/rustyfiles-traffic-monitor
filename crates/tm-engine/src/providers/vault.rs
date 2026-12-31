//! Optional read-only adapter. The Windows user must explicitly choose vault.dat.
use super::*;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0},
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::w,
};
pub(super) fn read(path: &Path, source: &Source) -> Result<Quota> {
    let mut bytes = unsafe {
        let lock = CreateMutexW(None, false, w!("Local\\AntigravityQuotaVaultMutex"))
            .map_err(|_| "Vault busy")?;
        if !matches!(
            WaitForSingleObject(lock, 500),
            WAIT_OBJECT_0 | WAIT_ABANDONED
        ) {
            let _ = CloseHandle(lock);
            return Err("Vault busy");
        }
        let result = std::fs::read(path);
        let _ = ReleaseMutex(lock);
        let _ = CloseHandle(lock);
        result.map_err(|_| MISSING)?
    };
    if bytes.len() > 8_388_608 {
        return Err(MISSING);
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    let accounts = unsafe {
        CryptUnprotectData(&input, None, None, None, None, 1, &mut out)
            .map_err(|_| "Vault locked")?;
        let data = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = serde_json::from_slice::<Vec<Value>>(data);
        data.fill(0);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        result.map_err(|_| MISSING)?
    };
    let mut mapped = Vec::new();
    for a in accounts {
        let mut o = serde_json::json!({});
        for (from, to) in [
            ("Id", "id"),
            ("Label", "label"),
            ("IsActive", "is_active"),
            ("IsVisible", "is_visible"),
            ("AuthFailed", "auth_failed"),
            ("AuthGen", "auth_gen"),
            ("QuotaUpdatedAt", "quota_updated_at"),
            ("HasGemini", "has_gemini"),
            ("HasClaude", "has_claude"),
            ("HasArgon", "has_argon"),
        ] {
            o[to] = a[from].clone();
        }
        for (from, to) in [
            ("GFiveH", "g_5h"),
            ("GWeekly", "g_wk"),
            ("CFiveH", "c_5h"),
            ("CWeekly", "c_wk"),
            ("AWeekly", "a_wk"),
        ] {
            o[to] = a[from].clone();
            o[format!("{to}_reset_at")] = a[format!("{from}ResetAt")].clone();
        }
        mapped.push(o);
    }
    parse(
        0,
        &serde_json::json!({"schema_version":1,"accounts":mapped}),
        source,
        chrono::Utc::now().timestamp(),
    )
}

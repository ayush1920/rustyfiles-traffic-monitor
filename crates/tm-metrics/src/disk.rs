use crate::pdh::PdhQuery;
use tm_core::DriveSpaceInfo;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::core::PCWSTR;

const DRIVE_FIXED: u32 = 3;

/// Queries logical fixed drives on Windows (`C:`, `D:`, ...) with total/used/free bytes and fill %.
pub fn query_drive_spaces() -> Vec<DriveSpaceInfo> {
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in buf[..len].split(|&c| c == 0) {
        if part.is_empty() {
            continue;
        }
        let mut root_w: Vec<u16> = part.to_vec();
        root_w.push(0);
        let dtype = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };
        if dtype != DRIVE_FIXED {
            continue;
        }
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root_w.as_ptr()),
                Some(&mut avail),
                Some(&mut total),
                Some(&mut free),
            )
            .is_ok()
        };
        if !ok || total == 0 {
            continue;
        }
        let used = total.saturating_sub(free);
        let pct = ((used as f64 * 100.0) / (total as f64))
            .round()
            .clamp(0.0, 100.0) as u8;
        let mut vol_name = [0u16; 128];
        let label = unsafe {
            if GetVolumeInformationW(
                PCWSTR(root_w.as_ptr()),
                Some(&mut vol_name),
                None,
                None,
                None,
                None,
            )
            .is_ok()
            {
                let nul = vol_name.iter().position(|&c| c == 0).unwrap_or(vol_name.len());
                String::from_utf16_lossy(&vol_name[..nul]).trim().to_string()
            } else {
                String::new()
            }
        };
        let mount = String::from_utf16_lossy(part)
            .trim_end_matches('\\')
            .to_ascii_uppercase();
        out.push(DriveSpaceInfo {
            mount,
            label,
            used_bytes: used,
            total_bytes: total,
            free_bytes: free,
            used_percent: pct,
        });
    }
    out.sort_by(|a, b| a.mount.cmp(&b.mount));
    out
}

/// Converts PDH `% Idle Time` into disk utilization `[0, 100]`,
/// clamping multi-queue NVMe/RAID `>100%` idle time cleanly (`DiskUsage.cpp`).
#[inline]
pub fn disk_utilization_from_idle(idle_percent: f64) -> i32 {
    if !idle_percent.is_finite() {
        return 0;
    }
    let clamped_idle = idle_percent.clamp(0.0, 100.0);
    let utilization = 100.0 - clamped_idle;
    (utilization.round() as i32).clamp(0, 100)
}

pub struct DiskSampler {
    query: Option<PdhQuery>,
    disk_names: Vec<String>,
}

impl DiskSampler {
    pub fn new() -> Self {
        let mut query = PdhQuery::open_english(r"\PhysicalDisk(*)\% Idle Time");
        let mut disk_names = Vec::new();
        if let Some(ref mut q) = query
            && let Some(items) = q.collect_array()
        {
            disk_names = items.into_iter().map(|i| i.name).collect();
        }
        Self { query, disk_names }
    }

    pub fn disk_names(&self) -> &[String] {
        &self.disk_names
    }

    /// Samples disk utilization (`0..=100`) for `preferred_name` (e.g. `"_Total"` or `"0 C:"`),
    /// falling back to `"_Total"` or the first available instance.
    pub fn sample_usage(&mut self, preferred_name: &str) -> Option<i32> {
        let query = self.query.as_mut()?;
        let items = query.collect_array()?;
        if items.is_empty() {
            return None;
        }
        self.disk_names = items.iter().map(|i| i.name.clone()).collect();

        let matched = items
            .iter()
            .find(|item| item.name.eq_ignore_ascii_case(preferred_name))
            .or_else(|| {
                // Support drive-letter substring match (e.g. "C:" matches "0 C:")
                if preferred_name.is_empty() {
                    None
                } else {
                    items.iter().find(|item| {
                        item.name
                            .to_ascii_lowercase()
                            .contains(&preferred_name.to_ascii_lowercase())
                    })
                }
            })
            .or_else(|| items.iter().find(|item| item.name == "_Total"))
            .or_else(|| items.first())?;

        Some(disk_utilization_from_idle(matched.value))
    }
}

impl Default for DiskSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_idle_clamping_handles_multiqueue_nvme() {
        assert_eq!(disk_utilization_from_idle(400.0), 0);
        assert_eq!(disk_utilization_from_idle(105.5), 0);
        assert_eq!(disk_utilization_from_idle(100.0), 0);
        assert_eq!(disk_utilization_from_idle(0.0), 100);
        assert_eq!(disk_utilization_from_idle(-12.0), 100);
        assert_eq!(disk_utilization_from_idle(62.4), 38);
        assert_eq!(disk_utilization_from_idle(62.6), 37);
        assert_eq!(disk_utilization_from_idle(f64::NAN), 0);
    }

    #[test]
    fn query_drive_spaces_finds_fixed_windows_volumes() {
        let drives = query_drive_spaces();
        assert!(!drives.is_empty(), "expected at least one fixed drive (e.g. C:)");
        for d in &drives {
            assert!(d.total_bytes > 0);
            assert!(d.used_bytes <= d.total_bytes);
            assert!(d.used_percent <= 100);
            assert!(d.mount.ends_with(':'));
        }
    }
}

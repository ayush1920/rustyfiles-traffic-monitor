use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryStats {
    pub usage_percent: i32,
    pub used_kb: u64,
    pub total_kb: u64,
    pub available_kb: u64,
}

pub fn query_memory_stats() -> Option<MemoryStats> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };

    let total_kb = status.ullTotalPhys / 1024;
    let available_kb = status.ullAvailPhys / 1024;
    let used_kb = status.ullTotalPhys.saturating_sub(status.ullAvailPhys) / 1024;
    let usage_percent = (status.dwMemoryLoad as i32).clamp(0, 100);

    Some(MemoryStats {
        usage_percent,
        used_kb,
        total_kb,
        available_kb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_memory_stats_are_sane() {
        let mem = query_memory_stats().expect("GlobalMemoryStatusEx should succeed");
        assert!(mem.total_kb > 0);
        assert!(mem.available_kb <= mem.total_kb);
        assert!(mem.used_kb <= mem.total_kb);
        assert!((0..=100).contains(&mem.usage_percent));
    }
}

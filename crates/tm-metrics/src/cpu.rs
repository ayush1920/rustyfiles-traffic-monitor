use crate::pdh::PdhQuery;
use tm_core::CpuMethod;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Power::{
    CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation,
};
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemCpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

impl SystemCpuTimes {
    fn from_filetimes(idle: FILETIME, kernel: FILETIME, user: FILETIME) -> Self {
        Self {
            idle: filetime_to_u64(idle),
            kernel: filetime_to_u64(kernel),
            user: filetime_to_u64(user),
        }
    }
}

#[inline]
const fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Pure CPU utilization math for `GetSystemTimes` deltas, matching `CPUUsage.cpp`.
/// Note that on Windows `kernel` time includes `idle` time.
pub fn compute_cpu_times_percent(prev: SystemCpuTimes, curr: SystemCpuTimes) -> i32 {
    let idle = curr.idle.saturating_sub(prev.idle);
    let kernel = curr.kernel.saturating_sub(prev.kernel);
    let user = curr.user.saturating_sub(prev.user);
    let total = kernel.saturating_add(user);
    if total == 0 {
        return 0;
    }
    let busy = total.saturating_sub(idle);
    ((busy.saturating_mul(100)) / total).min(100) as i32
}

pub fn query_system_cpu_times() -> Option<SystemCpuTimes> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    Some(SystemCpuTimes::from_filetimes(idle, kernel, user))
}

/// Queries maximum CPU clock frequency in GHz via `CallNtPowerInformation(ProcessorInformation)`.
pub fn query_max_cpu_freq_ghz() -> Option<f32> {
    let mut sys_info = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut sys_info) };
    let count = sys_info.dwNumberOfProcessors.max(1) as usize;

    let mut infos = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    let byte_len = (infos.len() * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()) as u32;
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(infos.as_mut_ptr() as *mut core::ffi::c_void),
            byte_len,
        )
    };
    if status.0 != 0 {
        return None;
    }

    let max_mhz = infos.iter().map(|i| i.MaxMhz).max().unwrap_or(0);
    if max_mhz == 0 {
        None
    } else {
        Some(max_mhz as f32 / 1000.0)
    }
}

pub struct CpuSampler {
    pdh_utility: Option<PdhQuery>,
    pdh_time: Option<PdhQuery>,
    pdh_perf: Option<PdhQuery>,
    max_cpu_freq_ghz: Option<f32>,
    prev_times: Option<SystemCpuTimes>,
}

impl CpuSampler {
    pub fn new() -> Self {
        let pdh_utility =
            PdhQuery::open_english(r"\Processor Information(_Total)\% Processor Utility");
        let pdh_time = if pdh_utility.is_none() {
            PdhQuery::open_english(r"\Processor Information(_Total)\% Processor Time")
        } else {
            None
        };
        let pdh_perf =
            PdhQuery::open_english(r"\Processor Information(_Total)\% Processor Performance");
        let max_cpu_freq_ghz = query_max_cpu_freq_ghz();
        let prev_times = query_system_cpu_times();

        Self {
            pdh_utility,
            pdh_time,
            pdh_perf,
            max_cpu_freq_ghz,
            prev_times,
        }
    }

    pub fn sample_usage(&mut self, method: CpuMethod) -> i32 {
        // Always advance GetSystemTimes baseline so fallback or mode switches remain accurate.
        let curr_times = query_system_cpu_times();
        let sys_usage = match (self.prev_times, curr_times) {
            (Some(prev), Some(curr)) => compute_cpu_times_percent(prev, curr),
            _ => 0,
        };
        if curr_times.is_some() {
            self.prev_times = curr_times;
        }

        match method {
            CpuMethod::CpuTime => sys_usage,
            CpuMethod::Pdh => {
                if let Some(val) = self.sample_pdh_usage() {
                    val
                } else {
                    sys_usage
                }
            }
        }
    }

    fn sample_pdh_usage(&mut self) -> Option<i32> {
        if let Some(ref mut query) = self.pdh_utility {
            if let Some(val) = query.collect_scalar() {
                return Some((val.round() as i32).clamp(0, 100));
            }
            // If % Processor Utility fails at runtime (e.g. older OS), lazily open % Processor Time.
            if self.pdh_time.is_none() {
                self.pdh_time =
                    PdhQuery::open_english(r"\Processor Information(_Total)\% Processor Time");
            }
        }
        if let Some(ref mut query) = self.pdh_time
            && let Some(val) = query.collect_scalar()
        {
            return Some((val.round() as i32).clamp(0, 100));
        }
        None
    }

    pub fn sample_freq_ghz(&mut self) -> Option<f32> {
        let max_ghz = self.max_cpu_freq_ghz?;
        let perf_pct = self.pdh_perf.as_mut()?.collect_scalar()?;
        if perf_pct < 0.0 {
            return None;
        }
        Some((perf_pct as f32 / 100.0) * max_ghz)
    }
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_times_delta_math() {
        let prev = SystemCpuTimes {
            idle: 1000,
            kernel: 2000,
            user: 1000,
        };
        let curr = SystemCpuTimes {
            idle: 1500,
            kernel: 2600,
            user: 1400,
        };
        // total delta = 600 + 400 = 1000, idle delta = 500 -> busy = 500 -> 50%
        assert_eq!(compute_cpu_times_percent(prev, curr), 50);

        // Zero delta returns 0 cleanly
        assert_eq!(compute_cpu_times_percent(curr, curr), 0);

        // Idle exceeding total clamps to 0
        let weird = SystemCpuTimes {
            idle: 5000,
            kernel: 2700,
            user: 1500,
        };
        assert_eq!(compute_cpu_times_percent(curr, weird), 0);
    }

    #[test]
    fn live_cpu_usage_and_freq() {
        let mut sampler = CpuSampler::new();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let pdh_usage = sampler.sample_usage(CpuMethod::Pdh);
        let time_usage = sampler.sample_usage(CpuMethod::CpuTime);
        assert!((0..=100).contains(&pdh_usage));
        assert!((0..=100).contains(&time_usage));
        if let Some(freq) = sampler.sample_freq_ghz() {
            assert!(freq > 0.1 && freq < 10.0, "unexpected CPU freq: {freq}");
        }
    }
}

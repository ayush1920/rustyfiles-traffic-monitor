use crate::pdh::PdhQuery;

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
}

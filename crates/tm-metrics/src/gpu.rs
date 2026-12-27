use crate::pdh::{CounterValueItem, PdhQuery};
use std::collections::HashMap;

/// Aggregates PDH `\GPU Engine(*)\Utilization Percentage` instances matching Windows Task Manager
/// and `GpuUsage.cpp`: sums per engine-type suffix (after last `_`) and takes maximum across types.
pub fn aggregate_gpu_engine_samples(items: &[CounterValueItem]) -> Option<i32> {
    if items.is_empty() {
        return None;
    }
    let mut by_engine_type: HashMap<&str, f64> = HashMap::new();
    for item in items {
        if !item.value.is_finite() || item.value < 0.0 {
            continue;
        }
        let engine_type = match item.name.rfind('_') {
            Some(pos) => &item.name[pos + 1..],
            None => item.name.as_str(),
        };
        *by_engine_type.entry(engine_type).or_insert(0.0) += item.value;
    }
    if by_engine_type.is_empty() {
        return None;
    }
    let max_val = by_engine_type
        .values()
        .copied()
        .fold(0.0_f64, |acc, v| acc.max(v));
    Some((max_val.round() as i32).clamp(0, 100))
}

pub struct GpuSampler {
    query: Option<PdhQuery>,
}

impl GpuSampler {
    pub fn new() -> Self {
        let query = PdhQuery::open_english(r"\GPU Engine(*)\Utilization Percentage");
        Self { query }
    }

    pub fn sample_usage(&mut self) -> Option<i32> {
        let query = self.query.as_mut()?;
        let items = query.collect_array()?;
        aggregate_gpu_engine_samples(&items)
    }
}

impl Default for GpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_engine_type_aggregation_sums_per_type_and_takes_max() {
        let items = vec![
            CounterValueItem {
                name: "pid_1234_luid_0x0001_phys_0_eng_0_engtype_3D".into(),
                value: 14.2,
            },
            CounterValueItem {
                name: "pid_5678_luid_0x0001_phys_0_eng_0_engtype_3D".into(),
                value: 21.6,
            },
            CounterValueItem {
                name: "pid_5678_luid_0x0001_phys_0_eng_1_engtype_VideoDecode".into(),
                value: 54.4,
            },
            CounterValueItem {
                name: "pid_9999_luid_0x0001_phys_0_eng_2_engtype_Copy".into(),
                value: 4.0,
            },
        ];
        // 3D = 35.8, VideoDecode = 54.4, Copy = 4.0 -> max = 54.4 -> 54
        assert_eq!(aggregate_gpu_engine_samples(&items), Some(54));

        // Clamps above 100
        let over = vec![
            CounterValueItem {
                name: "a_engtype_3D".into(),
                value: 75.0,
            },
            CounterValueItem {
                name: "b_engtype_3D".into(),
                value: 45.0,
            },
        ];
        assert_eq!(aggregate_gpu_engine_samples(&over), Some(100));
        assert_eq!(aggregate_gpu_engine_samples(&[]), None);
    }
}

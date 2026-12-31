pub mod sensor_select;
pub use sensor_select::{
    AVERAGE_TEMPERATURE_LABEL, DiskTempEntry, LinuxSysfsSensors, average_cpu_temperature,
    build_cpu_sensor_list, build_disk_dropdown_list, extract_physical_disk_index,
    is_distance_to_tjmax, is_valid_temp_c, parse_linux_df_output, scan_linux_sysfs_sensors,
    select_cpu_temperature, select_hdd_temperature, select_hdd_usage,
};

#[cfg(windows)]
pub mod cpu;
#[cfg(windows)]
pub mod disk;
#[cfg(windows)]
pub mod engine;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod memory;
#[cfg(windows)]
pub mod network;
#[cfg(windows)]
pub mod pdh;
#[cfg(windows)]
pub mod sensors;

#[cfg(windows)]
pub use cpu::{CpuSampler, SystemCpuTimes, compute_cpu_times_percent, query_max_cpu_freq_ghz};
#[cfg(windows)]
pub use disk::{DiskSampler, disk_utilization_from_idle, query_drive_spaces};
#[cfg(windows)]
pub use engine::{MetricsConfig, MetricsEngine, MetricsPoller, MetricsUpdate};
#[cfg(windows)]
pub use gpu::{GpuSampler, aggregate_gpu_engine_samples};
#[cfg(windows)]
pub use memory::{MemoryStats, query_memory_stats};
#[cfg(windows)]
pub use network::{
    AdapterConnectionDetail, AdapterSelectionMode, NetworkSample, NetworkTracker,
    RawAdapterSnapshot, discover_adapters, filter_visible_adapters,
};
#[cfg(windows)]
pub use pdh::{CounterValueItem, PdhQuery};
#[cfg(windows)]
pub use sensors::{
    ExternalTelemetrySnapshot, SensorReadings, SensorSampler, parse_hwinfo_shared_mem,
    query_storage_temperature_entries, query_storage_temperatures, tenths_kelvin_to_celsius,
};

#[cfg(target_os = "linux")]
pub mod linux;

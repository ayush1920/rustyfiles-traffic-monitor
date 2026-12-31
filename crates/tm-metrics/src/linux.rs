//! Native Linux system & hardware sensor sampler (unprivileged `sysfs`/`procfs` + dynamic `libnvidia-ml.so.1`).
//!
//! Keeps previous byte counters per device (including unselected devices) so a new adapter or reset
//! never reports lifetime bytes, and mirrors Windows TrafficMonitor's full hardware-monitoring options:
//! `HardwareItems` gating, per-sensor `cpu_core_name`, per-disk `hard_disk_name` (usage + temperature),
//! multi-chip `hwmon` + `thermal_zone` scanning, and dynamic NVIDIA NVML support.

use crate::sensor_select::{
    AVERAGE_TEMPERATURE_LABEL, DiskTempEntry, LinuxSysfsSensors, build_cpu_sensor_list,
    is_valid_temp_c, parse_linux_df_output, scan_linux_sysfs_sensors, select_cpu_temperature,
    select_hdd_temperature,
};
use std::{
    collections::HashMap,
    ffi::{CStr, c_char, c_int, c_void},
    fs,
    path::Path,
    process::Command,
    time::Instant,
};
use tm_config::AppConfig;
use tm_core::{AdapterInfo, DriveSpaceInfo, HardwareItems, MonitorSnapshot};

// ============================================================================
// Dynamic Linux NVIDIA NVML (`libnvidia-ml.so.1`) via dlopen (zero link dep)
// ============================================================================

const RTLD_LAZY: c_int = 1;
const NVML_SUCCESS: c_int = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlInitV2Fn = unsafe extern "C" fn() -> c_int;
type NvmlShutdownFn = unsafe extern "C" fn() -> c_int;
type NvmlDeviceGetCountV2Fn = unsafe extern "C" fn(*mut u32) -> c_int;
type NvmlDeviceGetHandleByIndexV2Fn = unsafe extern "C" fn(u32, *mut *mut c_void) -> c_int;
type NvmlDeviceGetTemperatureFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> c_int;
type NvmlDeviceGetUtilizationRatesFn =
    unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> c_int;

struct LinuxNvmlClient {
    handle: *mut c_void,
    shutdown: NvmlShutdownFn,
    get_count: Option<NvmlDeviceGetCountV2Fn>,
    get_handle: NvmlDeviceGetHandleByIndexV2Fn,
    get_temp: NvmlDeviceGetTemperatureFn,
    get_util: Option<NvmlDeviceGetUtilizationRatesFn>,
}

unsafe impl Send for LinuxNvmlClient {}

impl LinuxNvmlClient {
    fn try_load() -> Option<Self> {
        unsafe {
            let mut handle = dlopen(c"libnvidia-ml.so.1".as_ptr(), RTLD_LAZY);
            if handle.is_null() {
                handle = dlopen(c"libnvidia-ml.so".as_ptr(), RTLD_LAZY);
            }
            if handle.is_null() {
                return None;
            }
            let sym = |name: &CStr| -> Option<*mut c_void> {
                let p = dlsym(handle, name.as_ptr());
                if p.is_null() { None } else { Some(p) }
            };
            let Some(init_p) = sym(c"nvmlInit_v2") else {
                dlclose(handle);
                return None;
            };
            let Some(shut_p) = sym(c"nvmlShutdown") else {
                dlclose(handle);
                return None;
            };
            let Some(gh_p) = sym(c"nvmlDeviceGetHandleByIndex_v2") else {
                dlclose(handle);
                return None;
            };
            let Some(gt_p) = sym(c"nvmlDeviceGetTemperature") else {
                dlclose(handle);
                return None;
            };
            let init: NvmlInitV2Fn = std::mem::transmute(init_p);
            let shutdown: NvmlShutdownFn = std::mem::transmute(shut_p);
            let get_handle: NvmlDeviceGetHandleByIndexV2Fn = std::mem::transmute(gh_p);
            let get_temp: NvmlDeviceGetTemperatureFn = std::mem::transmute(gt_p);
            let get_count: Option<NvmlDeviceGetCountV2Fn> =
                sym(c"nvmlDeviceGetCount_v2").map(|p| std::mem::transmute(p));
            let get_util: Option<NvmlDeviceGetUtilizationRatesFn> =
                sym(c"nvmlDeviceGetUtilizationRates").map(|p| std::mem::transmute(p));

            if init() != NVML_SUCCESS {
                dlclose(handle);
                return None;
            }
            Some(Self {
                handle,
                shutdown,
                get_count,
                get_handle,
                get_temp,
                get_util,
            })
        }
    }

    fn query(&self) -> (Option<f32>, Option<i32>) {
        let mut count = 1u32;
        if let Some(gc) = self.get_count {
            let mut c = 0u32;
            if unsafe { gc(&mut c) } == NVML_SUCCESS && c > 0 {
                count = c.min(8);
            }
        }
        let mut max_temp: Option<f32> = None;
        let mut max_util: Option<i32> = None;
        for idx in 0..count {
            let mut dev: *mut c_void = std::ptr::null_mut();
            if unsafe { (self.get_handle)(idx, &mut dev) } != NVML_SUCCESS || dev.is_null() {
                continue;
            }
            let mut t = 0u32;
            if unsafe { (self.get_temp)(dev, NVML_TEMPERATURE_GPU, &mut t) } == NVML_SUCCESS
                && t > 0
                && t <= 150
            {
                let tf = t as f32;
                max_temp = Some(max_temp.map_or(tf, |p| p.max(tf)));
            }
            if let Some(gu) = self.get_util {
                let mut u = NvmlUtilization::default();
                if unsafe { gu(dev, &mut u) } == NVML_SUCCESS {
                    let pct = (u.gpu as i32).clamp(0, 100);
                    max_util = Some(max_util.map_or(pct, |p| p.max(pct)));
                }
            }
        }
        (max_temp, max_util)
    }
}

impl Drop for LinuxNvmlClient {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = dlclose(self.handle);
        }
    }
}

// ============================================================================
// Core Procfs / Sysfs Helpers
// ============================================================================

fn file(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default()
}

fn numeric(p: impl AsRef<Path>) -> Option<i64> {
    file(p).trim().parse().ok()
}

fn percentage(n: u64, total: u64) -> i32 {
    if total == 0 {
        -1
    } else {
        (n as f64 * 100. / total as f64).round().clamp(0., 100.) as i32
    }
}

fn counters(s: &str) -> (u64, u64) {
    let a = s
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse::<u64>().ok())
        .take(8)
        .collect::<Vec<_>>();
    (
        a.iter().sum(),
        a.get(3).unwrap_or(&0) + a.get(4).unwrap_or(&0),
    )
}

fn delta(old: Option<(u64, u64)>, new: (u64, u64)) -> (u64, u64) {
    if new.0 == u64::MAX || new.1 == u64::MAX {
        return (0, 0);
    }
    match old {
        Some((a, b)) if new.0 >= a && new.1 >= b => (new.0 - a, new.1 - b),
        _ => (0, 0),
    }
}

fn sample_linux_cpu_freq_ghz() -> f32 {
    let mut sum_khz = 0.0_f64;
    let mut count = 0usize;
    if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
        for ent in entries.flatten() {
            let fname = ent.file_name();
            let Some(s) = fname.to_str() else { continue };
            if let Some(rest) = s.strip_prefix("cpu")
                && !rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
                && let Some(khz) = numeric(ent.path().join("cpufreq/scaling_cur_freq"))
                && khz > 0
            {
                sum_khz += khz as f64;
                count += 1;
            }
        }
    }
    if count > 0 {
        return (sum_khz / count as f64 / 1e6) as f32;
    }
    // Fallback to /proc/cpuinfo ("cpu MHz : ...")
    let mut sum_mhz = 0.0_f64;
    let mut mhz_cnt = 0usize;
    for line in file("/proc/cpuinfo").lines() {
        if let Some(rest) = line.strip_prefix("cpu MHz")
            && let Some((_, val)) = rest.split_once(':')
            && let Ok(mhz) = val.trim().parse::<f64>()
            && mhz > 0.0
        {
            sum_mhz += mhz;
            mhz_cnt += 1;
        }
    }
    if mhz_cnt > 0 {
        (sum_mhz / mhz_cnt as f64 / 1000.0) as f32
    } else {
        -1.0
    }
}

fn disk_matches_pref(dev_name: &str, display_name: &str, pref: &str) -> bool {
    let p = pref.trim();
    if p.is_empty() || p.eq_ignore_ascii_case("_total") || p.eq_ignore_ascii_case("all") || p.eq_ignore_ascii_case("all disks") {
        return true;
    }
    if dev_name.eq_ignore_ascii_case(p) || display_name.eq_ignore_ascii_case(p) {
        return true;
    }
    let pl = p.to_ascii_lowercase();
    let dl = dev_name.to_ascii_lowercase();
    let disp_l = display_name.to_ascii_lowercase();
    pl.starts_with(&format!("{dl} ")) || disp_l.contains(&pl) || pl.contains(&dl)
}

#[derive(Default)]
pub struct Sampler {
    last: Option<Instant>,
    cpu: Option<(u64, u64)>,
    net: HashMap<String, (u64, u64)>,
    disks: HashMap<String, u64>,
    active: Option<String>,
    last_busy: Option<Instant>,
    nvml: Option<Option<LinuxNvmlClient>>,
    cached_sensors: Option<(Instant, LinuxSysfsSensors, Option<f32>, Option<i32>)>,
    cached_drives: Option<(Instant, Vec<DriveSpaceInfo>)>,
}

pub struct Sample {
    pub snapshot: MonitorSnapshot,
    pub up: u64,
    pub down: u64,
    pub cpu_sensors: Vec<String>,
    pub disks: Vec<String>,
    pub sensor_backend: String,
}

impl Sampler {
    pub fn poll(&mut self, cfg: &AppConfig) -> Sample {
        let now = Instant::now();
        let elapsed = self
            .last
            .replace(now)
            .map_or(1., |t| now.duration_since(t).as_secs_f64().max(0.001));
        let mut snap = MonitorSnapshot {
            sample_interval_ms: (elapsed * 1000.) as u32,
            ..Default::default()
        };
        let cpu = counters(&file("/proc/stat"));
        let (total, idle) = delta(self.cpu.replace(cpu), cpu);
        snap.cpu_usage = percentage(total.saturating_sub(idle), total);

        let memory = file("/proc/meminfo");
        let kb = |name: &str| {
            memory
                .lines()
                .find_map(|line| {
                    line.strip_prefix(name)?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
                .unwrap_or(0)
        };
        snap.total_memory_kb = kb("MemTotal:");
        snap.used_memory_kb = snap.total_memory_kb.saturating_sub(kb("MemAvailable:"));
        snap.memory_usage = percentage(snap.used_memory_kb, snap.total_memory_kb);

        let mut entries = Vec::new();
        let mut fresh = HashMap::new();
        for line in file("/proc/net/dev").lines().skip(2) {
            let Some((name, row)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim();
            let p = Path::new("/sys/class/net").join(name);
            let values = row.split_whitespace().collect::<Vec<_>>();
            let Some((up, down)) = values
                .get(8)
                .and_then(|s| s.parse().ok())
                .zip(values.first().and_then(|s| s.parse().ok()))
            else {
                continue;
            };
            let bytes = (up, down);
            let raw_d = delta(self.net.get(name).copied(), bytes);
            let max_cap =
                ((12_500_000_000f64 * elapsed.max(1.0)) as u64).max(4 * 1024 * 1024 * 1024);
            let d = (
                if raw_d.0 <= max_cap { raw_d.0 } else { 0 },
                if raw_d.1 <= max_cap { raw_d.1 } else { 0 },
            );
            if up != u64::MAX && down != u64::MAX {
                fresh.insert(name.to_string(), bytes);
            }
            let state = file(p.join("operstate"));
            let hw = p.join("device").exists();
            let hidden = cfg
                .general
                .connections_hide
                .iter()
                .any(|s| s.eq_ignore_ascii_case(name));
            let enabled = name != "lo"
                && (cfg.general.show_all_interface || !hidden)
                && state.trim() != "down";
            if cfg.general.show_all_interface || (name != "lo" && !hidden) {
                snap.adapters.push(AdapterInfo {
                    name: name.into(),
                    friendly_name: name.into(),
                    is_up: enabled,
                    is_hardware: hw,
                    is_loopback: name == "lo",
                    bytes_sent_total: up,
                    bytes_recv_total: down,
                    ..Default::default()
                });
            }
            if enabled {
                entries.push((name.to_owned(), hw, d, up.saturating_add(down)));
            }
        }
        self.net = fresh;

        let has_hw = entries.iter().any(|x| x.1);
        let pool = entries
            .iter()
            .filter(|e| !has_hw || e.1)
            .collect::<Vec<_>>();
        let is_single = !cfg.connection.select_all
            && !cfg.connection.auto_select
            && !cfg.connection.connection_name.trim().is_empty();
        let chosen = if cfg.connection.select_all {
            pool
        } else if is_single {
            let target = cfg.connection.connection_name.trim();
            entries
                .iter()
                .filter(|e| e.0.eq_ignore_ascii_case(target))
                .collect()
        } else {
            let current = pool
                .iter()
                .copied()
                .find(|e| Some(&e.0) == self.active.as_ref());
            let curr_delta = current.map(|x| x.2.0.saturating_add(x.2.1)).unwrap_or(0);
            let max_alt = pool
                .iter()
                .copied()
                .filter(|e| Some(&e.0) != self.active.as_ref())
                .map(|x| x.2.0.saturating_add(x.2.1))
                .max()
                .unwrap_or(0);
            let curr_bps = (curr_delta as f64 / elapsed) as u64;
            let alt_bps = (max_alt as f64 / elapsed) as u64;
            let trickle_dwarfed =
                curr_bps < 1024 && alt_bps >= 4096 && max_alt >= curr_delta.saturating_mul(8);

            if current.is_some() && curr_delta > 0 && !trickle_dwarfed {
                self.last_busy = Some(now);
            } else if current.is_some() && self.last_busy.is_none() {
                self.last_busy = Some(now);
            }

            let winner = if let Some(curr) = current {
                if self.last_busy.is_some_and(|t| t.elapsed().as_secs() < 30) {
                    Some(curr)
                } else {
                    let alt_live = pool
                        .iter()
                        .copied()
                        .filter(|e| e.0 != curr.0 && e.2.0.saturating_add(e.2.1) > curr_delta)
                        .max_by_key(|x| x.2.0.saturating_add(x.2.1));
                    self.last_busy = Some(now);
                    alt_live.or(Some(curr))
                }
            } else {
                let picked = pool
                    .iter()
                    .copied()
                    .filter(|x| x.2 != (0, 0))
                    .max_by_key(|x| x.2.0.saturating_add(x.2.1))
                    .or_else(|| pool.iter().copied().max_by_key(|x| x.3));
                if picked.is_some() {
                    self.last_busy = Some(now);
                }
                picked
            };
            self.active = winner.map(|x| x.0.clone());
            winner.into_iter().collect()
        };
        let (up, down) = chosen.iter().fold((0u64, 0u64), |(up, down), e| {
            (up.saturating_add(e.2.0), down.saturating_add(e.2.1))
        });
        snap.active_adapter_name = if cfg.connection.select_all && !chosen.is_empty() {
            Some(format!("All ({})", chosen.len()))
        } else if chosen.len() == 1 {
            Some(chosen[0].0.clone())
        } else {
            None
        };
        snap.up_speed_bps = (up as f64 / elapsed) as u64;
        snap.down_speed_bps = (down as f64 / elapsed) as u64;

        // Discover physical block devices and measure disk utilization matching `hard_disk_name`.
        let mut discovered_disks: Vec<String> = Vec::new();
        for line in file("/proc/diskstats").lines() {
            let row: Vec<_> = line.split_whitespace().collect();
            if row.len() < 14 {
                continue;
            }
            let name = row[2];
            if name.starts_with("loop")
                || name.starts_with("ram")
                || name.starts_with("zram")
                || name.starts_with("dm-")
                || name.starts_with("sr")
                || !Path::new("/sys/block").join(name).exists()
            {
                continue;
            }
            let model = file(Path::new("/sys/block").join(name).join("device/model"))
                .trim()
                .to_string();
            let display = if model.is_empty() {
                name.to_string()
            } else {
                format!("{name} ({model})")
            };
            if !discovered_disks
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&display))
            {
                discovered_disks.push(display.clone());
            }
            if let Ok(ms) = row[12].parse()
                && let Some(prev) = self.disks.insert(name.into(), ms)
                && disk_matches_pref(name, &display, &cfg.general.hard_disk_name)
            {
                snap.hdd_usage = snap.hdd_usage.max(percentage(
                    ms.saturating_sub(prev),
                    elapsed.mul_add(1000., 0.) as u64,
                ));
            }
        }

        // Hardware temperature sensors (gated by `cfg.hardware_items()`).
        let hw_mask = cfg.hardware_items();
        let mut cpu_sensors = vec![AVERAGE_TEMPERATURE_LABEL.to_string()];
        let mut sensor_backend = "Disabled".to_string();

        if hw_mask.0 != 0 {
            let refresh_sensors = self
                .cached_sensors
                .as_ref()
                .is_none_or(|(at, _, _, _)| at.elapsed().as_secs() >= 2);
            if refresh_sensors {
                let sysfs = scan_linux_sysfs_sensors(
                    Path::new("/sys/class/hwmon"),
                    Path::new("/sys/class/thermal"),
                );
                let (nvml_temp, nvml_util) = if hw_mask.is_enabled(HardwareItems::GPU) {
                    if self.nvml.is_none() {
                        self.nvml = Some(LinuxNvmlClient::try_load());
                    }
                    self.nvml
                        .as_ref()
                        .and_then(|opt| opt.as_ref())
                        .map(|client| client.query())
                        .unwrap_or((None, None))
                } else {
                    (None, None)
                };
                self.cached_sensors = Some((now, sysfs, nvml_temp, nvml_util));
            }

            if let Some((_, ref sysfs, nvml_temp, nvml_util)) = self.cached_sensors {
                let mut src_parts = sysfs.sources_seen.clone();
                if (nvml_temp.is_some() || nvml_util.is_some())
                    && !src_parts.iter().any(|s| s.eq_ignore_ascii_case("nvml"))
                {
                    src_parts.push("NVML".to_string());
                }
                sensor_backend = if src_parts.is_empty() {
                    "sysfs (no sensors found)".to_string()
                } else {
                    format!("Linux {}", src_parts.join(", "))
                };

                cpu_sensors = build_cpu_sensor_list(&sysfs.cpu_temps);

                if hw_mask.is_enabled(HardwareItems::CPU) {
                    snap.cpu_temperature =
                        select_cpu_temperature(&sysfs.cpu_temps, &cfg.general.cpu_core_name)
                            .unwrap_or(-1.0);
                }
                if hw_mask.is_enabled(HardwareItems::GPU) {
                    snap.gpu_temperature = nvml_temp
                        .or_else(|| {
                            sysfs
                                .gpu_temps
                                .first()
                                .map(|(_, t)| *t)
                                .filter(|t| is_valid_temp_c(*t))
                        })
                        .unwrap_or(-1.0);
                    snap.gpu_usage = nvml_util.or(sysfs.gpu_usage).unwrap_or(-1);
                }
                if hw_mask.is_enabled(HardwareItems::HDD) {
                    let hdd_entries: &[DiskTempEntry] = &sysfs.hdd_temps;
                    snap.hdd_temperature =
                        select_hdd_temperature(hdd_entries, &cfg.general.hard_disk_name)
                            .unwrap_or(-1.0);
                    for d in hdd_entries {
                        if !discovered_disks
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(&d.display_name))
                        {
                            discovered_disks.push(d.display_name.clone());
                        }
                    }
                }
                if hw_mask.is_enabled(HardwareItems::MAINBOARD) {
                    snap.main_board_temperature = sysfs
                        .mbd_temps
                        .first()
                        .map(|(_, t)| *t)
                        .filter(|t| is_valid_temp_c(*t))
                        .unwrap_or(-1.0);
                }
            }
        }

        let refresh_drives = self
            .cached_drives
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed().as_secs() >= 10);
        if refresh_drives {
            let drives = Command::new("df")
                .args(["-B1", "-T", "-l", "--output=source,fstype,size,used,avail,target"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_linux_df_output(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default();
            self.cached_drives = Some((now, drives));
        }
        snap.drives = self
            .cached_drives
            .as_ref()
            .map(|(_, d)| d.clone())
            .unwrap_or_default();

        snap.cpu_freq_ghz = sample_linux_cpu_freq_ghz();
        Sample {
            snapshot: snap,
            up,
            down,
            cpu_sensors,
            disks: discovered_disks,
            sensor_backend,
        }
    }
}

#[test]
fn resets() {
    assert_eq!(delta(Some((120, 17)), (1, 18)), (0, 0));
    assert_eq!(delta(None, (100, 200)), (0, 0));
    assert_eq!(counters("cpu 1 2 3 4 5 6 7 8 1 2"), (36, 9));
}

#[test]
fn live_sample() {
    let mut s = Sampler::default();
    let cfg = AppConfig::default();
    let first = s.poll(&cfg);
    assert_eq!(first.up, 0);
    assert!(first.snapshot.total_memory_kb > 0);
    assert!(!first.cpu_sensors.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(100));
    let v = s.poll(&cfg);
    assert!((0..=100).contains(&v.snapshot.cpu_usage));
    assert!(!v.snapshot.adapters.is_empty());
}

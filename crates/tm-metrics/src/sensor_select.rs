//! Cross-platform hardware temperature sensor selection, normalization, and Linux sysfs parsing.
//!
//! Kept OS-agnostic so both Windows and Linux sensor-selection policies and sysfs `/sys/class/hwmon`
//! + `/sys/class/thermal` parsers are covered by unit tests on every build host.

use std::cmp::Ordering;
use std::fs;
use std::path::Path;

/// Canonical label matching original TrafficMonitor's `IDS_AVREAGE_TEMPERATURE` (`"Average Temperature"`).
pub const AVERAGE_TEMPERATURE_LABEL: &str = "Average Temperature";

/// Returns true if `c` is a plausible hardware temperature in °C.
#[inline]
pub fn is_valid_temp_c(c: f32) -> bool {
    c.is_finite() && c > 0.0 && c <= 150.0
}

/// Returns true for Intel "Distance to TjMax" headroom sensors (e.g. `100 - temp`),
/// which should not pollute average CPU temperature calculations or default dropdown picks.
pub fn is_distance_to_tjmax(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("distance to tjmax") || lower.contains("tjmax")
}

/// Natural sort key that keeps summary sensors (`Core Average`, `Core Max`, `CPU Package`,
/// `Package id 0`, `Tdie`, `Tctl`) at the top and orders numbered cores (`#1`, `#2`, ..., `#14`)
/// numerically instead of lexicographically (`#1`, `#10`, `#11`, `#2`).
fn cpu_sensor_sort_rank(name: &str) -> (u8, Vec<SortAtom>) {
    let lower = name.to_ascii_lowercase();
    let tier = if lower == "core average" {
        0
    } else if lower == "cpu package" || lower == "package id 0" || lower == "tdie" {
        1
    } else if lower == "core max" || lower == "tctl" || lower == "tctl/tdie" {
        2
    } else if lower.starts_with("package") || lower.starts_with("tccd") || lower.contains("ccd") {
        3
    } else if lower.contains("core") {
        4
    } else {
        5
    };
    (tier, natural_atoms(&lower))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SortAtom {
    Text(String),
    Num(u64),
}

impl Ord for SortAtom {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (SortAtom::Num(a), SortAtom::Num(b)) => a.cmp(b),
            (SortAtom::Text(a), SortAtom::Text(b)) => a.cmp(b),
            (SortAtom::Text(_), SortAtom::Num(_)) => Ordering::Less,
            (SortAtom::Num(_), SortAtom::Text(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for SortAtom {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn natural_atoms(s: &str) -> Vec<SortAtom> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_num = false;
    for ch in s.chars() {
        let digit = ch.is_ascii_digit();
        if !buf.is_empty() && digit != in_num {
            if in_num {
                out.push(SortAtom::Num(buf.parse::<u64>().unwrap_or(0)));
            } else {
                out.push(SortAtom::Text(std::mem::take(&mut buf)));
            }
            buf.clear();
        }
        in_num = digit;
        buf.push(ch);
    }
    if !buf.is_empty() {
        if in_num {
            out.push(SortAtom::Num(buf.parse::<u64>().unwrap_or(0)));
        } else {
            out.push(SortAtom::Text(buf));
        }
    }
    out
}

/// Builds the ordered dropdown choices for **Select CPU Temperature Sensor** (`cpu_core_name`),
/// always beginning with `"Average Temperature"` (matching original TrafficMonitor).
pub fn build_cpu_sensor_list(all_cpu_temps: &[(String, f32)]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (name, val) in all_cpu_temps {
        let trimmed = name.trim();
        if trimmed.is_empty() || !is_valid_temp_c(*val) || is_distance_to_tjmax(trimmed) {
            continue;
        }
        if trimmed.eq_ignore_ascii_case(AVERAGE_TEMPERATURE_LABEL) {
            continue;
        }
        if !names.iter().any(|n| n.eq_ignore_ascii_case(trimmed)) {
            names.push(trimmed.to_string());
        }
    }
    names.sort_by(|a, b| cpu_sensor_sort_rank(a).cmp(&cpu_sensor_sort_rank(b)));
    let mut out = Vec::with_capacity(names.len() + 1);
    out.push(AVERAGE_TEMPERATURE_LABEL.to_string());
    out.extend(names);
    out
}

/// Computes the average CPU temperature across real CPU temperature sensors.
/// Excludes `"Distance to TjMax"` headroom sensors, and prefers averaging individual core sensors
/// (or using `"Core Average"` if present) over double-counting summary rows.
pub fn average_cpu_temperature(all_cpu_temps: &[(String, f32)]) -> Option<f32> {
    let valid: Vec<(&str, f32)> = all_cpu_temps
        .iter()
        .filter_map(|(n, v)| {
            let t = n.trim();
            if !t.is_empty() && is_valid_temp_c(*v) && !is_distance_to_tjmax(t) {
                Some((t, *v))
            } else {
                None
            }
        })
        .collect();
    if valid.is_empty() {
        return None;
    }

    // If individual core sensors exist (e.g. "CPU Core #1..#14" or "Core 0..N"), average those.
    let cores: Vec<f32> = valid
        .iter()
        .filter(|(n, _)| {
            let l = n.to_ascii_lowercase();
            (l.starts_with("cpu core #") || l.starts_with("core "))
                && !l.contains("average")
                && !l.contains("max")
        })
        .map(|(_, v)| *v)
        .collect();
    if !cores.is_empty() {
        let sum: f32 = cores.iter().copied().sum();
        return Some(sum / cores.len() as f32);
    }

    if let Some((_, v)) = valid
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("core average"))
    {
        return Some(*v);
    }

    let sum: f32 = valid.iter().map(|(_, v)| *v).sum();
    Some(sum / valid.len() as f32)
}

/// Resolves the active CPU temperature given discovered per-sensor readings and the user's
/// `general.cpu_core_name` setting (matching original `TrafficMonitorDlg.cpp`).
pub fn select_cpu_temperature(all_cpu_temps: &[(String, f32)], preferred: &str) -> Option<f32> {
    let pref = preferred.trim();
    if all_cpu_temps.is_empty() {
        return None;
    }
    if pref.is_empty()
        || pref.eq_ignore_ascii_case(AVERAGE_TEMPERATURE_LABEL)
        || pref.eq_ignore_ascii_case("average")
        || pref == "平均温度"
    {
        return average_cpu_temperature(all_cpu_temps);
    }

    // 1. Exact case-insensitive match (works for "Core Average", "CPU Package", "CPU Core #3", "Package id 0", "Tdie", etc.).
    if let Some((_, v)) = all_cpu_temps
        .iter()
        .find(|(n, v)| n.trim().eq_ignore_ascii_case(pref) && is_valid_temp_c(*v))
    {
        return Some(*v);
    }

    // 2. If config has default "Core Average" (from Windows TrafficMonitor) on a Linux/AMD system
    //    where the sensors are named "Package id 0" / "Core 0..N" / "Tdie" / "Tctl", compute average cleanly.
    if pref.eq_ignore_ascii_case("core average") {
        return average_cpu_temperature(all_cpu_temps);
    }

    // 3. Substring match fallback (e.g. "Package" -> "CPU Package" or "Package id 0").
    let pref_lower = pref.to_ascii_lowercase();
    if let Some((_, v)) = all_cpu_temps.iter().find(|(n, v)| {
        !is_distance_to_tjmax(n)
            && n.to_ascii_lowercase().contains(&pref_lower)
            && is_valid_temp_c(*v)
    }) {
        return Some(*v);
    }

    // 4. Final fallback: preferred canonical sensor or average (matches original TrafficMonitor's fallback).
    for canonical in ["Core Average", "CPU Package", "Package id 0", "Tdie", "Tctl"] {
        if let Some((_, v)) = all_cpu_temps
            .iter()
            .find(|(n, v)| n.trim().eq_ignore_ascii_case(canonical) && is_valid_temp_c(*v))
        {
            return Some(*v);
        }
    }
    average_cpu_temperature(all_cpu_temps)
}

/// Extracts a leading Windows physical disk index from strings like `"0 C: D:"`, `"PhysicalDrive0"`,
/// or `"0: NVMe Micron"`.
pub fn extract_physical_disk_index(name: &str) -> Option<u32> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix(r"\\.\physicaldrive") {
        return rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .ok();
    }
    if let Some(rest) = lower.strip_prefix("physicaldrive") {
        return rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .ok();
    }
    let first_token = trimmed.split([' ', ':', '#']).next()?;
    if !first_token.is_empty() && first_token.chars().all(|c| c.is_ascii_digit()) {
        return first_token.parse().ok();
    }
    None
}

/// A discovered storage drive entry linking optional physical disk index (`0`, `1`, ...),
/// OS block device (`nvme0n1`, `sda`), friendly model name, and latest temperature (°C).
#[derive(Clone, Debug, PartialEq)]
pub struct DiskTempEntry {
    pub index: Option<u32>,
    pub device_name: String,
    pub display_name: String,
    pub temp_c: f32,
}

/// Resolves the active HDD/NVMe temperature for `preferred_disk` (`general.hard_disk_name`).
///
/// - When `preferred_disk` is empty, `"_Total"`, or `"All"`, returns the hottest valid drive temperature.
/// - Otherwise matches by exact name, block device name (`nvme0n1`), Windows physical drive index
///   (`"0 C: D:"` <-> drive `0`), or case-insensitive substring (`"Micron"` <-> `"NVMe Micron MTFDKCD512TFK"`).
pub fn select_hdd_temperature(entries: &[DiskTempEntry], preferred_disk: &str) -> Option<f32> {
    let valid: Vec<&DiskTempEntry> = entries
        .iter()
        .filter(|e| is_valid_temp_c(e.temp_c))
        .collect();
    if valid.is_empty() {
        return None;
    }

    let pref = preferred_disk.trim();
    if pref.is_empty()
        || pref.eq_ignore_ascii_case("_total")
        || pref.eq_ignore_ascii_case("all")
        || pref.eq_ignore_ascii_case("all disks")
    {
        return valid
            .iter()
            .map(|e| e.temp_c)
            .fold(None, |acc, t| Some(acc.map_or(t, |p: f32| p.max(t))));
    }

    // 1. Exact match on display_name or device_name
    if let Some(hit) = valid.iter().find(|e| {
        e.display_name.eq_ignore_ascii_case(pref) || e.device_name.eq_ignore_ascii_case(pref)
    }) {
        return Some(hit.temp_c);
    }

    // 2. Match by Windows physical drive index (e.g. PDH "0 C: D:" <-> PhysicalDrive0 / MSFT DeviceId 0)
    if let Some(want_idx) = extract_physical_disk_index(pref) {
        if let Some(hit) = valid.iter().find(|e| e.index == Some(want_idx)) {
            return Some(hit.temp_c);
        }
        // If only 1 drive exists or index maps directly into position when indices aren't known
        if let Some(hit) = valid.get(want_idx as usize) {
            return Some(hit.temp_c);
        }
    }

    // 3. Substring match in either direction (e.g. "nvme0n1 (Micron)" vs "nvme0n1")
    let pref_lower = pref.to_ascii_lowercase();
    if let Some(hit) = valid.iter().find(|e| {
        let dl = e.display_name.to_ascii_lowercase();
        let devl = e.device_name.to_ascii_lowercase();
        dl.contains(&pref_lower)
            || (!devl.is_empty() && (devl.contains(&pref_lower) || pref_lower.contains(&devl)))
            || (!dl.is_empty() && pref_lower.contains(&dl))
    }) {
        return Some(hit.temp_c);
    }

    // 4. Fallback to first valid drive (matches original TrafficMonitorDlg.cpp).
    Some(valid[0].temp_c)
}

/// Selects HDD usage from a named map (e.g. LibreHardwareMonitor `AllHDDUsage` fallback) when PDH fails.
pub fn select_hdd_usage(entries: &[(String, f32)], preferred_disk: &str) -> Option<i32> {
    let valid: Vec<(&str, f32)> = entries
        .iter()
        .filter_map(|(n, v)| {
            if v.is_finite() && *v >= 0.0 && *v <= 100.0 {
                Some((n.trim(), *v))
            } else {
                None
            }
        })
        .collect();
    if valid.is_empty() {
        return None;
    }
    let pref = preferred_disk.trim();
    if pref.is_empty() || pref.eq_ignore_ascii_case("_total") {
        let max_u = valid.iter().map(|(_, v)| *v).fold(0.0_f32, f32::max);
        return Some((max_u.round() as i32).clamp(0, 100));
    }
    if let Some((_, v)) = valid.iter().find(|(n, _)| n.eq_ignore_ascii_case(pref)) {
        return Some((v.round() as i32).clamp(0, 100));
    }
    let pref_lower = pref.to_ascii_lowercase();
    if let Some((_, v)) = valid.iter().find(|(n, _)| {
        let nl = n.to_ascii_lowercase();
        nl.contains(&pref_lower) || pref_lower.contains(&nl)
    }) {
        return Some((v.round() as i32).clamp(0, 100));
    }
    if let Some(idx) = extract_physical_disk_index(pref)
        && let Some((_, v)) = valid.get(idx as usize)
    {
        return Some((v.round() as i32).clamp(0, 100));
    }
    Some((valid[0].1.round() as i32).clamp(0, 100))
}

/// Builds a unified, deduplicated dropdown list of disk targets combining PDH disk instances
/// (e.g. `"_Total"`, `"0 C: D:"`) and storage drive names (e.g. `"NVMe Micron MTFDKCD512TFK"`).
pub fn build_disk_dropdown_list(
    pdh_disks: &[String],
    storage_disks: &[DiskTempEntry],
    current_pref: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |s: &str| {
        let t = s.trim();
        if !t.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    };

    if pdh_disks.iter().any(|d| d.eq_ignore_ascii_case("_Total")) || pdh_disks.is_empty() {
        push_unique("_Total");
    }
    for d in pdh_disks {
        if d.eq_ignore_ascii_case("_Total") {
            continue;
        }
        push_unique(d);
    }
    for d in storage_disks {
        push_unique(&d.display_name);
    }
    if !current_pref.trim().is_empty() {
        push_unique(current_pref);
    }
    out
}

// ============================================================================
// Cross-Platform Linux Sysfs (`hwmon` + `thermal_zone`) Scanner
// ============================================================================

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinuxSysfsSensors {
    pub cpu_temps: Vec<(String, f32)>,
    pub gpu_temps: Vec<(String, f32)>,
    pub hdd_temps: Vec<DiskTempEntry>,
    pub mbd_temps: Vec<(String, f32)>,
    pub gpu_usage: Option<i32>,
    pub sources_seen: Vec<String>,
}

fn read_trimmed(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_millicelsius(path: &Path) -> Option<f32> {
    let raw: i64 = read_trimmed(path)?.parse().ok()?;
    if !(1000..=150_000).contains(&raw) {
        return None;
    }
    Some(raw as f32 / 1000.0)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum HwmonClass {
    Cpu,
    Gpu,
    Storage,
    Motherboard,
    MixedEc,
    Ignore,
}

fn classify_hwmon_driver(driver: &str) -> HwmonClass {
    let d = driver.trim().to_ascii_lowercase();
    if d.is_empty() {
        return HwmonClass::Ignore;
    }
    // Exclude Wi-Fi cards, power supplies, batteries, USB-C PD, and HID devices.
    if d.starts_with("iwlwifi")
        || d.starts_with("mt79")
        || d.starts_with("ath")
        || d.starts_with("rtw")
        || d.starts_with("bat")
        || d.starts_with("ac")
        || d.contains("battery")
        || d.contains("power_supply")
        || d.contains("ucsi")
        || d.starts_with("hid-")
        || d.starts_with("corsairpsu")
    {
        return HwmonClass::Ignore;
    }

    match d.as_str() {
        "coretemp" | "k10temp" | "k8temp" | "zenpower" | "zenpower3" | "fam15h_power"
        | "cpu_thermal" | "x86_pkg_temp" | "soc_thermal" | "bcm2835_thermal"
        | "armada_thermal" | "scpi_sensors" | "exynos_therm" | "rk_thermal" => HwmonClass::Cpu,

        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" | "panfrost" | "lima" | "mali"
        | "tegra_soctherm" => HwmonClass::Gpu,

        "nvme" | "drivetemp" => HwmonClass::Storage,

        "thinkpad" | "dell_smm" | "hp_wmi" | "asus_ec_sensors" | "asus-ec-sensors"
        | "gigabyte_wmi" | "msi_ec" | "cros_ec" | "applesmc" | "apple_smc" => HwmonClass::MixedEc,

        _ if d.starts_with("nct6")
            || d.starts_with("it8")
            || d.starts_with("f718")
            || d.starts_with("w836")
            || d.starts_with("w837")
            || d.starts_with("lm7")
            || d.starts_with("lm8")
            || d.starts_with("lm9")
            || d.starts_with("jc42")
            || d.starts_with("pch_")
            || d.starts_with("acpitz")
            || d.starts_with("int340")
            || d.starts_with("gigabyte_")
            || d.starts_with("asusec")
            || d.starts_with("spd5118") =>
        {
            HwmonClass::Motherboard
        }
        _ => HwmonClass::Ignore,
    }
}

fn push_unique_source(sources: &mut Vec<String>, name: &str) {
    if !name.is_empty() && !sources.iter().any(|s| s.eq_ignore_ascii_case(name)) {
        sources.push(name.to_string());
    }
}

fn push_named_temp(target: &mut Vec<(String, f32)>, label: String, temp_c: f32) {
    if !is_valid_temp_c(temp_c) {
        return;
    }
    let base = label.trim();
    if base.is_empty() {
        return;
    }
    if !target.iter().any(|(k, _)| k.eq_ignore_ascii_case(base)) {
        target.push((base.to_string(), temp_c));
        return;
    }
    for n in 2..=32 {
        let candidate = format!("{base} #{n}");
        if !target.iter().any(|(k, _)| k.eq_ignore_ascii_case(&candidate)) {
            target.push((candidate, temp_c));
            return;
        }
    }
}

fn discover_hwmon_storage_identity(hwmon_dir: &Path, driver: &str) -> (String, String) {
    let dev_dir = hwmon_dir.join("device");
    let model = read_trimmed(&dev_dir.join("model")).unwrap_or_default();
    let mut block_name = String::new();

    // NVMe hwmon points at /sys/class/nvme/nvme0; child entries include nvme0n1.
    if let Ok(rd) = fs::read_dir(&dev_dir) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for n in &names {
            if n.starts_with("nvme") && n.contains('n') {
                block_name = n.clone();
                break;
            }
        }
        // drivetemp points at SCSI device; block/<sdX> lives under device/block/.
        if block_name.is_empty()
            && let Ok(blk) = fs::read_dir(dev_dir.join("block"))
        {
            let mut bnames: Vec<String> = blk
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            bnames.sort();
            if let Some(first) = bnames.into_iter().next() {
                block_name = first;
            }
        }
    }

    let display = match (block_name.is_empty(), model.is_empty()) {
        (false, false) => format!("{block_name} ({model})"),
        (false, true) => block_name.clone(),
        (true, false) => model,
        (true, true) => driver.to_string(),
    };
    (block_name, display)
}

/// Scans a Linux `hwmon` root (typically `/sys/class/hwmon`) and optional `thermal` root
/// (typically `/sys/class/thermal`) into structured CPU/GPU/HDD/Mainboard readings.
pub fn scan_linux_sysfs_sensors(hwmon_root: &Path, thermal_root: &Path) -> LinuxSysfsSensors {
    let mut out = LinuxSysfsSensors::default();

    let mut hwmon_dirs: Vec<_> = fs::read_dir(hwmon_root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    hwmon_dirs.sort();

    for dir in hwmon_dirs {
        let Some(driver) = read_trimmed(&dir.join("name")) else {
            continue;
        };
        let class = classify_hwmon_driver(&driver);
        if class == HwmonClass::Ignore {
            continue;
        }

        // Collect all temp<N>_input files inside this hwmon chip sorted by N.
        let mut temp_channels: Vec<(u32, String, f32)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten() {
                let fname = ent.file_name();
                let Some(s) = fname.to_str() else {
                    continue;
                };
                let Some(rest) = s.strip_prefix("temp").and_then(|x| x.strip_suffix("_input"))
                else {
                    continue;
                };
                let Ok(idx) = rest.parse::<u32>() else {
                    continue;
                };
                let Some(temp_c) = read_millicelsius(&ent.path()) else {
                    continue;
                };
                let label = read_trimmed(&dir.join(format!("temp{idx}_label")))
                    .unwrap_or_else(|| format!("{driver} temp{idx}"));
                temp_channels.push((idx, label, temp_c));
            }
        }
        temp_channels.sort_by_key(|(idx, _, _)| *idx);

        if class == HwmonClass::Gpu
            && let Some(busy) = read_trimmed(&dir.join("device/gpu_busy_percent"))
                .and_then(|s| s.parse::<i32>().ok())
        {
            let clamped = busy.clamp(0, 100);
            out.gpu_usage = Some(out.gpu_usage.map_or(clamped, |p| p.max(clamped)));
        }

        if temp_channels.is_empty() {
            continue;
        }
        push_unique_source(&mut out.sources_seen, &driver);

        match class {
            HwmonClass::Cpu => {
                for (_, label, temp_c) in temp_channels {
                    push_named_temp(&mut out.cpu_temps, label, temp_c);
                }
            }
            HwmonClass::Gpu => {
                // Prefer edge / junction / core first so primary GPU temperature is clean.
                temp_channels.sort_by_key(|(idx, label, _)| {
                    let l = label.to_ascii_lowercase();
                    let prio = if l.contains("edge") || l.contains("core") {
                        0u8
                    } else if l.contains("junction") || l.contains("hotspot") {
                        1
                    } else {
                        2
                    };
                    (prio, *idx)
                });
                for (_, label, temp_c) in temp_channels {
                    push_named_temp(&mut out.gpu_temps, format!("{driver} · {label}"), temp_c);
                }
            }
            HwmonClass::Storage => {
                let (block_name, display_name) = discover_hwmon_storage_identity(&dir, &driver);
                // Prefer "Composite" (NVMe standard primary sensor) or temp1.
                let primary_temp = temp_channels
                    .iter()
                    .find(|(_, l, _)| l.eq_ignore_ascii_case("composite"))
                    .or_else(|| temp_channels.first())
                    .map(|(_, _, t)| *t);
                if let Some(temp_c) = primary_temp {
                    out.hdd_temps.push(DiskTempEntry {
                        index: None,
                        device_name: block_name,
                        display_name,
                        temp_c,
                    });
                }
            }
            HwmonClass::Motherboard => {
                for (_, label, temp_c) in temp_channels {
                    let l = label.to_ascii_lowercase();
                    // Some SuperIO chips expose a CPU socket temperature labeled "CPUTIN" / "CPU"
                    if l.contains("cputin") || l == "cpu" || l == "cpu temp" {
                        // Only use as CPU fallback if no dedicated CPU DTS chip exists later;
                        // also keep board sensors cleanly separated.
                        push_named_temp(&mut out.mbd_temps, format!("{driver} · {label}"), temp_c);
                    } else {
                        push_named_temp(&mut out.mbd_temps, format!("{driver} · {label}"), temp_c);
                    }
                }
            }
            HwmonClass::MixedEc => {
                for (_, label, temp_c) in temp_channels {
                    let l = label.to_ascii_lowercase();
                    if l.contains("gpu") {
                        push_named_temp(&mut out.gpu_temps, format!("{driver} · {label}"), temp_c);
                    } else if l.contains("cpu") || l.contains("pkg") || l.contains("core") {
                        push_named_temp(&mut out.cpu_temps, label, temp_c);
                    } else if l.contains("sodimm")
                        || l.contains("ambient")
                        || l.contains("motherboard")
                        || l.contains("board")
                        || l.contains("vrm")
                        || l.contains("chipset")
                        || l.contains("pch")
                        || l.contains("system")
                        || l.contains("t_sensor")
                    {
                        push_named_temp(&mut out.mbd_temps, format!("{driver} · {label}"), temp_c);
                    }
                }
            }
            HwmonClass::Ignore => {}
        }
    }

    // Fallback to /sys/class/thermal/thermal_zone* when hwmon lacked CPU or Motherboard sensors.
    if out.cpu_temps.is_empty() || out.mbd_temps.is_empty() {
        let mut zones: Vec<_> = fs::read_dir(thermal_root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("thermal_zone"))
            })
            .collect();
        zones.sort();

        for zone in zones {
            let Some(temp_c) = read_millicelsius(&zone.join("temp")) else {
                continue;
            };
            let ztype = read_trimmed(&zone.join("type")).unwrap_or_else(|| {
                zone.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("thermal")
                    .to_string()
            });
            let zl = ztype.to_ascii_lowercase();
            if zl.contains("iwlwifi") || zl.contains("wifi") || zl.contains("bat") {
                continue;
            }
            let is_cpu = zl.contains("x86_pkg_temp")
                || zl.contains("cpu")
                || zl.contains("tcpu")
                || zl.contains("soc-thermal")
                || zl.contains("core");
            if is_cpu && out.cpu_temps.is_empty() {
                push_unique_source(&mut out.sources_seen, "thermal_zone");
                push_named_temp(&mut out.cpu_temps, ztype, temp_c);
            } else if !is_cpu && out.mbd_temps.is_empty() && (zl.contains("acpitz") || zl.contains("pch") || zl.contains("board") || zl.contains("sys")) {
                push_unique_source(&mut out.sources_seen, "thermal_zone");
                push_named_temp(&mut out.mbd_temps, ztype, temp_c);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_sensor_list_filters_tjmax_and_sorts_naturally() {
        let raw = vec![
            ("CPU Core #10".into(), 44.0),
            ("CPU Core #2".into(), 46.0),
            ("CPU Core #1".into(), 43.0),
            ("CPU Core #1 Distance to TjMax".into(), 57.0),
            ("Core Average".into(), 44.5),
            ("CPU Package".into(), 49.0),
            ("Core Max".into(), 54.0),
        ];
        let list = build_cpu_sensor_list(&raw);
        assert_eq!(
            list,
            vec![
                "Average Temperature",
                "Core Average",
                "CPU Package",
                "Core Max",
                "CPU Core #1",
                "CPU Core #2",
                "CPU Core #10",
            ]
        );
    }

    #[test]
    fn cpu_temperature_selection_handles_average_exact_and_fallback() {
        let raw = vec![
            ("Core Max".into(), 54.0),
            ("Core Average".into(), 44.8),
            ("CPU Core #1".into(), 42.0),
            ("CPU Core #2".into(), 46.0),
            ("CPU Package".into(), 49.0),
            ("CPU Core #1 Distance to TjMax".into(), 58.0),
        ];
        // "Average Temperature" averages individual cores (42 + 46) / 2 = 44.0, ignoring TjMax (58.0)!
        let avg = select_cpu_temperature(&raw, AVERAGE_TEMPERATURE_LABEL).unwrap();
        assert!((avg - 44.0).abs() < 0.01, "avg={avg}");

        // Exact selection works for Core Average, CPU Package, Core Max, and individual cores.
        assert!((select_cpu_temperature(&raw, "Core Average").unwrap() - 44.8).abs() < 0.01);
        assert!((select_cpu_temperature(&raw, "CPU Package").unwrap() - 49.0).abs() < 0.01);
        assert!((select_cpu_temperature(&raw, "CPU Core #2").unwrap() - 46.0).abs() < 0.01);

        // Windows default "Core Average" works cleanly on Linux sensors too.
        let linux_raw = vec![
            ("Package id 0".into(), 51.0),
            ("Core 0".into(), 48.0),
            ("Core 1".into(), 50.0),
        ];
        let lin_avg = select_cpu_temperature(&linux_raw, "Core Average").unwrap();
        assert!((lin_avg - 49.0).abs() < 0.01, "lin_avg={lin_avg}");
        assert!((select_cpu_temperature(&linux_raw, "Package id 0").unwrap() - 51.0).abs() < 0.01);
    }

    #[test]
    fn hdd_temperature_selection_matches_pdh_index_model_and_nvme() {
        let disks = vec![
            DiskTempEntry {
                index: Some(0),
                device_name: "PhysicalDrive0".into(),
                display_name: "NVMe Micron MTFDKCD512TFK".into(),
                temp_c: 58.0,
            },
            DiskTempEntry {
                index: Some(1),
                device_name: "PhysicalDrive1".into(),
                display_name: "Samsung SSD 980 PRO".into(),
                temp_c: 42.0,
            },
        ];
        assert_eq!(select_hdd_temperature(&disks, "_Total"), Some(58.0));
        assert_eq!(select_hdd_temperature(&disks, "0 C: D:"), Some(58.0));
        assert_eq!(select_hdd_temperature(&disks, "1 E:"), Some(42.0));
        assert_eq!(select_hdd_temperature(&disks, "Samsung SSD 980 PRO"), Some(42.0));
        assert_eq!(select_hdd_temperature(&disks, "Micron"), Some(58.0));
    }

    #[test]
    fn linux_sysfs_scanner_parses_multichip_hwmon_and_thermal_fallback() {
        let root = std::env::temp_dir().join(format!(
            "tm_linux_sysfs_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let hwmon = root.join("hwmon");
        let thermal = root.join("thermal");

        // hwmon0: Intel coretemp (Package id 0 + Core 0 + Core 1)
        let h0 = hwmon.join("hwmon0");
        fs::create_dir_all(&h0).unwrap();
        fs::write(h0.join("name"), "coretemp\n").unwrap();
        fs::write(h0.join("temp1_label"), "Package id 0\n").unwrap();
        fs::write(h0.join("temp1_input"), "52000\n").unwrap();
        fs::write(h0.join("temp2_label"), "Core 0\n").unwrap();
        fs::write(h0.join("temp2_input"), "48000\n").unwrap();
        fs::write(h0.join("temp3_label"), "Core 1\n").unwrap();
        fs::write(h0.join("temp3_input"), "50000\n").unwrap();

        // hwmon1: amdgpu (edge + junction + gpu_busy_percent)
        let h1 = hwmon.join("hwmon1");
        fs::create_dir_all(h1.join("device")).unwrap();
        fs::write(h1.join("name"), "amdgpu\n").unwrap();
        fs::write(h1.join("temp1_label"), "edge\n").unwrap();
        fs::write(h1.join("temp1_input"), "47000\n").unwrap();
        fs::write(h1.join("temp2_label"), "junction\n").unwrap();
        fs::write(h1.join("temp2_input"), "55000\n").unwrap();
        fs::write(h1.join("device/gpu_busy_percent"), "36\n").unwrap();

        // hwmon2: nvme with model + nvme0n1 namespace dir
        let h2 = hwmon.join("hwmon2");
        fs::create_dir_all(h2.join("device/nvme0n1")).unwrap();
        fs::write(h2.join("name"), "nvme\n").unwrap();
        fs::write(h2.join("device/model"), "Micron MTFDKCD512TFK\n").unwrap();
        fs::write(h2.join("temp1_label"), "Composite\n").unwrap();
        fs::write(h2.join("temp1_input"), "43000\n").unwrap();

        // hwmon3: nct6775 motherboard chip
        let h3 = hwmon.join("hwmon3");
        fs::create_dir_all(&h3).unwrap();
        fs::write(h3.join("name"), "nct6775\n").unwrap();
        fs::write(h3.join("temp1_label"), "SYSTIN\n").unwrap();
        fs::write(h3.join("temp1_input"), "35000\n").unwrap();

        // hwmon4: iwlwifi (must be ignored!)
        let h4 = hwmon.join("hwmon4");
        fs::create_dir_all(&h4).unwrap();
        fs::write(h4.join("name"), "iwlwifi_1\n").unwrap();
        fs::write(h4.join("temp1_input"), "61000\n").unwrap();

        let scanned = scan_linux_sysfs_sensors(&hwmon, &thermal);
        assert_eq!(scanned.cpu_temps.len(), 3);
        assert!((select_cpu_temperature(&scanned.cpu_temps, "Package id 0").unwrap() - 52.0).abs() < 0.01);
        assert!((select_cpu_temperature(&scanned.cpu_temps, AVERAGE_TEMPERATURE_LABEL).unwrap() - 49.0).abs() < 0.01);
        assert_eq!(scanned.gpu_usage, Some(36));
        assert!((scanned.gpu_temps[0].1 - 47.0).abs() < 0.01);
        assert_eq!(scanned.hdd_temps.len(), 1);
        assert_eq!(scanned.hdd_temps[0].device_name, "nvme0n1");
        assert!(scanned.hdd_temps[0].display_name.contains("Micron"));
        assert!((select_hdd_temperature(&scanned.hdd_temps, "nvme0n1").unwrap() - 43.0).abs() < 0.01);
        assert_eq!(scanned.mbd_temps.len(), 1);
        assert!((scanned.mbd_temps[0].1 - 35.0).abs() < 0.01);

        // Verify thermal_zone fallback when hwmon is empty
        let empty_hw = root.join("empty_hwmon");
        fs::create_dir_all(&empty_hw).unwrap();
        let tz0 = thermal.join("thermal_zone0");
        fs::create_dir_all(&tz0).unwrap();
        fs::write(tz0.join("type"), "x86_pkg_temp\n").unwrap();
        fs::write(tz0.join("temp"), "56000\n").unwrap();
        let tz1 = thermal.join("thermal_zone1");
        fs::create_dir_all(&tz1).unwrap();
        fs::write(tz1.join("type"), "acpitz\n").unwrap();
        fs::write(tz1.join("temp"), "31000\n").unwrap();

        let fallback = scan_linux_sysfs_sensors(&empty_hw, &thermal);
        assert_eq!(fallback.cpu_temps, vec![("x86_pkg_temp".to_string(), 56.0)]);
        assert_eq!(fallback.mbd_temps, vec![("acpitz".to_string(), 31.0)]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_linux_df_output_filters_real_mounts_and_computes_usage() {
        let sample = "\
Filesystem     Type     1B-blocks         Used        Avail Mounted on
/dev/nvme0n1p2 ext4  500000000000 300000000000 200000000000 /
tmpfs          tmpfs   8000000000    100000000   7900000000 /run
/dev/nvme0n1p1 vfat     536870912     33554432    503316480 /boot/efi
/dev/sda1      btrfs 1000000000000 450000000000 550000000000 /home
/dev/loop0     squashfs 100000000    100000000            0 /snap/core/1
";
        let drives = parse_linux_df_output(sample);
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[0].mount, "/");
        assert_eq!(drives[0].used_percent, 60);
        assert_eq!(drives[1].mount, "/home");
        assert_eq!(drives[1].used_percent, 45);
    }
}

/// Parses `df -B1 -T -l --output=source,fstype,size,used,avail,target` output into `DriveSpaceInfo`.
pub fn parse_linux_df_output(output: &str) -> Vec<tm_core::DriveSpaceInfo> {
    let mut out = Vec::new();
    let mut seen_mounts = Vec::new();
    for line in output.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let source = cols[0];
        let fstype = cols[1];
        let Ok(total) = cols[2].parse::<u64>() else { continue };
        let Ok(used) = cols[3].parse::<u64>() else { continue };
        let Ok(avail) = cols[4].parse::<u64>() else { continue };
        let mount = cols[5..].join(" ");
        if total == 0
            || source.starts_with("/dev/loop")
            || matches!(
                fstype,
                "tmpfs" | "devtmpfs" | "squashfs" | "overlay" | "proc" | "sysfs" | "efivarfs"
            )
            || mount.starts_with("/boot")
            || mount.starts_with("/snap")
            || mount.starts_with("/var/snap")
            || mount.starts_with("/run")
            || mount.starts_with("/sys")
            || mount.starts_with("/proc")
            || mount.starts_with("/dev")
        {
            continue;
        }
        if seen_mounts.iter().any(|m: &String| m == &mount) {
            continue;
        }
        seen_mounts.push(mount.clone());
        let pct = ((used as f64 * 100.0) / (total as f64))
            .round()
            .clamp(0.0, 100.0) as u8;
        out.push(tm_core::DriveSpaceInfo {
            mount,
            label: fstype.to_string(),
            used_bytes: used,
            total_bytes: total,
            free_bytes: avail,
            used_percent: pct,
        });
    }
    out.sort_by(|a, b| {
        if a.mount == "/" {
            std::cmp::Ordering::Less
        } else if b.mount == "/" {
            std::cmp::Ordering::Greater
        } else {
            a.mount.cmp(&b.mount)
        }
    });
    out
}

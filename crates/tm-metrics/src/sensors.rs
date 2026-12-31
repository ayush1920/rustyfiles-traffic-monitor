use crate::pdh::PdhQuery;
use crate::sensor_select::{
    DiskTempEntry, build_cpu_sensor_list, is_distance_to_tjmax, is_valid_temp_c,
    select_cpu_temperature, select_hdd_temperature, select_hdd_usage,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use tm_config::SensorBackend;
use tm_core::HardwareItems;
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR, StorageDeviceTemperatureProperty,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{
    FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    VirtualQuery,
};
use windows::Win32::System::Variant::{
    VARIANT, VT_BSTR, VT_I2, VT_I4, VT_R4, VT_R8, VT_UI2, VT_UI4, VariantClear,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WbemLocator,
};
use windows::core::{BSTR, PCSTR, PCWSTR, s};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SensorReadings {
    pub cpu_temperature: Option<f32>,
    pub gpu_temperature: Option<f32>,
    pub hdd_temperature: Option<f32>,
    pub main_board_temperature: Option<f32>,
    pub nvml_gpu_usage: Option<i32>,
    pub fallback_cpu_freq_ghz: Option<f32>,
    pub fallback_hdd_usage: Option<i32>,
    pub all_cpu_temps: Vec<(String, f32)>,
    pub all_hdd_temps: Vec<DiskTempEntry>,
    pub cpu_sensor_names: Vec<String>,
    pub backend_label: String,
}

/// Converts ACPI tenths-of-Kelvin reading to °C, returning `None` if out of plausible range.
#[inline]
pub fn tenths_kelvin_to_celsius(tenths_kelvin: u32) -> Option<f32> {
    if tenths_kelvin == 0 {
        return None;
    }
    let c = (tenths_kelvin as f32 / 10.0) - 273.15;
    if is_valid_temp_c(c) { Some(c) } else { None }
}

// ============================================================================
// Tier 1: Crash-Isolated LibreHardwareMonitor Out-of-Process Helper
// ============================================================================

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct LhmHelperSnapshot {
    backend: String,
    elevated: bool,
    cpu_freq_ghz: f32,
    cpu_usage: f32,
    gpu_usage: f32,
    cpu_temps: Vec<(String, f32)>,
    gpu_temps: Vec<(String, f32)>,
    hdd_temps: Vec<(String, f32)>,
    hdd_usage: Vec<(String, f32)>,
    mbd_temps: Vec<(String, f32)>,
    error: Option<String>,
}

struct JobGuard(HANDLE);
unsafe impl Send for JobGuard {}
impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn create_kill_on_close_job() -> Option<JobGuard> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_ok();
        if ok {
            Some(JobGuard(job))
        } else {
            let _ = CloseHandle(job);
            None
        }
    }
}

fn lhm_helper_search_dirs(
    exe_dir: Option<&Path>,
    appdata: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        dirs.push(dir.to_path_buf());
    }
    if let Some(appdata) = appdata
        && !appdata.is_empty()
    {
        dirs.push(PathBuf::from(appdata).join("rustyfiles-traffic-monitor"));
    }
    dirs
}

fn find_lhm_helper_and_dll() -> Option<(PathBuf, Option<PathBuf>)> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let appdata = std::env::var_os("APPDATA");
    let dirs = lhm_helper_search_dirs(exe_dir.as_deref(), appdata.as_deref());

    let helper = dirs
        .iter()
        .map(|d| d.join("tm-lhm-helper.exe"))
        .find(|p| p.is_file())?;

    let mut dll_dirs = dirs;
    if let Some(custom) = std::env::var_os("TRAFFICMONITOR_LHM_DIR")
        && !custom.is_empty()
    {
        dll_dirs.push(PathBuf::from(custom));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dll_dirs.push(PathBuf::from(appdata).join("TrafficMonitor"));
    }
    let dll_dir = dll_dirs
        .into_iter()
        .find(|d| d.join("LibreHardwareMonitorLib.dll").is_file());

    Some((helper, dll_dir))
}

struct LhmHelperWorker {
    latest: Arc<Mutex<Option<(Instant, LhmHelperSnapshot)>>>,
    want_mask: Arc<AtomicU32>,
    trigger_tx: mpsc::SyncSender<()>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    last_trigger: Instant,
    min_interval: Duration,
}

impl LhmHelperWorker {
    fn try_spawn(initial_mask: HardwareItems) -> Option<Self> {
        let (helper_path, dll_dir) = find_lhm_helper_and_dll()?;
        // Require LibreHardwareMonitorLib.dll to exist in one of the search locations so we don't spawn futilely.
        dll_dir.as_ref()?;

        let latest = Arc::new(Mutex::new(None));
        let want_mask = Arc::new(AtomicU32::new(initial_mask.0));
        let stop = Arc::new(AtomicBool::new(false));
        let (trigger_tx, trigger_rx) = mpsc::sync_channel::<()>(1);

        let latest_bg = Arc::clone(&latest);
        let mask_bg = Arc::clone(&want_mask);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("tm-lhm-bridge".to_string())
            .spawn(move || {
                lhm_worker_loop(helper_path, dll_dir, latest_bg, mask_bg, trigger_rx, stop_bg);
            })
            .ok()?;

        let _ = trigger_tx.try_send(());
        Some(Self {
            latest,
            want_mask,
            trigger_tx,
            stop,
            handle: Some(handle),
            last_trigger: Instant::now(),
            min_interval: Duration::from_millis(900),
        })
    }

    fn poll_nonblocking(&mut self, mask: HardwareItems) -> Option<LhmHelperSnapshot> {
        let prev = self.want_mask.swap(mask.0, Ordering::Relaxed);
        if prev != mask.0 || self.last_trigger.elapsed() >= self.min_interval {
            let _ = self.trigger_tx.try_send(());
            self.last_trigger = Instant::now();
        }
        let guard = self.latest.lock().ok()?;
        let (ts, snap) = guard.as_ref()?;
        if ts.elapsed() <= Duration::from_secs(15) {
            Some(snap.clone())
        } else {
            None
        }
    }
}

impl Drop for LhmHelperWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.trigger_tx.try_send(());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn_lhm_child(helper_path: &Path, dll_dir: Option<&Path>) -> Option<(Child, Option<JobGuard>)> {
    let mut cmd = Command::new(helper_path);
    if let Some(dir) = dll_dir {
        cmd.arg("--lhm-dir").arg(dir);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let child = cmd.spawn().ok()?;
    let job = create_kill_on_close_job();
    if let Some(ref j) = job {
        unsafe {
            let _ = AssignProcessToJobObject(j.0, HANDLE(child.as_raw_handle()));
        }
    }
    Some((child, job))
}

fn lhm_worker_loop(
    helper_path: PathBuf,
    dll_dir: Option<PathBuf>,
    latest: Arc<Mutex<Option<(Instant, LhmHelperSnapshot)>>>,
    want_mask: Arc<AtomicU32>,
    trigger_rx: mpsc::Receiver<()>,
    stop: Arc<AtomicBool>,
) {
    let mut child_state: Option<(Child, Option<JobGuard>, BufReader<std::process::ChildStdout>)> =
        None;
    let mut backoff_until: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        let mask = HardwareItems(want_mask.load(Ordering::Relaxed));
        if mask.0 == 0 {
            if let Some((mut ch, _job, _)) = child_state.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        } else if backoff_until.is_none_or(|t| Instant::now() >= t) {
            if child_state.is_none() {
                if let Some((mut ch, job)) = spawn_lhm_child(&helper_path, dll_dir.as_deref()) {
                    if let Some(stdout) = ch.stdout.take() {
                        child_state = Some((ch, job, BufReader::new(stdout)));
                    } else {
                        let _ = ch.kill();
                        let _ = ch.wait();
                        backoff_until = Some(Instant::now() + Duration::from_secs(10));
                    }
                } else {
                    backoff_until = Some(Instant::now() + Duration::from_secs(15));
                }
            }

            if let Some((ref mut ch, ref _job, ref mut reader)) = child_state {
                let req = format!(
                    "{{\"cpu\":{},\"gpu\":{},\"hdd\":{},\"mbd\":{}}}\n",
                    mask.is_enabled(HardwareItems::CPU),
                    mask.is_enabled(HardwareItems::GPU),
                    mask.is_enabled(HardwareItems::HDD),
                    mask.is_enabled(HardwareItems::MAINBOARD),
                );
                let write_ok = ch
                    .stdin
                    .as_mut()
                    .and_then(|s| s.write_all(req.as_bytes()).and_then(|_| s.flush()).ok())
                    .is_some();

                let mut line = String::new();
                let read_ok = write_ok && reader.read_line(&mut line).unwrap_or(0) > 0;
                if read_ok {
                    if let Ok(parsed) = serde_json::from_str::<LhmHelperSnapshot>(line.trim()) {
                        if parsed.error.is_none() {
                            if let Ok(mut g) = latest.lock() {
                                *g = Some((Instant::now(), parsed));
                            }
                        } else {
                            // Helper reported fatal error; back off before retrying.
                            if let Some((mut dead, _, _)) = child_state.take() {
                                let _ = dead.kill();
                                let _ = dead.wait();
                            }
                            backoff_until = Some(Instant::now() + Duration::from_secs(20));
                        }
                    }
                } else {
                    if let Some((mut dead, _, _)) = child_state.take() {
                        let _ = dead.kill();
                        let _ = dead.wait();
                    }
                    backoff_until = Some(Instant::now() + Duration::from_secs(10));
                }
            }
        }

        match trigger_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    if let Some((mut ch, _job, _)) = child_state.take() {
        if let Some(ref mut stdin) = ch.stdin {
            let _ = stdin.write_all(b"quit\n");
            let _ = stdin.flush();
        }
        let _ = ch.kill();
        let _ = ch.wait();
    }
}

// ============================================================================
// Tier 2A: Pure-Rust HWiNFO64 Shared Memory Reader (`Global\HWiNFO_SENS_SM2`)
// ============================================================================

const HWINFO_MAGIC: u32 = 0x5369_5748; // "HWiS"
const HWINFO_SENSOR_TYPE_TEMP: u32 = 1;

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct HwinfoHeader {
    signature: u32,
    version: u32,
    revision: u32,
    poll_time: i64,
    sensor_offset: u32,
    sensor_elem_size: u32,
    sensor_count: u32,
    reading_offset: u32,
    reading_elem_size: u32,
    reading_count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ExternalTelemetrySnapshot {
    pub source_name: String,
    pub cpu_temps: Vec<(String, f32)>,
    pub gpu_temps: Vec<(String, f32)>,
    pub hdd_temps: Vec<DiskTempEntry>,
    pub mbd_temps: Vec<(String, f32)>,
}

fn c_str_from_bytes(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).trim().to_string()
}

/// Parses an in-memory `HWiNFO_SENS_SM2` buffer safely (pure function, unit-testable).
pub fn parse_hwinfo_shared_mem(bytes: &[u8]) -> Option<ExternalTelemetrySnapshot> {
    if bytes.len() < std::mem::size_of::<HwinfoHeader>() {
        return None;
    }
    let hdr = unsafe { std::ptr::read_unaligned(bytes.as_ptr() as *const HwinfoHeader) };
    let sig = hdr.signature;
    if sig != HWINFO_MAGIC {
        return None;
    }

    let sensor_off = hdr.sensor_offset as usize;
    let sensor_sz = hdr.sensor_elem_size as usize;
    let sensor_cnt = (hdr.sensor_count as usize).min(256);
    let reading_off = hdr.reading_offset as usize;
    let reading_sz = hdr.reading_elem_size as usize;
    let reading_cnt = (hdr.reading_count as usize).min(4096);

    if sensor_sz < 264 || reading_sz < 288 {
        return None;
    }

    let mut sensor_names: Vec<String> = Vec::with_capacity(sensor_cnt);
    for i in 0..sensor_cnt {
        let base = sensor_off.checked_add(i.checked_mul(sensor_sz)?)?;
        if base.checked_add(264)? > bytes.len() {
            break;
        }
        let user = c_str_from_bytes(&bytes[base + 136..base + 264]);
        let orig = c_str_from_bytes(&bytes[base + 8..base + 136]);
        sensor_names.push(if !user.is_empty() { user } else { orig });
    }

    let mut out = ExternalTelemetrySnapshot {
        source_name: "HWiNFO64".to_string(),
        ..Default::default()
    };

    for i in 0..reading_cnt {
        let base = reading_off.checked_add(i.checked_mul(reading_sz)?)?;
        if base.checked_add(292)? > bytes.len() {
            break;
        }
        let rtype = u32::from_le_bytes(bytes[base..base + 4].try_into().ok()?);
        if rtype != HWINFO_SENSOR_TYPE_TEMP {
            continue;
        }
        let sensor_idx = u32::from_le_bytes(bytes[base + 4..base + 8].try_into().ok()?) as usize;
        let orig = c_str_from_bytes(&bytes[base + 12..base + 140]);
        let user = c_str_from_bytes(&bytes[base + 140..base + 268]);
        let label = if !user.is_empty() { user } else { orig };
        let val = f64::from_le_bytes(bytes[base + 284..base + 292].try_into().ok()?) as f32;
        if !is_valid_temp_c(val) || is_distance_to_tjmax(&label) {
            continue;
        }
        let sensor_name = sensor_names
            .get(sensor_idx)
            .map(String::as_str)
            .unwrap_or("");
        let sl = sensor_name.to_ascii_lowercase();
        let ll = label.to_ascii_lowercase();

        if sl.contains("cpu") || sl.contains("intel core") || sl.contains("amd ryzen") || sl.contains("dts") {
            out.cpu_temps.push((label, val));
        } else if sl.contains("gpu") || sl.contains("nvidia") || sl.contains("radeon") || sl.contains("geforce") || sl.contains("arc") {
            out.gpu_temps.push((format!("{sensor_name} · {label}"), val));
        } else if sl.contains("s.m.a.r.t.") || sl.contains("drive:") || sl.contains("nvme") || sl.contains("ssd") || sl.contains("hdd") {
            let clean_name = sensor_name
                .trim_start_matches("S.M.A.R.T.: ")
                .trim_start_matches("Drive: ")
                .trim()
                .to_string();
            if !out.hdd_temps.iter().any(|d| d.display_name.eq_ignore_ascii_case(&clean_name)) {
                out.hdd_temps.push(DiskTempEntry {
                    index: None,
                    device_name: clean_name.clone(),
                    display_name: clean_name,
                    temp_c: val,
                });
            }
        } else if !ll.contains("dimm") && !sl.contains("battery") && !sl.contains("network") {
            out.mbd_temps.push((format!("{sensor_name} · {label}"), val));
        }
    }

    if out.cpu_temps.is_empty()
        && out.gpu_temps.is_empty()
        && out.hdd_temps.is_empty()
        && out.mbd_temps.is_empty()
    {
        None
    } else {
        Some(out)
    }
}

fn query_hwinfo_shared_mem() -> Option<ExternalTelemetrySnapshot> {
    let wide: Vec<u16> = std::ffi::OsStr::new(r"Global\HWiNFO_SENS_SM2")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())).ok()?;
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            let _ = CloseHandle(mapping);
            return None;
        }
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        let region_sz = if VirtualQuery(
            Some(view.Value),
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        ) != 0
        {
            mbi.RegionSize
        } else {
            0
        };
        let parsed = if region_sz >= std::mem::size_of::<HwinfoHeader>() {
            let slice = std::slice::from_raw_parts(view.Value as *const u8, region_sz);
            parse_hwinfo_shared_mem(slice)
        } else {
            None
        };
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(mapping);
        parsed
    }
}

// ============================================================================
// Tier 3A: Dynamic NVML (nvml.dll) Loader (NVIDIA GPUs)
// ============================================================================

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlInitV2Fn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlDeviceGetCountV2Fn = unsafe extern "C" fn(*mut u32) -> i32;
type NvmlDeviceGetHandleByIndexV2Fn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlDeviceGetTemperatureFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlDeviceGetUtilizationRatesFn =
    unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;

const NVML_SUCCESS: i32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

struct NvmlClient {
    module: HMODULE,
    shutdown: NvmlShutdownFn,
    get_count: Option<NvmlDeviceGetCountV2Fn>,
    get_handle: NvmlDeviceGetHandleByIndexV2Fn,
    get_temp: NvmlDeviceGetTemperatureFn,
    get_util: Option<NvmlDeviceGetUtilizationRatesFn>,
}

unsafe impl Send for NvmlClient {}

impl NvmlClient {
    fn try_load() -> Option<Self> {
        let module = load_nvml_library()?;
        unsafe {
            let init = get_proc::<NvmlInitV2Fn>(module, s!("nvmlInit_v2"))?;
            let shutdown = get_proc::<NvmlShutdownFn>(module, s!("nvmlShutdown"))?;
            let get_handle = get_proc::<NvmlDeviceGetHandleByIndexV2Fn>(
                module,
                s!("nvmlDeviceGetHandleByIndex_v2"),
            )?;
            let get_temp =
                get_proc::<NvmlDeviceGetTemperatureFn>(module, s!("nvmlDeviceGetTemperature"))?;
            let get_count = get_proc::<NvmlDeviceGetCountV2Fn>(module, s!("nvmlDeviceGetCount_v2"));
            let get_util = get_proc::<NvmlDeviceGetUtilizationRatesFn>(
                module,
                s!("nvmlDeviceGetUtilizationRates"),
            );

            if init() != NVML_SUCCESS {
                let _ = FreeLibrary(module);
                return None;
            }

            Some(Self {
                module,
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
        if let Some(get_count) = self.get_count {
            let mut c = 0u32;
            if unsafe { get_count(&mut c) } == NVML_SUCCESS && c > 0 {
                count = c.min(8);
            }
        }

        let mut max_temp: Option<f32> = None;
        let mut max_util: Option<i32> = None;

        for idx in 0..count {
            let mut device: *mut c_void = std::ptr::null_mut();
            if unsafe { (self.get_handle)(idx, &mut device) } != NVML_SUCCESS || device.is_null() {
                continue;
            }
            let mut temp = 0u32;
            if unsafe { (self.get_temp)(device, NVML_TEMPERATURE_GPU, &mut temp) } == NVML_SUCCESS
                && temp > 0
                && temp <= 150
            {
                let t = temp as f32;
                max_temp = Some(max_temp.map_or(t, |prev| prev.max(t)));
            }
            if let Some(get_util) = self.get_util {
                let mut util = NvmlUtilization::default();
                if unsafe { get_util(device, &mut util) } == NVML_SUCCESS {
                    let u = (util.gpu as i32).clamp(0, 100);
                    max_util = Some(max_util.map_or(u, |prev| prev.max(u)));
                }
            }
        }

        (max_temp, max_util)
    }
}

impl Drop for NvmlClient {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.module);
        }
    }
}

fn load_nvml_library() -> Option<HMODULE> {
    if let Some(h) = try_load_dll_path("nvml.dll") {
        return Some(h);
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let candidate = Path::new(&pf)
            .join("NVIDIA Corporation")
            .join("NVSMI")
            .join("nvml.dll");
        if candidate.exists()
            && let Some(s) = candidate.to_str()
            && let Some(h) = try_load_dll_path(s)
        {
            return Some(h);
        }
    }
    None
}

// ============================================================================
// Tier 3B: Dynamic AMD ADL (`atiadlxx.dll`) Loader (AMD Radeon GPUs)
// ============================================================================

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct AdlTemperature {
    size: i32,
    temperature: i32, // millidegrees Celsius
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct AdlPmActivity {
    size: i32,
    engine_clock: i32,
    memory_clock: i32,
    vddc: i32,
    activity_percent: i32,
    current_performance_level: i32,
    current_bus_speed: i32,
    current_bus_lanes: i32,
    maximum_bus_lanes: i32,
    reserved: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct AdlOdnPerformanceStatus {
    core_clock: i32,
    memory_clock: i32,
    dcef_clock: i32,
    gfx_clock: i32,
    uvd_clock: i32,
    vce_clock: i32,
    gpu_activity_percent: i32,
    current_core_perf_level: i32,
    current_memory_perf_level: i32,
    current_dcef_perf_level: i32,
    current_gfx_perf_level: i32,
    pcie_performance_level: i32,
    current_bus_speed: i32,
    current_bus_lanes: i32,
    maximum_bus_lanes: i32,
    vddc: i32,
    vddci: i32,
}

type AdlMallocFn = unsafe extern "C" fn(i32) -> *mut c_void;
type Adl2MainControlCreateFn = unsafe extern "C" fn(AdlMallocFn, i32, *mut *mut c_void) -> i32;
type Adl2MainControlDestroyFn = unsafe extern "C" fn(*mut c_void) -> i32;
type Adl2AdapterNumberOfAdaptersGetFn = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type Adl2OverdriveNTempGetFn = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;
type Adl2OverdriveNPerfStatusGetFn =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlOdnPerformanceStatus) -> i32;
type Adl2Overdrive5TempGetFn =
    unsafe extern "C" fn(*mut c_void, i32, i32, *mut AdlTemperature) -> i32;
type Adl2Overdrive5ActivityGetFn =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlPmActivity) -> i32;

const ADL_OK: i32 = 0;
const ADL_ODN_TEMP_EDGE: i32 = 1;
const ADL_ODN_TEMP_HOTSPOT: i32 = 7;

unsafe extern "C" fn adl_malloc(size: i32) -> *mut c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let layout = match std::alloc::Layout::from_size_align(size as usize, 8) {
        Ok(l) => l,
        Err(_) => return std::ptr::null_mut(),
    };
    unsafe { std::alloc::alloc_zeroed(layout) as *mut c_void }
}

struct AmdAdlClient {
    module: HMODULE,
    ctx: *mut c_void,
    destroy: Adl2MainControlDestroyFn,
    get_num_adapters: Adl2AdapterNumberOfAdaptersGetFn,
    odn_temp: Option<Adl2OverdriveNTempGetFn>,
    odn_perf: Option<Adl2OverdriveNPerfStatusGetFn>,
    od5_temp: Option<Adl2Overdrive5TempGetFn>,
    od5_act: Option<Adl2Overdrive5ActivityGetFn>,
}

unsafe impl Send for AmdAdlClient {}

impl AmdAdlClient {
    fn try_load() -> Option<Self> {
        let module = try_load_dll_path("atiadlxx.dll").or_else(|| try_load_dll_path("atiadlxy.dll"))?;
        unsafe {
            let create = get_proc::<Adl2MainControlCreateFn>(module, s!("ADL2_Main_Control_Create"))?;
            let destroy =
                get_proc::<Adl2MainControlDestroyFn>(module, s!("ADL2_Main_Control_Destroy"))?;
            let get_num_adapters = get_proc::<Adl2AdapterNumberOfAdaptersGetFn>(
                module,
                s!("ADL2_Adapter_NumberOfAdapters_Get"),
            )?;
            let odn_temp =
                get_proc::<Adl2OverdriveNTempGetFn>(module, s!("ADL2_OverdriveN_Temperature_Get"));
            let odn_perf = get_proc::<Adl2OverdriveNPerfStatusGetFn>(
                module,
                s!("ADL2_OverdriveN_PerformanceStatus_Get"),
            );
            let od5_temp =
                get_proc::<Adl2Overdrive5TempGetFn>(module, s!("ADL2_Overdrive5_Temperature_Get"));
            let od5_act = get_proc::<Adl2Overdrive5ActivityGetFn>(
                module,
                s!("ADL2_Overdrive5_CurrentActivity_Get"),
            );

            let mut ctx: *mut c_void = std::ptr::null_mut();
            if create(adl_malloc, 1, &mut ctx) != ADL_OK || ctx.is_null() {
                let _ = FreeLibrary(module);
                return None;
            }
            Some(Self {
                module,
                ctx,
                destroy,
                get_num_adapters,
                odn_temp,
                odn_perf,
                od5_temp,
                od5_act,
            })
        }
    }

    fn query(&self) -> (Option<f32>, Option<i32>) {
        let mut count = 0i32;
        if unsafe { (self.get_num_adapters)(self.ctx, &mut count) } != ADL_OK || count <= 0 {
            return (None, None);
        }
        let limit = count.min(16);
        let mut max_temp: Option<f32> = None;
        let mut max_util: Option<i32> = None;

        for idx in 0..limit {
            let mut got_temp = false;
            if let Some(f) = self.odn_temp {
                for kind in [ADL_ODN_TEMP_EDGE, ADL_ODN_TEMP_HOTSPOT] {
                    let mut milli = 0i32;
                    if unsafe { f(self.ctx, idx, kind, &mut milli) } == ADL_OK {
                        let c = milli as f32 / 1000.0;
                        if is_valid_temp_c(c) {
                            max_temp = Some(max_temp.map_or(c, |p| p.max(c)));
                            got_temp = true;
                            break;
                        }
                    }
                }
            }
            if !got_temp
                && let Some(f) = self.od5_temp
            {
                let mut t = AdlTemperature {
                    size: std::mem::size_of::<AdlTemperature>() as i32,
                    temperature: 0,
                };
                if unsafe { f(self.ctx, idx, 0, &mut t) } == ADL_OK {
                    let c = t.temperature as f32 / 1000.0;
                    if is_valid_temp_c(c) {
                        max_temp = Some(max_temp.map_or(c, |p| p.max(c)));
                    }
                }
            }
            if let Some(f) = self.odn_perf {
                let mut perf = AdlOdnPerformanceStatus::default();
                if unsafe { f(self.ctx, idx, &mut perf) } == ADL_OK
                    && (0..=100).contains(&perf.gpu_activity_percent)
                {
                    let u = perf.gpu_activity_percent;
                    max_util = Some(max_util.map_or(u, |p| p.max(u)));
                }
            } else if let Some(f) = self.od5_act {
                let mut act = AdlPmActivity {
                    size: std::mem::size_of::<AdlPmActivity>() as i32,
                    ..Default::default()
                };
                if unsafe { f(self.ctx, idx, &mut act) } == ADL_OK
                    && (0..=100).contains(&act.activity_percent)
                {
                    let u = act.activity_percent;
                    max_util = Some(max_util.map_or(u, |p| p.max(u)));
                }
            }
        }
        (max_temp, max_util)
    }
}

impl Drop for AmdAdlClient {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.destroy)(self.ctx);
            let _ = FreeLibrary(self.module);
        }
    }
}

fn try_load_dll_path(path: &str) -> Option<HMODULE> {
    let wide: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe { LoadLibraryW(PCWSTR::from_raw(wide.as_ptr())).ok() }
}

unsafe fn get_proc<T>(module: HMODULE, name: PCSTR) -> Option<T> {
    let addr = unsafe { GetProcAddress(module, name) }?;
    Some(unsafe { std::mem::transmute_copy(&addr) })
}

// ============================================================================
// Tier 3C: Disk / NVMe Temperature via Storage Query IOCTL
// ============================================================================

pub fn query_storage_temperatures() -> Option<f32> {
    let mut max_temp: Option<f32> = None;
    for d in query_storage_temperature_entries() {
        max_temp = Some(max_temp.map_or(d.temp_c, |prev| prev.max(d.temp_c)));
    }
    max_temp
}

pub fn query_storage_temperature_entries() -> Vec<DiskTempEntry> {
    let mut out = Vec::new();
    for drive_idx in 0..8u32 {
        if let Some(temp) = query_single_drive_temperature(drive_idx) {
            out.push(DiskTempEntry {
                index: Some(drive_idx),
                device_name: format!("PhysicalDrive{drive_idx}"),
                display_name: format!("PhysicalDrive{drive_idx}"),
                temp_c: temp,
            });
        }
    }
    out
}

fn query_single_drive_temperature(drive_idx: u32) -> Option<f32> {
    let path = format!(r"\\.\PhysicalDrive{drive_idx}");
    let wide: Vec<u16> = std::ffi::OsStr::new(&path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let handle = unsafe {
        CreateFileW(
            PCWSTR::from_raw(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?
    };

    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };

    let mut out_buf = [0u8; 512];
    let mut bytes_returned = 0u32;

    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query as *const _ as *const c_void),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(out_buf.as_mut_ptr() as *mut c_void),
            out_buf.len() as u32,
            Some(&mut bytes_returned),
            None,
        )
        .is_ok()
    };

    unsafe {
        let _ = CloseHandle(handle);
    }

    if !ok || (bytes_returned as usize) < std::mem::size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
        return None;
    }

    let desc = unsafe { &*(out_buf.as_ptr() as *const STORAGE_TEMPERATURE_DATA_DESCRIPTOR) };
    let temp_c = desc.TemperatureInfo[0].Temperature;
    if temp_c > 0 && temp_c <= 150 {
        Some(temp_c as f32)
    } else {
        None
    }
}

// ============================================================================
// Background WMI Worker: Storage Reliability (NVMe/SATA), External LHM/OHM WMI, & ACPI Thermal Zones
// ============================================================================

#[derive(Clone, Debug, Default)]
struct WmiMultiSnapshot {
    acpi_cpu_temp: Option<f32>,
    acpi_mbd_temp: Option<f32>,
    storage_disks: Vec<DiskTempEntry>,
    ext_lhm: Option<ExternalTelemetrySnapshot>,
}

struct WmiSensorWorker {
    latest: Arc<Mutex<WmiMultiSnapshot>>,
    want_mask: Arc<AtomicU32>,
    query_ext_wmi: Arc<AtomicBool>,
    trigger_tx: mpsc::SyncSender<()>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    last_trigger: Instant,
    min_interval: Duration,
}

impl WmiSensorWorker {
    fn spawn(initial_mask: HardwareItems, query_ext: bool) -> Self {
        let latest = Arc::new(Mutex::new(WmiMultiSnapshot::default()));
        let want_mask = Arc::new(AtomicU32::new(initial_mask.0));
        let query_ext_wmi = Arc::new(AtomicBool::new(query_ext));
        let stop = Arc::new(AtomicBool::new(false));
        let (trigger_tx, trigger_rx) = mpsc::sync_channel::<()>(1);

        let latest_bg = Arc::clone(&latest);
        let mask_bg = Arc::clone(&want_mask);
        let ext_bg = Arc::clone(&query_ext_wmi);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("tm-wmi-sensors".to_string())
            .spawn(move || {
                wmi_worker_loop(latest_bg, mask_bg, ext_bg, trigger_rx, stop_bg);
            })
            .ok();

        let _ = trigger_tx.try_send(());

        Self {
            latest,
            want_mask,
            query_ext_wmi,
            trigger_tx,
            stop,
            handle,
            last_trigger: Instant::now(),
            min_interval: Duration::from_secs(2),
        }
    }

    fn poll_nonblocking(&mut self, mask: HardwareItems, query_ext: bool) -> WmiMultiSnapshot {
        let prev = self.want_mask.swap(mask.0, Ordering::Relaxed);
        self.query_ext_wmi.store(query_ext, Ordering::Relaxed);
        if prev != mask.0 || self.last_trigger.elapsed() >= self.min_interval {
            let _ = self.trigger_tx.try_send(());
            self.last_trigger = Instant::now();
        }
        self.latest.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Drop for WmiSensorWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.trigger_tx.try_send(());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn wmi_worker_loop(
    latest: Arc<Mutex<WmiMultiSnapshot>>,
    want_mask: Arc<AtomicU32>,
    query_ext_wmi: Arc<AtomicBool>,
    trigger_rx: mpsc::Receiver<()>,
    stop: Arc<AtomicBool>,
) {
    let com_init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com_init.is_err() {
        return;
    }

    let _ = unsafe {
        CoInitializeSecurity(
            None,
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
            None,
        )
    };

    let svc_acpi = connect_wmi_namespace(r"ROOT\WMI");
    let svc_storage = connect_wmi_namespace(r"ROOT\Microsoft\Windows\Storage");
    let mut svc_ext_lhm: Option<(String, IWbemServices)> = None;
    let mut last_ext_probe: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        let mask = HardwareItems(want_mask.load(Ordering::Relaxed));
        let mut snap = WmiMultiSnapshot::default();

        if mask.is_enabled(HardwareItems::HDD)
            && let Some(ref svc) = svc_storage
        {
            snap.storage_disks = query_wmi_storage_disks(svc);
        }

        if query_ext_wmi.load(Ordering::Relaxed) && mask.0 != 0 {
            if svc_ext_lhm.is_none()
                && last_ext_probe.is_none_or(|t| t.elapsed() >= Duration::from_secs(20))
            {
                last_ext_probe = Some(Instant::now());
                if let Some(svc) = connect_wmi_namespace(r"ROOT\LibreHardwareMonitor") {
                    svc_ext_lhm = Some(("LibreHardwareMonitor WMI".into(), svc));
                } else if let Some(svc) = connect_wmi_namespace(r"ROOT\OpenHardwareMonitor") {
                    svc_ext_lhm = Some(("OpenHardwareMonitor WMI".into(), svc));
                }
            }
            if let Some((ref name, ref svc)) = svc_ext_lhm {
                snap.ext_lhm = query_wmi_lhm_sensors(svc, name);
            }
        }

        if (mask.is_enabled(HardwareItems::CPU) || mask.is_enabled(HardwareItems::MAINBOARD))
            && let Some(ref svc) = svc_acpi
        {
            let (cpu, mbd) = query_wmi_thermal_zones(svc);
            snap.acpi_cpu_temp = cpu;
            snap.acpi_mbd_temp = mbd;
        }

        if let Ok(mut guard) = latest.lock() {
            *guard = snap;
        }

        match trigger_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(svc_ext_lhm);
    drop(svc_storage);
    drop(svc_acpi);
    unsafe { CoUninitialize() };
}

fn connect_wmi_namespace(namespace: &str) -> Option<IWbemServices> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let ns = BSTR::from(namespace);
        let empty = BSTR::new();
        let svc = locator
            .ConnectServer(&ns, &empty, &empty, &empty, 0, &empty, None)
            .ok()?;

        let _ = CoSetProxyBlanket(
            &svc,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        Some(svc)
    }
}

fn query_wmi_storage_disks(svc: &IWbemServices) -> Vec<DiskTempEntry> {
    let mut out = Vec::new();
    let lang = BSTR::from("WQL");
    let query = BSTR::from("SELECT DeviceId, FriendlyName, ObjectId FROM MSFT_PhysicalDisk");
    let Ok(enumerator) = (unsafe {
        svc.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }) else {
        return out;
    };

    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    let mut returned = 0u32;
    let mut disks: Vec<(Option<u32>, String, String)> = Vec::new();

    loop {
        objs[0] = None;
        let hr = unsafe { enumerator.Next(500, &mut objs, &mut returned) };
        if hr.is_err() || returned == 0 {
            break;
        }
        let Some(obj) = objs[0].take() else { break };
        let dev_id = read_wmi_string(&obj, "DeviceId")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .or_else(|| read_wmi_u32(&obj, "DeviceId"));
        let friendly = read_wmi_string(&obj, "FriendlyName").unwrap_or_default();
        let object_id = read_wmi_string(&obj, "ObjectId").unwrap_or_default();
        if !object_id.is_empty() {
            disks.push((dev_id, friendly, object_id));
        }
    }

    for (dev_id, friendly, object_id) in disks {
        let escaped = object_id.replace('\\', "\\\\").replace('"', "\\\"");
        let assoc_q = BSTR::from(format!(
            "ASSOCIATORS OF {{MSFT_PhysicalDisk.ObjectId=\"{escaped}\"}} WHERE ResultClass=MSFT_StorageReliabilityCounter"
        ));
        let Ok(rel_enum) = (unsafe {
            svc.ExecQuery(
                &lang,
                &assoc_q,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        }) else {
            continue;
        };
        objs[0] = None;
        let mut ret = 0u32;
        if unsafe { rel_enum.Next(500, &mut objs, &mut ret) }.is_ok()
            && ret > 0
            && let Some(rel) = objs[0].take()
            && let Some(raw_t) = read_wmi_u32(&rel, "Temperature")
        {
            let temp_c = raw_t as f32;
            if is_valid_temp_c(temp_c) {
                let device_name = dev_id
                    .map(|i| format!("PhysicalDrive{i}"))
                    .unwrap_or_else(|| friendly.clone());
                let display_name = if friendly.trim().is_empty() {
                    device_name.clone()
                } else {
                    friendly.trim().to_string()
                };
                out.push(DiskTempEntry {
                    index: dev_id,
                    device_name,
                    display_name,
                    temp_c,
                });
            }
        }
    }

    out
}

fn query_wmi_lhm_sensors(
    svc: &IWbemServices,
    source_name: &str,
) -> Option<ExternalTelemetrySnapshot> {
    let lang = BSTR::from("WQL");
    let hw_q = BSTR::from("SELECT Identifier, HardwareType, Name FROM Hardware");
    let mut hw_map: HashMap<String, (String, String)> = HashMap::new();
    if let Ok(en) = unsafe {
        svc.ExecQuery(
            &lang,
            &hw_q,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    } {
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut ret = 0u32;
        loop {
            objs[0] = None;
            if unsafe { en.Next(500, &mut objs, &mut ret) }.is_err() || ret == 0 {
                break;
            }
            let Some(obj) = objs[0].take() else { break };
            if let (Some(id), Some(ht), Some(name)) = (
                read_wmi_string(&obj, "Identifier"),
                read_wmi_string(&obj, "HardwareType"),
                read_wmi_string(&obj, "Name"),
            ) {
                hw_map.insert(id, (ht, name));
            }
        }
    }

    let sensor_q = BSTR::from(
        "SELECT Name, Value, Parent FROM Sensor WHERE SensorType='Temperature'",
    );
    let Ok(en) = (unsafe {
        svc.ExecQuery(
            &lang,
            &sensor_q,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }) else {
        return None;
    };

    let mut out = ExternalTelemetrySnapshot {
        source_name: source_name.to_string(),
        ..Default::default()
    };
    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    let mut ret = 0u32;

    loop {
        objs[0] = None;
        if unsafe { en.Next(500, &mut objs, &mut ret) }.is_err() || ret == 0 {
            break;
        }
        let Some(obj) = objs[0].take() else { break };
        let Some(name) = read_wmi_string(&obj, "Name") else {
            continue;
        };
        let Some(val) = read_wmi_f32(&obj, "Value") else {
            continue;
        };
        if !is_valid_temp_c(val) || is_distance_to_tjmax(&name) {
            continue;
        }
        let parent = read_wmi_string(&obj, "Parent").unwrap_or_default();
        let (ht, hw_name) = hw_map
            .get(&parent)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new()));
        let htl = ht.to_ascii_lowercase();
        let pl = parent.to_ascii_lowercase();

        if htl.contains("cpu") || pl.contains("cpu") {
            out.cpu_temps.push((name, val));
        } else if htl.contains("gpu") || pl.contains("gpu") {
            out.gpu_temps.push((format!("{hw_name} · {name}"), val));
        } else if htl.contains("storage") || htl.contains("hdd") || pl.contains("hdd") || pl.contains("nvme") {
            let disp = if hw_name.is_empty() { name.clone() } else { hw_name };
            if !out.hdd_temps.iter().any(|d| d.display_name.eq_ignore_ascii_case(&disp)) {
                out.hdd_temps.push(DiskTempEntry {
                    index: None,
                    device_name: disp.clone(),
                    display_name: disp,
                    temp_c: val,
                });
            }
        } else if htl.contains("motherboard") || htl.contains("superio") || pl.contains("lpc") {
            out.mbd_temps.push((format!("{hw_name} · {name}"), val));
        }
    }

    if out.cpu_temps.is_empty()
        && out.gpu_temps.is_empty()
        && out.hdd_temps.is_empty()
        && out.mbd_temps.is_empty()
    {
        None
    } else {
        Some(out)
    }
}

fn query_wmi_thermal_zones(svc: &IWbemServices) -> (Option<f32>, Option<f32>) {
    let mut cpu_temp: Option<f32> = None;
    let mut mbd_temp: Option<f32> = None;
    let lang = BSTR::from("WQL");
    let query =
        BSTR::from("SELECT CurrentTemperature, InstanceName FROM MSAcpi_ThermalZoneTemperature");

    let Ok(enumerator) = (unsafe {
        svc.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }) else {
        return (None, None);
    };

    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    let mut returned = 0u32;

    loop {
        objs[0] = None;
        let hr = unsafe { enumerator.Next(500, &mut objs, &mut returned) };
        if hr.is_err() || returned == 0 {
            break;
        }
        let Some(obj) = objs[0].take() else {
            break;
        };

        let temp_c = read_wmi_u32(&obj, "CurrentTemperature").and_then(tenths_kelvin_to_celsius);
        let name = read_wmi_string(&obj, "InstanceName")
            .unwrap_or_default()
            .to_ascii_lowercase();

        if let Some(c) = temp_c {
            if name.contains("cpu") || name.contains("proc") || name.contains("thm") {
                cpu_temp = Some(cpu_temp.map_or(c, |p| p.max(c)));
            } else {
                mbd_temp = Some(mbd_temp.map_or(c, |p| p.max(c)));
            }
        }
    }

    if cpu_temp.is_none() {
        cpu_temp = mbd_temp;
    }

    (cpu_temp, mbd_temp)
}

fn read_wmi_u32(obj: &IWbemClassObject, prop_name: &str) -> Option<u32> {
    let wide: Vec<u16> = std::ffi::OsStr::new(prop_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut var = VARIANT::default();
    let hr = unsafe { obj.Get(PCWSTR::from_raw(wide.as_ptr()), 0, &mut var, None, None) };
    if hr.is_err() {
        return None;
    }
    let val = unsafe {
        let vt = var.Anonymous.Anonymous.vt;
        if vt == VT_UI4 {
            Some(var.Anonymous.Anonymous.Anonymous.ulVal)
        } else if vt == VT_I4 {
            u32::try_from(var.Anonymous.Anonymous.Anonymous.lVal).ok()
        } else if vt == VT_UI2 {
            Some(var.Anonymous.Anonymous.Anonymous.uiVal as u32)
        } else if vt == VT_I2 {
            u32::try_from(var.Anonymous.Anonymous.Anonymous.iVal).ok()
        } else {
            None
        }
    };
    unsafe {
        let _ = VariantClear(&mut var);
    }
    val
}

fn read_wmi_f32(obj: &IWbemClassObject, prop_name: &str) -> Option<f32> {
    let wide: Vec<u16> = std::ffi::OsStr::new(prop_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut var = VARIANT::default();
    let hr = unsafe { obj.Get(PCWSTR::from_raw(wide.as_ptr()), 0, &mut var, None, None) };
    if hr.is_err() {
        return None;
    }
    let val = unsafe {
        let vt = var.Anonymous.Anonymous.vt;
        if vt == VT_R4 {
            Some(var.Anonymous.Anonymous.Anonymous.fltVal)
        } else if vt == VT_R8 {
            Some(var.Anonymous.Anonymous.Anonymous.dblVal as f32)
        } else if vt == VT_I4 {
            Some(var.Anonymous.Anonymous.Anonymous.lVal as f32)
        } else if vt == VT_UI4 {
            Some(var.Anonymous.Anonymous.Anonymous.ulVal as f32)
        } else {
            None
        }
    };
    unsafe {
        let _ = VariantClear(&mut var);
    }
    val
}

fn read_wmi_string(obj: &IWbemClassObject, prop_name: &str) -> Option<String> {
    let wide: Vec<u16> = std::ffi::OsStr::new(prop_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut var = VARIANT::default();
    let hr = unsafe { obj.Get(PCWSTR::from_raw(wide.as_ptr()), 0, &mut var, None, None) };
    if hr.is_err() {
        return None;
    }
    let val = unsafe {
        if var.Anonymous.Anonymous.vt == VT_BSTR {
            let bstr = &*var.Anonymous.Anonymous.Anonymous.bstrVal;
            if bstr.is_empty() {
                None
            } else {
                Some(bstr.to_string())
            }
        } else {
            None
        }
    };
    unsafe {
        let _ = VariantClear(&mut var);
    }
    val
}

// ============================================================================
// Unified Multi-Tier Sensor Sampler
// ============================================================================

pub struct SensorSampler {
    lhm: Option<LhmHelperWorker>,
    lhm_probe_done: bool,
    nvml: Option<NvmlClient>,
    amd_adl: Option<AmdAdlClient>,
    wmi: Option<WmiSensorWorker>,
    pdh_thermal: Option<PdhQuery>,
    last_ioctl_hdd: Option<(Instant, Vec<DiskTempEntry>)>,
    last_hwinfo: Option<(Instant, Option<ExternalTelemetrySnapshot>)>,
}

impl SensorSampler {
    pub fn new() -> Self {
        Self {
            lhm: None,
            lhm_probe_done: false,
            nvml: NvmlClient::try_load(),
            amd_adl: AmdAdlClient::try_load(),
            wmi: None,
            pdh_thermal: PdhQuery::open_english(r"\Thermal Zone Information(*)\Temperature"),
            last_ioctl_hdd: None,
            last_hwinfo: None,
        }
    }

    fn poll_pdh_thermal(&mut self) -> (Option<f32>, Option<f32>) {
        let Some(ref mut pdh) = self.pdh_thermal else {
            return (None, None);
        };
        let Some(items) = pdh.collect_array() else {
            return (None, None);
        };
        let mut cpu: Option<f32> = None;
        let mut fallback: Option<f32> = None;
        for item in items {
            let c = (item.value as f32) - 273.15;
            if !is_valid_temp_c(c) {
                continue;
            }
            let lower = item.name.to_ascii_lowercase();
            if lower.contains("cpu") || lower.contains("proc") || lower.contains("thm") {
                cpu = Some(cpu.map_or(c, |p| p.max(c)));
            } else {
                fallback = Some(fallback.map_or(c, |p| p.max(c)));
            }
        }
        (cpu.or(fallback), fallback)
    }

    /// Backward-compatible simple sample helper (uses defaults for core/disk/backend).
    pub fn sample(&mut self, hardware_items: HardwareItems) -> SensorReadings {
        self.sample_configured(hardware_items, "Core Average", "_Total", SensorBackend::Auto)
    }

    pub fn sample_configured(
        &mut self,
        hardware_items: HardwareItems,
        cpu_core_name: &str,
        hard_disk_name: &str,
        backend_pref: SensorBackend,
    ) -> SensorReadings {
        let mut readings = SensorReadings::default();
        if hardware_items.0 == 0 {
            self.lhm = None;
            self.lhm_probe_done = false;
            readings.backend_label = "Disabled".to_string();
            readings.cpu_sensor_names = build_cpu_sensor_list(&[]);
            return readings;
        }

        let mut sources: Vec<String> = Vec::new();
        let mut add_src = |s: &str| {
            if !s.is_empty() && !sources.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                sources.push(s.to_string());
            }
        };

        // 1. Tier 1: Crash-isolated LibreHardwareMonitor helper (unless Native-only mode).
        let mut lhm_snap: Option<LhmHelperSnapshot> = None;
        if backend_pref != SensorBackend::Native {
            if self.lhm.is_none() && !self.lhm_probe_done {
                self.lhm = LhmHelperWorker::try_spawn(hardware_items);
                self.lhm_probe_done = true;
            }
            if let Some(ref mut lhm) = self.lhm {
                lhm_snap = lhm.poll_nonblocking(hardware_items);
            }
        } else {
            self.lhm = None;
            self.lhm_probe_done = false;
        }

        let mut lhm_has_real_cpu = false;
        if let Some(ref lhm) = lhm_snap {
            if !lhm.backend.is_empty() {
                add_src(&lhm.backend);
            }
            if hardware_items.is_enabled(HardwareItems::CPU) {
                readings.all_cpu_temps = lhm.cpu_temps.clone();
                if !readings.all_cpu_temps.is_empty() {
                    lhm_has_real_cpu = true;
                }
                if lhm.cpu_freq_ghz > 0.05 && lhm.cpu_freq_ghz < 12.0 {
                    readings.fallback_cpu_freq_ghz = Some(lhm.cpu_freq_ghz);
                }
            }
            if hardware_items.is_enabled(HardwareItems::GPU) {
                if let Some((_, t)) = lhm.gpu_temps.first()
                    && is_valid_temp_c(*t)
                {
                    readings.gpu_temperature = Some(*t);
                }
                if lhm.gpu_usage >= 0.0 && lhm.gpu_usage <= 100.0 {
                    readings.nvml_gpu_usage = Some((lhm.gpu_usage.round() as i32).clamp(0, 100));
                }
            }
            if hardware_items.is_enabled(HardwareItems::HDD) {
                for (i, (name, temp_c)) in lhm.hdd_temps.iter().enumerate() {
                    if is_valid_temp_c(*temp_c) {
                        readings.all_hdd_temps.push(DiskTempEntry {
                            index: Some(i as u32),
                            device_name: name.clone(),
                            display_name: name.clone(),
                            temp_c: *temp_c,
                        });
                    }
                }
                readings.fallback_hdd_usage = select_hdd_usage(&lhm.hdd_usage, hard_disk_name);
            }
            if hardware_items.is_enabled(HardwareItems::MAINBOARD)
                && let Some((_, t)) = lhm.mbd_temps.first()
                && is_valid_temp_c(*t)
            {
                readings.main_board_temperature = Some(*t);
            }
        }

        // 2. Tier 2A: Pure-Rust HWiNFO64 Shared Memory (if running, throttled every 1.5s).
        let needs_more_sensors = (hardware_items.is_enabled(HardwareItems::CPU)
            && readings.all_cpu_temps.is_empty())
            || (hardware_items.is_enabled(HardwareItems::GPU) && readings.gpu_temperature.is_none())
            || (hardware_items.is_enabled(HardwareItems::HDD) && readings.all_hdd_temps.is_empty())
            || (hardware_items.is_enabled(HardwareItems::MAINBOARD)
                && readings.main_board_temperature.is_none());

        if needs_more_sensors {
            let refresh_hwinfo = self
                .last_hwinfo
                .as_ref()
                .is_none_or(|(ts, _)| ts.elapsed() >= Duration::from_millis(1500));
            if refresh_hwinfo {
                self.last_hwinfo = Some((Instant::now(), query_hwinfo_shared_mem()));
            }
            if let Some((_, Some(ref hw))) = self.last_hwinfo {
                let mut used = false;
                if hardware_items.is_enabled(HardwareItems::CPU)
                    && readings.all_cpu_temps.is_empty()
                    && !hw.cpu_temps.is_empty()
                {
                    readings.all_cpu_temps = hw.cpu_temps.clone();
                    used = true;
                }
                if hardware_items.is_enabled(HardwareItems::GPU)
                    && readings.gpu_temperature.is_none()
                    && let Some((_, t)) = hw.gpu_temps.first()
                {
                    readings.gpu_temperature = Some(*t);
                    used = true;
                }
                if hardware_items.is_enabled(HardwareItems::HDD)
                    && readings.all_hdd_temps.is_empty()
                    && !hw.hdd_temps.is_empty()
                {
                    readings.all_hdd_temps = hw.hdd_temps.clone();
                    used = true;
                }
                if hardware_items.is_enabled(HardwareItems::MAINBOARD)
                    && readings.main_board_temperature.is_none()
                    && let Some((_, t)) = hw.mbd_temps.first()
                {
                    readings.main_board_temperature = Some(*t);
                    used = true;
                }
                if used {
                    add_src(&hw.source_name);
                }
            }
        }

        // 3. Tier 2B + 3: Background WMI Worker (Storage Reliability NVMe/SATA + External LHM/OHM WMI + ACPI).
        let need_wmi = hardware_items.is_enabled(HardwareItems::HDD)
            || hardware_items.is_enabled(HardwareItems::CPU)
            || hardware_items.is_enabled(HardwareItems::MAINBOARD)
            || (hardware_items.is_enabled(HardwareItems::GPU) && readings.gpu_temperature.is_none());
        let want_ext_wmi = !lhm_has_real_cpu;
        let wmi_snap = if need_wmi {
            if self.wmi.is_none() {
                self.wmi = Some(WmiSensorWorker::spawn(hardware_items, want_ext_wmi));
            }
            self.wmi
                .as_mut()
                .map(|w| w.poll_nonblocking(hardware_items, want_ext_wmi))
                .unwrap_or_default()
        } else {
            WmiMultiSnapshot::default()
        };

        // Merge external LHM/OHM WMI if present.
        if let Some(ref ext) = wmi_snap.ext_lhm {
            let mut used = false;
            if hardware_items.is_enabled(HardwareItems::CPU)
                && readings.all_cpu_temps.is_empty()
                && !ext.cpu_temps.is_empty()
            {
                readings.all_cpu_temps = ext.cpu_temps.clone();
                used = true;
            }
            if hardware_items.is_enabled(HardwareItems::GPU)
                && readings.gpu_temperature.is_none()
                && let Some((_, t)) = ext.gpu_temps.first()
            {
                readings.gpu_temperature = Some(*t);
                used = true;
            }
            if hardware_items.is_enabled(HardwareItems::HDD)
                && readings.all_hdd_temps.is_empty()
                && !ext.hdd_temps.is_empty()
            {
                readings.all_hdd_temps = ext.hdd_temps.clone();
                used = true;
            }
            if hardware_items.is_enabled(HardwareItems::MAINBOARD)
                && readings.main_board_temperature.is_none()
                && let Some((_, t)) = ext.mbd_temps.first()
            {
                readings.main_board_temperature = Some(*t);
                used = true;
            }
            if used {
                add_src(&ext.source_name);
            }
        }

        // 4. Tier 3A/3B: Native GPU fallback (NVIDIA NVML + AMD ADL — works without admin!).
        if hardware_items.is_enabled(HardwareItems::GPU)
            && (readings.gpu_temperature.is_none() || readings.nvml_gpu_usage.is_none())
        {
            if let Some(ref nvml) = self.nvml {
                let (temp, util) = nvml.query();
                if readings.gpu_temperature.is_none() && temp.is_some() {
                    readings.gpu_temperature = temp;
                    add_src("NVML");
                }
                if readings.nvml_gpu_usage.is_none() {
                    readings.nvml_gpu_usage = util;
                }
            }
            if readings.gpu_temperature.is_none()
                && let Some(ref adl) = self.amd_adl
            {
                let (temp, util) = adl.query();
                if temp.is_some() {
                    readings.gpu_temperature = temp;
                    add_src("AMD ADL");
                }
                if readings.nvml_gpu_usage.is_none() {
                    readings.nvml_gpu_usage = util;
                }
            }
        }

        // 5. Tier 3C: Native Storage WMI (`MSFT_StorageReliabilityCounter`) + Storage IOCTL merge!
        // Even when LibreHardwareMonitor is running, some NVMe controllers only expose temperature via
        // Windows Storage Reliability Counter, so merging enriches missing drives cleanly.
        if hardware_items.is_enabled(HardwareItems::HDD) {
            for d in &wmi_snap.storage_disks {
                if !readings
                    .all_hdd_temps
                    .iter()
                    .any(|e| e.display_name.eq_ignore_ascii_case(&d.display_name))
                {
                    readings.all_hdd_temps.push(d.clone());
                    add_src("Storage WMI");
                }
            }
            if readings.all_hdd_temps.is_empty() {
                let refresh_ioctl = self
                    .last_ioctl_hdd
                    .as_ref()
                    .is_none_or(|(ts, _)| ts.elapsed() >= Duration::from_secs(2));
                if refresh_ioctl {
                    self.last_ioctl_hdd =
                        Some((Instant::now(), query_storage_temperature_entries()));
                }
                if let Some((_, ref ioctl_disks)) = self.last_ioctl_hdd
                    && !ioctl_disks.is_empty()
                {
                    readings.all_hdd_temps = ioctl_disks.clone();
                    add_src("Storage IOCTL");
                }
            }
        }

        // 6. Tier 3D: ACPI Thermal Zone / PDH Thermal fallback ONLY when real DTS / board sensors are absent.
        if hardware_items.is_enabled(HardwareItems::CPU) && readings.all_cpu_temps.is_empty() {
            if let Some(t) = wmi_snap.acpi_cpu_temp {
                readings
                    .all_cpu_temps
                    .push(("ACPI Thermal Zone".to_string(), t));
                add_src("ACPI Thermal Zone");
            } else {
                let (pdh_cpu, _) = self.poll_pdh_thermal();
                if let Some(t) = pdh_cpu {
                    readings
                        .all_cpu_temps
                        .push(("ACPI Thermal Zone".to_string(), t));
                    add_src("PDH Thermal");
                }
            }
        }
        if hardware_items.is_enabled(HardwareItems::MAINBOARD)
            && readings.main_board_temperature.is_none()
        {
            if let Some(t) = wmi_snap.acpi_mbd_temp {
                readings.main_board_temperature = Some(t);
                add_src("ACPI Thermal Zone");
            } else {
                let (_, pdh_mbd) = self.poll_pdh_thermal();
                if let Some(t) = pdh_mbd {
                    readings.main_board_temperature = Some(t);
                    add_src("PDH Thermal");
                }
            }
        }

        // Final selection honoring `cpu_core_name` and `hard_disk_name`!
        readings.cpu_sensor_names = build_cpu_sensor_list(&readings.all_cpu_temps);
        if hardware_items.is_enabled(HardwareItems::CPU) {
            readings.cpu_temperature =
                select_cpu_temperature(&readings.all_cpu_temps, cpu_core_name);
        }
        if hardware_items.is_enabled(HardwareItems::HDD) {
            readings.hdd_temperature =
                select_hdd_temperature(&readings.all_hdd_temps, hard_disk_name);
        }

        readings.backend_label = if sources.is_empty() {
            match backend_pref {
                SensorBackend::Native => "Native (no active sensor)".to_string(),
                _ => "Initializing…".to_string(),
            }
        } else {
            sources.join(" + ")
        };

        readings
    }
}

impl Default for SensorSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lhm_helper_search_dirs_only_checks_exe_dir_and_appdata() {
        let exe_dir = PathBuf::from(r"C:\Apps\rustyfiles-traffic-monitor");
        let appdata = std::ffi::OsStr::new(r"C:\Users\Test\AppData\Roaming");
        let dirs = lhm_helper_search_dirs(Some(&exe_dir), Some(appdata));
        assert_eq!(
            dirs,
            vec![
                PathBuf::from(r"C:\Apps\rustyfiles-traffic-monitor"),
                PathBuf::from(r"C:\Users\Test\AppData\Roaming\rustyfiles-traffic-monitor"),
            ]
        );
        assert!(dirs.iter().all(|d| !d.ends_with(Path::new("target").join("release"))));
        assert!(dirs.iter().all(|d| !d.ends_with(Path::new("dist").join("windows"))));
    }

    #[test]
    fn acpi_tenths_kelvin_conversion() {
        assert_eq!(tenths_kelvin_to_celsius(0), None);
        let c = tenths_kelvin_to_celsius(3132).unwrap();
        assert!((c - 40.05).abs() < 0.01);
        assert_eq!(tenths_kelvin_to_celsius(2000), None);
        assert_eq!(tenths_kelvin_to_celsius(5000), None);
    }

    #[test]
    fn hwinfo_shared_memory_parser_extracts_cpu_gpu_and_hdd_temps() {
        let sensor_off = 64usize;
        let sensor_sz = 264usize;
        let sensor_cnt = 2usize;
        let reading_off = sensor_off + sensor_sz * sensor_cnt;
        let reading_sz = 296usize;
        let reading_cnt = 2usize;
        let mut buf = vec![0u8; reading_off + reading_sz * reading_cnt];

        // Header
        buf[0..4].copy_from_slice(&HWINFO_MAGIC.to_le_bytes());
        buf[4..8].copy_from_slice(&2u32.to_le_bytes());
        buf[20..24].copy_from_slice(&(sensor_off as u32).to_le_bytes());
        buf[24..28].copy_from_slice(&(sensor_sz as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&(sensor_cnt as u32).to_le_bytes());
        buf[32..36].copy_from_slice(&(reading_off as u32).to_le_bytes());
        buf[36..40].copy_from_slice(&(reading_sz as u32).to_le_bytes());
        buf[40..44].copy_from_slice(&(reading_cnt as u32).to_le_bytes());

        // Sensor 0: CPU
        let s0 = sensor_off;
        buf[s0 + 136..s0 + 157].copy_from_slice(b"CPU [#0]: Intel Core\0");
        // Sensor 1: NVMe Drive
        let s1 = sensor_off + sensor_sz;
        buf[s1 + 136..s1 + 162].copy_from_slice(b"S.M.A.R.T.: Micron NVMe 0\0");

        // Reading 0: CPU Package = 52.5 C
        let r0 = reading_off;
        buf[r0..r0 + 4].copy_from_slice(&HWINFO_SENSOR_TYPE_TEMP.to_le_bytes());
        buf[r0 + 4..r0 + 8].copy_from_slice(&0u32.to_le_bytes());
        buf[r0 + 140..r0 + 152].copy_from_slice(b"CPU Package\0");
        buf[r0 + 284..r0 + 292].copy_from_slice(&52.5_f64.to_le_bytes());

        // Reading 1: Drive Temp = 44.0 C
        let r1 = reading_off + reading_sz;
        buf[r1..r1 + 4].copy_from_slice(&HWINFO_SENSOR_TYPE_TEMP.to_le_bytes());
        buf[r1 + 4..r1 + 8].copy_from_slice(&1u32.to_le_bytes());
        buf[r1 + 140..r1 + 158].copy_from_slice(b"Drive Temperature\0");
        buf[r1 + 284..r1 + 292].copy_from_slice(&44.0_f64.to_le_bytes());

        let parsed = parse_hwinfo_shared_mem(&buf).expect("parsed hwinfo");
        assert_eq!(parsed.cpu_temps, vec![("CPU Package".to_string(), 52.5)]);
        assert_eq!(parsed.hdd_temps.len(), 1);
        assert_eq!(parsed.hdd_temps[0].display_name, "Micron NVMe 0");
        assert!((parsed.hdd_temps[0].temp_c - 44.0).abs() < 0.01);
    }

    #[test]
    fn best_effort_sensors_never_panic_and_populate_cpu_and_hdd_when_available() {
        let mut sampler = SensorSampler::new();
        let all = HardwareItems(
            HardwareItems::CPU
                | HardwareItems::GPU
                | HardwareItems::HDD
                | HardwareItems::MAINBOARD,
        );
        // Trigger background workers and give them a brief moment to complete first poll.
        let _ = sampler.sample_configured(all, "Core Average", "_Total", SensorBackend::Auto);
        std::thread::sleep(Duration::from_millis(1200));
        let readings =
            sampler.sample_configured(all, "Core Average", "_Total", SensorBackend::Auto);
        if let Some(t) = readings.cpu_temperature {
            assert!(is_valid_temp_c(t), "cpu temp out of range: {t}");
        }
        if let Some(t) = readings.gpu_temperature {
            assert!(is_valid_temp_c(t), "gpu temp out of range: {t}");
        }
        if let Some(t) = readings.hdd_temperature {
            assert!(is_valid_temp_c(t), "hdd temp out of range: {t}");
        }
        assert!(!readings.cpu_sensor_names.is_empty());
    }
}

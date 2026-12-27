use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use tm_core::HardwareItems;
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HMODULE};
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
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Variant::{
    VARIANT, VT_BSTR, VT_I2, VT_I4, VT_UI2, VT_UI4, VariantClear,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WbemLocator,
};
use windows::core::{BSTR, PCSTR, PCWSTR, s};

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SensorReadings {
    pub cpu_temperature: Option<f32>,
    pub gpu_temperature: Option<f32>,
    pub hdd_temperature: Option<f32>,
    pub main_board_temperature: Option<f32>,
    pub nvml_gpu_usage: Option<i32>,
}

/// Converts ACPI tenths-of-Kelvin reading to °C, returning `None` if out of plausible range.
#[inline]
pub fn tenths_kelvin_to_celsius(tenths_kelvin: u32) -> Option<f32> {
    if tenths_kelvin == 0 {
        return None;
    }
    let c = (tenths_kelvin as f32 / 10.0) - 273.15;
    if c.is_finite() && c > 0.0 && c <= 150.0 {
        Some(c)
    } else {
        None
    }
}

// ============================================================================
// Dynamic NVML (nvml.dll) Loader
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

// Function pointers and HMODULE are thread-safe to retain for lifetime of NvmlClient.
unsafe impl Send for NvmlClient {}

impl NvmlClient {
    fn try_load() -> Option<Self> {
        let module = load_nvml_library()?;
        unsafe {
            let init = get_proc::<NvmlInitV2Fn>(module, s!("nvmlInit_v2"))?;
            let shutdown = get_proc::<NvmlShutdownFn>(module, s!("nvmlShutdown"))?;
            let get_handle =
                get_proc::<NvmlDeviceGetHandleByIndexV2Fn>(module, s!("nvmlDeviceGetHandleByIndex_v2"))?;
            let get_temp =
                get_proc::<NvmlDeviceGetTemperatureFn>(module, s!("nvmlDeviceGetTemperature"))?;
            let get_count = get_proc::<NvmlDeviceGetCountV2Fn>(module, s!("nvmlDeviceGetCount_v2"));
            let get_util =
                get_proc::<NvmlDeviceGetUtilizationRatesFn>(module, s!("nvmlDeviceGetUtilizationRates"));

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
// Disk / NVMe Temperature via Storage Query IOCTL
// ============================================================================

pub fn query_storage_temperatures() -> Option<f32> {
    let mut max_temp: Option<f32> = None;
    for drive_idx in 0..8u32 {
        if let Some(temp) = query_single_drive_temperature(drive_idx) {
            max_temp = Some(max_temp.map_or(temp, |prev| prev.max(temp)));
        }
    }
    max_temp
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

    // Allocate enough space for descriptor + multiple temperature entries.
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
// Background WMI Thermal Zone Poller (MSAcpi_ThermalZoneTemperature)
// ============================================================================

#[derive(Copy, Clone, Debug, Default)]
struct WmiThermalSnapshot {
    cpu_temp: Option<f32>,
    mainboard_temp: Option<f32>,
}

struct WmiThermalWorker {
    latest: Arc<Mutex<WmiThermalSnapshot>>,
    trigger_tx: mpsc::SyncSender<()>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    last_trigger: Instant,
    min_interval: Duration,
}

impl WmiThermalWorker {
    fn spawn() -> Self {
        let latest = Arc::new(Mutex::new(WmiThermalSnapshot::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (trigger_tx, trigger_rx) = mpsc::sync_channel::<()>(1);

        let latest_bg = Arc::clone(&latest);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("tm-wmi-thermal".to_string())
            .spawn(move || {
                wmi_worker_loop(latest_bg, trigger_rx, stop_bg);
            })
            .ok();

        // Kick an immediate initial query in the background.
        let _ = trigger_tx.try_send(());

        Self {
            latest,
            trigger_tx,
            stop,
            handle,
            last_trigger: Instant::now(),
            min_interval: Duration::from_secs(2),
        }
    }

    /// Non-blocking snapshot + throttled async refresh request.
    fn poll_nonblocking(&mut self) -> WmiThermalSnapshot {
        if self.last_trigger.elapsed() >= self.min_interval {
            let _ = self.trigger_tx.try_send(());
            self.last_trigger = Instant::now();
        }
        self.latest.lock().map(|g| *g).unwrap_or_default()
    }
}

impl Drop for WmiThermalWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.trigger_tx.try_send(());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn wmi_worker_loop(
    latest: Arc<Mutex<WmiThermalSnapshot>>,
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

    let services = connect_wmi_root_wmi();

    while !stop.load(Ordering::Relaxed) {
        if let Some(ref svc) = services {
            let snapshot = query_wmi_thermal_zones(svc);
            if let Ok(mut guard) = latest.lock() {
                *guard = snapshot;
            }
        }
        match trigger_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(services);
    unsafe { CoUninitialize() };
}

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

fn connect_wmi_root_wmi() -> Option<windows::Win32::System::Wmi::IWbemServices> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let ns = BSTR::from(r"ROOT\WMI");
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

fn query_wmi_thermal_zones(svc: &windows::Win32::System::Wmi::IWbemServices) -> WmiThermalSnapshot {
    let mut out = WmiThermalSnapshot::default();
    let lang = BSTR::from("WQL");
    let query = BSTR::from("SELECT CurrentTemperature, InstanceName FROM MSAcpi_ThermalZoneTemperature");

    let enumerator = unsafe {
        svc.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    };
    let Ok(enumerator) = enumerator else {
        return out;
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
                out.cpu_temp = Some(out.cpu_temp.map_or(c, |p| p.max(c)));
            } else {
                out.mainboard_temp = Some(out.mainboard_temp.map_or(c, |p| p.max(c)));
            }
        }
    }

    out
}

fn read_wmi_u32(obj: &IWbemClassObject, prop_name: &str) -> Option<u32> {
    let wide: Vec<u16> = std::ffi::OsStr::new(prop_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut var = VARIANT::default();
    let hr = unsafe {
        obj.Get(
            PCWSTR::from_raw(wide.as_ptr()),
            0,
            &mut var,
            None,
            None,
        )
    };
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

fn read_wmi_string(obj: &IWbemClassObject, prop_name: &str) -> Option<String> {
    let wide: Vec<u16> = std::ffi::OsStr::new(prop_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut var = VARIANT::default();
    let hr = unsafe {
        obj.Get(
            PCWSTR::from_raw(wide.as_ptr()),
            0,
            &mut var,
            None,
            None,
        )
    };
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
// Unified Best-Effort Sensor Sampler
// ============================================================================

pub struct SensorSampler {
    nvml: Option<NvmlClient>,
    wmi: Option<WmiThermalWorker>,
    last_hdd_probe: Option<(Instant, Option<f32>)>,
}

impl SensorSampler {
    pub fn new() -> Self {
        Self {
            nvml: NvmlClient::try_load(),
            wmi: None,
            last_hdd_probe: None,
        }
    }

    pub fn sample(&mut self, hardware_items: HardwareItems) -> SensorReadings {
        let mut readings = SensorReadings::default();

        if hardware_items.is_enabled(HardwareItems::GPU)
            && let Some(ref nvml) = self.nvml
        {
            let (temp, util) = nvml.query();
            readings.gpu_temperature = temp;
            readings.nvml_gpu_usage = util;
        }

        if hardware_items.is_enabled(HardwareItems::HDD) {
            let needs_refresh = match self.last_hdd_probe {
                None => true,
                Some((ts, _)) => ts.elapsed() >= Duration::from_secs(2),
            };
            if needs_refresh {
                let temp = query_storage_temperatures();
                self.last_hdd_probe = Some((Instant::now(), temp));
            }
            readings.hdd_temperature = self.last_hdd_probe.and_then(|(_, t)| t);
        }

        if hardware_items.is_enabled(HardwareItems::CPU)
            || hardware_items.is_enabled(HardwareItems::MAINBOARD)
        {
            if self.wmi.is_none() {
                self.wmi = Some(WmiThermalWorker::spawn());
            }
            if let Some(ref mut wmi) = self.wmi {
                let wmi_snap = wmi.poll_nonblocking();
                if hardware_items.is_enabled(HardwareItems::CPU) {
                    readings.cpu_temperature = wmi_snap.cpu_temp;
                }
                if hardware_items.is_enabled(HardwareItems::MAINBOARD) {
                    readings.main_board_temperature = wmi_snap.mainboard_temp;
                }
            }
        }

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
    fn acpi_tenths_kelvin_conversion() {
        assert_eq!(tenths_kelvin_to_celsius(0), None);
        // 3132 tenths of Kelvin = 313.2 K = 40.05 °C
        let c = tenths_kelvin_to_celsius(3132).unwrap();
        assert!((c - 40.05).abs() < 0.01);
        assert_eq!(tenths_kelvin_to_celsius(2000), None); // -73.15 °C invalid
        assert_eq!(tenths_kelvin_to_celsius(5000), None); // 226.85 °C invalid
    }

    #[test]
    fn best_effort_sensors_never_panic() {
        let mut sampler = SensorSampler::new();
        let all = HardwareItems(
            HardwareItems::CPU
                | HardwareItems::GPU
                | HardwareItems::HDD
                | HardwareItems::MAINBOARD,
        );
        let readings = sampler.sample(all);
        if let Some(t) = readings.gpu_temperature {
            assert!(t > 0.0 && t <= 150.0);
        }
        if let Some(t) = readings.hdd_temperature {
            assert!(t > 0.0 && t <= 150.0);
        }
    }
}

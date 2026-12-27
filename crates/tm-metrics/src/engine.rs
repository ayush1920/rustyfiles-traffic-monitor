use crate::cpu::CpuSampler;
use crate::disk::DiskSampler;
use crate::gpu::GpuSampler;
use crate::memory::query_memory_stats;
use crate::network::{
    AdapterConnectionDetail, AdapterSelectionMode, NetworkTracker, discover_adapters,
};
use crate::sensors::SensorSampler;
use chrono::{Local, NaiveDate};
use std::sync::{
    Arc, Condvar, Mutex, RwLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tm_config::AppConfig;
use tm_core::{
    AdapterInfo, AlertConfig, AlertEvaluator, AlertEvent, CpuMethod, HardwareItems, MonitorSnapshot,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetricsConfig {
    pub monitor_time_span_ms: u32,
    pub cpu_method: CpuMethod,
    pub hard_disk_name: String,
    pub hardware_items: HardwareItems,
    pub show_all_interface: bool,
    pub hidden_connections: Vec<String>,
    pub selection_mode: AdapterSelectionMode,
    pub alert_config: AlertConfig,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            monitor_time_span_ms: 1000,
            cpu_method: CpuMethod::Pdh,
            hard_disk_name: "_Total".to_string(),
            hardware_items: HardwareItems(HardwareItems::CPU),
            show_all_interface: false,
            hidden_connections: Vec::new(),
            selection_mode: AdapterSelectionMode::AutoSelect,
            alert_config: AlertConfig::default(),
        }
    }
}

impl MetricsConfig {
    pub fn from_app_config(cfg: &AppConfig) -> Self {
        let selection_mode = if cfg.connection.select_all && !cfg.general.show_all_interface {
            AdapterSelectionMode::SelectAll
        } else if cfg.connection.auto_select || cfg.connection.connection_name.is_empty() {
            AdapterSelectionMode::AutoSelect
        } else {
            AdapterSelectionMode::Single(cfg.connection.connection_name.clone())
        };

        Self {
            monitor_time_span_ms: cfg.general.monitor_time_span_ms.clamp(200, 30_000),
            cpu_method: cfg.general.cpu_method,
            hard_disk_name: cfg.general.hard_disk_name.clone(),
            hardware_items: cfg.hardware_items(),
            show_all_interface: cfg.general.show_all_interface,
            hidden_connections: cfg.general.connections_hide.clone(),
            selection_mode,
            alert_config: cfg.alerts.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetricsUpdate {
    pub snapshot: MonitorSnapshot,
    pub adapters: Vec<AdapterInfo>,
    pub connection_details: Vec<AdapterConnectionDetail>,
    pub alerts: Vec<AlertEvent>,
    pub disk_names: Vec<String>,
    pub delta_up_bytes: u64,
    pub delta_down_bytes: u64,
}

/// Synchronous metrics acquisition engine (also safe to drive deterministically in tests).
pub struct MetricsEngine {
    config: MetricsConfig,
    network: NetworkTracker,
    cpu: CpuSampler,
    disk: DiskSampler,
    gpu: GpuSampler,
    sensors: SensorSampler,
    alerts: AlertEvaluator,
    started_at: Instant,
    last_poll_at: Option<Instant>,
    current_date: NaiveDate,
    today_up_bytes: u64,
    today_down_bytes: u64,
}

impl MetricsEngine {
    pub fn new(config: MetricsConfig) -> Self {
        Self::with_initial_today_bytes(config, 0, 0)
    }

    pub fn with_initial_today_bytes(
        mut config: MetricsConfig,
        today_up_bytes: u64,
        today_down_bytes: u64,
    ) -> Self {
        config.monitor_time_span_ms = config.monitor_time_span_ms.clamp(200, 30_000);
        Self {
            config,
            network: NetworkTracker::new(),
            cpu: CpuSampler::new(),
            disk: DiskSampler::new(),
            gpu: GpuSampler::new(),
            sensors: SensorSampler::new(),
            alerts: AlertEvaluator::new(),
            started_at: Instant::now(),
            last_poll_at: None,
            current_date: Local::now().date_naive(),
            today_up_bytes,
            today_down_bytes,
        }
    }

    pub fn config(&self) -> &MetricsConfig {
        &self.config
    }

    pub fn update_config(&mut self, mut config: MetricsConfig) {
        config.monitor_time_span_ms = config.monitor_time_span_ms.clamp(200, 30_000);
        self.config = config;
    }

    pub fn set_today_bytes(&mut self, today_up_bytes: u64, today_down_bytes: u64) {
        self.today_up_bytes = today_up_bytes;
        self.today_down_bytes = today_down_bytes;
    }

    pub fn disk_names(&self) -> &[String] {
        self.disk.disk_names()
    }

    pub fn poll_once(&mut self) -> MetricsUpdate {
        let now = Instant::now();
        let elapsed_ms = match self.last_poll_at {
            Some(prev) => now.saturating_duration_since(prev).as_millis().max(1) as u64,
            None => self.config.monitor_time_span_ms.max(1) as u64,
        };
        self.last_poll_at = Some(now);

        let today = Local::now().date_naive();
        if today != self.current_date {
            self.current_date = today;
            self.today_up_bytes = 0;
            self.today_down_bytes = 0;
            self.alerts.reset_daily_traffic();
        }

        let raw_adapters = discover_adapters();
        let net_sample = self.network.update_with_hidden(
            &raw_adapters,
            &self.config.selection_mode,
            self.config.show_all_interface,
            &self.config.hidden_connections,
            elapsed_ms,
        );

        self.today_up_bytes = self
            .today_up_bytes
            .saturating_add(net_sample.delta_up_bytes);
        self.today_down_bytes = self
            .today_down_bytes
            .saturating_add(net_sample.delta_down_bytes);

        let cpu_usage = self.cpu.sample_usage(self.config.cpu_method);
        let cpu_freq_ghz = self.cpu.sample_freq_ghz().unwrap_or(-1.0);

        let mem = query_memory_stats();
        let (memory_usage, used_memory_kb, total_memory_kb, available_memory_kb) = match mem {
            Some(m) => (m.usage_percent, m.used_kb, m.total_kb, m.available_kb),
            None => (-1, 0, 0, 0),
        };

        let hdd_usage = self
            .disk
            .sample_usage(&self.config.hard_disk_name)
            .unwrap_or(-1);
        let pdh_gpu_usage = self.gpu.sample_usage();
        let sensor_readings = self.sensors.sample(self.config.hardware_items);
        let gpu_usage = pdh_gpu_usage.or(sensor_readings.nvml_gpu_usage).unwrap_or(-1);

        let snapshot = MonitorSnapshot {
            up_speed_bps: net_sample.up_speed_bps,
            down_speed_bps: net_sample.down_speed_bps,
            today_up_bytes: self.today_up_bytes,
            today_down_bytes: self.today_down_bytes,
            cpu_usage,
            memory_usage,
            used_memory_kb,
            total_memory_kb,
            available_memory_kb,
            gpu_usage,
            hdd_usage,
            cpu_temperature: sensor_readings.cpu_temperature.unwrap_or(-1.0),
            gpu_temperature: sensor_readings.gpu_temperature.unwrap_or(-1.0),
            hdd_temperature: sensor_readings.hdd_temperature.unwrap_or(-1.0),
            main_board_temperature: sensor_readings.main_board_temperature.unwrap_or(-1.0),
            cpu_freq_ghz,
            active_adapter_name: net_sample.active_adapter_name.clone(),
            adapters: net_sample.adapters.clone(),
            sample_interval_ms: elapsed_ms.min(u32::MAX as u64) as u32,
        };

        let elapsed_secs = now.saturating_duration_since(self.started_at).as_secs();
        let alerts = self
            .alerts
            .evaluate(&self.config.alert_config, &snapshot, elapsed_secs);

        MetricsUpdate {
            snapshot,
            adapters: net_sample.adapters,
            connection_details: net_sample.connection_details,
            alerts,
            disk_names: self.disk.disk_names().to_vec(),
            delta_up_bytes: net_sample.delta_up_bytes,
            delta_down_bytes: net_sample.delta_down_bytes,
        }
    }
}

/// Background polling engine publishing `MetricsUpdate` snapshots on a configurable interval.
pub struct MetricsPoller {
    shared_config: Arc<RwLock<MetricsConfig>>,
    latest: Arc<RwLock<MetricsUpdate>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MetricsPoller {
    pub fn start(config: MetricsConfig) -> Self {
        Self::start_internal(config, 0, 0, None)
    }

    pub fn start_with_callback<F>(config: MetricsConfig, on_update: F) -> Self
    where
        F: Fn(&MetricsUpdate) + Send + Sync + 'static,
    {
        Self::start_internal(config, 0, 0, Some(Box::new(on_update)))
    }

    pub fn start_with_initial_today<F>(
        config: MetricsConfig,
        today_up_bytes: u64,
        today_down_bytes: u64,
        on_update: Option<Box<dyn Fn(&MetricsUpdate) + Send + Sync>>,
    ) -> Self {
        Self::start_internal(config, today_up_bytes, today_down_bytes, on_update)
    }

    fn start_internal(
        config: MetricsConfig,
        today_up_bytes: u64,
        today_down_bytes: u64,
        on_update: Option<Box<dyn Fn(&MetricsUpdate) + Send + Sync>>,
    ) -> Self {
        let mut engine =
            MetricsEngine::with_initial_today_bytes(config.clone(), today_up_bytes, today_down_bytes);
        let initial = engine.poll_once();
        if let Some(ref cb) = on_update {
            cb(&initial);
        }

        let shared_config = Arc::new(RwLock::new(config));
        let latest = Arc::new(RwLock::new(initial));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let cfg_bg = Arc::clone(&shared_config);
        let latest_bg = Arc::clone(&latest);
        let wake_bg = Arc::clone(&wake);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("tm-metrics-poller".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    let interval_ms = {
                        let cfg = cfg_bg.read().expect("metrics config lock poisoned");
                        engine.update_config(cfg.clone());
                        cfg.monitor_time_span_ms.clamp(200, 30_000)
                    };

                    let (lock, cvar) = &*wake_bg;
                    let mut triggered = lock.lock().expect("wake mutex poisoned");
                    if !*triggered && !stop_bg.load(Ordering::Relaxed) {
                        let (guard, _) = cvar
                            .wait_timeout(triggered, Duration::from_millis(interval_ms as u64))
                            .expect("wake condvar poisoned");
                        triggered = guard;
                    }
                    *triggered = false;
                    drop(triggered);

                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }

                    {
                        let cfg = cfg_bg.read().expect("metrics config lock poisoned");
                        engine.update_config(cfg.clone());
                    }

                    let update = engine.poll_once();
                    if let Ok(mut guard) = latest_bg.write() {
                        *guard = update.clone();
                    }
                    if let Some(ref cb) = on_update {
                        cb(&update);
                    }
                }
            })
            .expect("failed to spawn tm-metrics-poller thread");

        Self {
            shared_config,
            latest,
            wake,
            stop,
            handle: Some(handle),
        }
    }

    pub fn latest(&self) -> MetricsUpdate {
        self.latest
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn latest_snapshot(&self) -> MonitorSnapshot {
        self.latest
            .read()
            .map(|g| g.snapshot.clone())
            .unwrap_or_default()
    }

    pub fn update_config(&self, config: MetricsConfig) {
        if let Ok(mut guard) = self.shared_config.write() {
            *guard = config;
        }
        self.trigger_poll();
    }

    pub fn trigger_poll(&self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.trigger_poll();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MetricsPoller {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn metrics_config_maps_app_config() {
        let mut app_cfg = AppConfig::default();
        app_cfg.connection.select_all = true;
        app_cfg.connection.auto_select = false;
        app_cfg.general.show_all_interface = false;
        app_cfg.general.connections_hide = vec!["Hidden NIC".to_string()];
        let mc = MetricsConfig::from_app_config(&app_cfg);
        assert_eq!(mc.selection_mode, AdapterSelectionMode::SelectAll);
        assert_eq!(mc.hidden_connections, vec!["Hidden NIC".to_string()]);

        app_cfg.general.show_all_interface = true;
        app_cfg.connection.auto_select = false;
        app_cfg.connection.connection_name = "Intel Wi-Fi".to_string();
        let mc2 = MetricsConfig::from_app_config(&app_cfg);
        assert_eq!(
            mc2.selection_mode,
            AdapterSelectionMode::Single("Intel Wi-Fi".to_string())
        );
        assert_eq!(mc2.hidden_connections, vec!["Hidden NIC".to_string()]);
    }

    #[test]
    fn live_windows_engine_and_poller_smoke_test() {
        let cfg = MetricsConfig {
            monitor_time_span_ms: 250,
            hardware_items: HardwareItems(
                HardwareItems::CPU
                    | HardwareItems::GPU
                    | HardwareItems::HDD
                    | HardwareItems::MAINBOARD,
            ),
            ..Default::default()
        };

        let mut engine = MetricsEngine::new(cfg.clone());
        let mut updates = Vec::new();
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(220));
            updates.push(engine.poll_once());
        }

        let last = updates.last().expect("at least 3 updates");
        assert!(!last.adapters.is_empty(), "expected live network adapters");
        assert!(!last.connection_details.is_empty());
        assert!((0..=100).contains(&last.snapshot.cpu_usage));
        assert!((0..=100).contains(&last.snapshot.memory_usage));
        assert!(last.snapshot.total_memory_kb > 0);
        assert!(last.snapshot.used_memory_kb <= last.snapshot.total_memory_kb);
        // Disk PDH counter should be available on standard Windows hosts
        assert!(
            (-1..=100).contains(&last.snapshot.hdd_usage),
            "hdd_usage out of range: {}",
            last.snapshot.hdd_usage
        );
        assert!(
            (-1..=100).contains(&last.snapshot.gpu_usage),
            "gpu_usage out of range: {}",
            last.snapshot.gpu_usage
        );

        // Background poller test
        let ticks = Arc::new(AtomicUsize::new(0));
        let ticks_cb = Arc::clone(&ticks);
        let mut poller = MetricsPoller::start_with_callback(cfg, move |_upd| {
            ticks_cb.fetch_add(1, Ordering::Relaxed);
        });
        std::thread::sleep(Duration::from_millis(600));
        let snap = poller.latest_snapshot();
        assert!(snap.total_memory_kb > 0);
        assert!(ticks.load(Ordering::Relaxed) >= 2);
        poller.stop();
    }
}

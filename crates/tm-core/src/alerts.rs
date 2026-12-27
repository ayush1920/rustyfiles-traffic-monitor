use crate::display::MonitorSnapshot;
use crate::format::data_size_to_string_simple;
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficTipUnit {
    #[default]
    Mb = 0,
    Gb = 1,
}

impl TrafficTipUnit {
    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Gb,
            _ => Self::Mb,
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn multiplier_bytes(self) -> u64 {
        match self {
            Self::Mb => 1024 * 1024,
            Self::Gb => 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyTipSettings {
    pub enable: bool,
    pub tip_value: i32,
}

impl NotifyTipSettings {
    pub const fn with_default(tip_value: i32) -> Self {
        Self {
            enable: false,
            tip_value,
        }
    }
}

impl Default for NotifyTipSettings {
    fn default() -> Self {
        Self::with_default(80)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertConfig {
    pub notify_interval_secs: u64,
    pub traffic_tip_enable: bool,
    pub traffic_tip_value: i32,
    pub traffic_tip_unit: TrafficTipUnit,
    pub memory_usage_tip: NotifyTipSettings,
    pub cpu_temp_tip: NotifyTipSettings,
    pub gpu_temp_tip: NotifyTipSettings,
    pub hdd_temp_tip: NotifyTipSettings,
    pub mainboard_temp_tip: NotifyTipSettings,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            notify_interval_secs: 60,
            traffic_tip_enable: false,
            traffic_tip_value: 200,
            traffic_tip_unit: TrafficTipUnit::Mb,
            memory_usage_tip: NotifyTipSettings::with_default(80),
            cpu_temp_tip: NotifyTipSettings::with_default(80),
            gpu_temp_tip: NotifyTipSettings::with_default(80),
            hdd_temp_tip: NotifyTipSettings::with_default(80),
            mainboard_temp_tip: NotifyTipSettings::with_default(80),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AlertKind {
    MemoryUsage,
    CpuTemperature,
    GpuTemperature,
    HddTemperature,
    MainboardTemperature,
    TodayTraffic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertEvent {
    pub kind: AlertKind,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
struct ThresholdChannelState {
    last_value: i32,
    last_notified_at_secs: Option<u64>,
}

impl ThresholdChannelState {
    fn evaluate(
        &mut self,
        cfg: &NotifyTipSettings,
        current_value: i32,
        now_secs: u64,
        cooldown_secs: u64,
    ) -> bool {
        if !cfg.enable || current_value < 0 {
            return false;
        }
        let cooldown_elapsed = match self.last_notified_at_secs {
            None => true,
            Some(prev) => now_secs.saturating_sub(prev) > cooldown_secs,
        };
        let crossed = self.last_value < cfg.tip_value && current_value >= cfg.tip_value;
        self.last_value = current_value;
        if crossed && cooldown_elapsed {
            self.last_notified_at_secs = Some(now_secs);
            true
        } else {
            false
        }
    }
}

/// Evaluates `notify_tip` threshold rules with `notify_interval` cooldown state
/// matching `TrafficMonitorDlg.cpp`.
#[derive(Clone, Debug, Default)]
pub struct AlertEvaluator {
    memory: ThresholdChannelState,
    cpu_temp: ThresholdChannelState,
    gpu_temp: ThresholdChannelState,
    hdd_temp: ThresholdChannelState,
    mainboard_temp: ThresholdChannelState,
    last_today_traffic_bytes: u64,
}

impl AlertEvaluator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_daily_traffic(&mut self) {
        self.last_today_traffic_bytes = 0;
    }

    /// Evaluates a `MonitorSnapshot` at `elapsed_secs` (monotonic seconds since start).
    pub fn evaluate(
        &mut self,
        cfg: &AlertConfig,
        snapshot: &MonitorSnapshot,
        elapsed_secs: u64,
    ) -> Vec<AlertEvent> {
        let mut events = Vec::new();
        let cooldown = cfg.notify_interval_secs;

        if self.memory.evaluate(
            &cfg.memory_usage_tip,
            snapshot.memory_usage,
            elapsed_secs,
            cooldown,
        ) {
            events.push(AlertEvent {
                kind: AlertKind::MemoryUsage,
                title: "TrafficMonitor Notification".to_string(),
                message: format!("Memory usage exceeded {}%!", snapshot.memory_usage),
            });
        }

        let eval_temp = |state: &mut ThresholdChannelState,
                         tip: &NotifyTipSettings,
                         temp_c: f32,
                         kind: AlertKind,
                         label: &str,
                         events: &mut Vec<AlertEvent>| {
            if temp_c <= 0.0 {
                return;
            }
            let val = temp_c as i32;
            if state.evaluate(tip, val, elapsed_secs, cooldown) {
                events.push(AlertEvent {
                    kind,
                    title: "TrafficMonitor Notification".to_string(),
                    message: format!("{label} temperature exceeded {val}°C!"),
                });
            }
        };

        eval_temp(
            &mut self.cpu_temp,
            &cfg.cpu_temp_tip,
            snapshot.cpu_temperature,
            AlertKind::CpuTemperature,
            "CPU",
            &mut events,
        );
        eval_temp(
            &mut self.gpu_temp,
            &cfg.gpu_temp_tip,
            snapshot.gpu_temperature,
            AlertKind::GpuTemperature,
            "GPU",
            &mut events,
        );
        eval_temp(
            &mut self.hdd_temp,
            &cfg.hdd_temp_tip,
            snapshot.hdd_temperature,
            AlertKind::HddTemperature,
            "HDD",
            &mut events,
        );
        eval_temp(
            &mut self.mainboard_temp,
            &cfg.mainboard_temp_tip,
            snapshot.main_board_temperature,
            AlertKind::MainboardTemperature,
            "Mainboard",
            &mut events,
        );

        if cfg.traffic_tip_enable && cfg.traffic_tip_value > 0 {
            let threshold_bytes = (cfg.traffic_tip_value as u64)
                .saturating_mul(cfg.traffic_tip_unit.multiplier_bytes());
            let today_bytes = snapshot.today_total_bytes();
            if self.last_today_traffic_bytes < threshold_bytes && today_bytes >= threshold_bytes {
                events.push(AlertEvent {
                    kind: AlertKind::TodayTraffic,
                    title: "TrafficMonitor Notification".to_string(),
                    message: format!(
                        "Today's traffic exceeded {}!",
                        data_size_to_string_simple(today_bytes, true)
                    ),
                });
            }
            self.last_today_traffic_bytes = today_bytes;
        }

        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_edge_trigger_and_cooldown() {
        let mut cfg = AlertConfig::default();
        cfg.notify_interval_secs = 60;
        cfg.memory_usage_tip = NotifyTipSettings {
            enable: true,
            tip_value: 80,
        };
        cfg.cpu_temp_tip = NotifyTipSettings {
            enable: true,
            tip_value: 85,
        };
        cfg.traffic_tip_enable = true;
        cfg.traffic_tip_value = 100;
        cfg.traffic_tip_unit = TrafficTipUnit::Mb;

        let mut eval = AlertEvaluator::new();
        let snap_low = MonitorSnapshot {
            memory_usage: 50,
            cpu_temperature: 60.0,
            today_down_bytes: 50 * 1024 * 1024,
            ..Default::default()
        };
        assert!(eval.evaluate(&cfg, &snap_low, 1).is_empty());

        // Cross thresholds at t=10
        let snap_high = MonitorSnapshot {
            memory_usage: 85,
            cpu_temperature: 88.0,
            today_down_bytes: 110 * 1024 * 1024,
            ..Default::default()
        };
        let ev1 = eval.evaluate(&cfg, &snap_high, 10);
        assert_eq!(ev1.len(), 3);

        // Staying above does not re-fire
        assert!(eval.evaluate(&cfg, &snap_high, 20).is_empty());

        // Drop memory & temp below threshold while keeping today's traffic monotonic
        let mut snap_low_after = snap_low.clone();
        snap_low_after.today_down_bytes = 110 * 1024 * 1024;
        assert!(eval.evaluate(&cfg, &snap_low_after, 30).is_empty());
        let ev_suppressed = eval.evaluate(&cfg, &snap_high, 40);
        assert!(ev_suppressed.is_empty());

        // Drop below and cross again after cooldown (> 60s since t=10, i.e., t=75) -> fires!
        assert!(eval.evaluate(&cfg, &snap_low_after, 70).is_empty());
        let ev_after = eval.evaluate(&cfg, &snap_high, 75);
        assert_eq!(ev_after.len(), 2);

        // Date rollover resets daily traffic alert
        eval.reset_daily_traffic();
        let ev_next_day = eval.evaluate(&cfg, &snap_high, 80);
        assert_eq!(ev_next_day.len(), 1);
        assert_eq!(ev_next_day[0].kind, AlertKind::TodayTraffic);
    }
}

use crate::display::{
    DisplayItem, DriveSpaceDisplay, DriveSpaceInfo, MemoryDisplay, MonitorSnapshot,
    PublicFormatSettings, SpeedUnit,
};

/// Exact port of `CCommon::DataSizeToString(unsigned long long size, const PublicSettingData& cfg)`.
pub fn data_size_to_string(size: u64, cfg: &PublicFormatSettings) -> String {
    let scaled = if cfg.unit_byte {
        size
    } else {
        size.saturating_mul(8)
    };
    let val_f32 = scaled as f32;

    let (value_str, unit_str) = match cfg.speed_unit {
        SpeedUnit::Auto => {
            if cfg.speed_short_mode {
                if scaled < 1024 * 10 {
                    (format!("{:.1}", val_f32 / 1024.0), "K")
                } else if scaled < 1024 * 1000 {
                    (format!("{:.0}", val_f32 / 1024.0), "K")
                } else if scaled < 1024 * 1024 * 1000 {
                    (format!("{:.1}", val_f32 / 1024.0 / 1024.0), "M")
                } else {
                    (format!("{:.2}", val_f32 / 1024.0 / 1024.0 / 1024.0), "G")
                }
            } else if scaled < 1024 * 10 {
                (format!("{:.2}", val_f32 / 1024.0), "KB")
            } else if scaled < 1024 * 1000 {
                (format!("{:.1}", val_f32 / 1024.0), "KB")
            } else if scaled < 1024 * 1024 * 1000 {
                (format!("{:.2}", val_f32 / 1024.0 / 1024.0), "MB")
            } else {
                (format!("{:.2}", val_f32 / 1024.0 / 1024.0 / 1024.0), "GB")
            }
        }
        SpeedUnit::KBps => {
            let v = if cfg.speed_short_mode {
                if scaled < 1024 * 10 {
                    format!("{:.1}", val_f32 / 1024.0)
                } else {
                    format!("{:.0}", val_f32 / 1024.0)
                }
            } else if scaled < 1024 * 10 {
                format!("{:.2}", val_f32 / 1024.0)
            } else {
                format!("{:.1}", val_f32 / 1024.0)
            };
            let u = if cfg.hide_unit {
                ""
            } else if cfg.speed_short_mode {
                "K"
            } else {
                "KB"
            };
            (v, u)
        }
        SpeedUnit::MBps => {
            let v = if cfg.speed_short_mode {
                format!("{:.1}", val_f32 / 1024.0 / 1024.0)
            } else {
                format!("{:.2}", val_f32 / 1024.0 / 1024.0)
            };
            let u = if cfg.hide_unit {
                ""
            } else if cfg.speed_short_mode {
                "M"
            } else {
                "MB"
            };
            (v, u)
        }
    };

    let mut out = if cfg.separate_value_unit_with_space && !cfg.hide_unit {
        format!("{value_str} {unit_str}")
    } else {
        format!("{value_str}{unit_str}")
    };

    if !cfg.unit_byte {
        if cfg.speed_short_mode && !cfg.hide_unit {
            out.push('b');
        } else {
            out = out.replace('B', "b");
        }
    }

    out
}

/// Formats a network speed in bytes/sec with `/s` suffix matching `CommonDisplayItem::GetItemValueText`.
pub fn format_speed(bytes_per_sec: u64, cfg: &PublicFormatSettings) -> String {
    let mut s = data_size_to_string(bytes_per_sec, cfg);
    if !cfg.hide_unit || cfg.speed_unit == SpeedUnit::Auto {
        s.push_str("/s");
    }
    s
}

/// Exact port of `CCommon::DataSizeToString(unsigned long long size, bool with_space)`.
pub fn data_size_to_string_simple(size: u64, with_space: bool) -> String {
    let val = size as f64;
    let mut s = if size < 1024 * 10 {
        format!("{:.2} KB", val / 1024.0)
    } else if size < 1024 * 1024 {
        format!("{:.1} KB", val / 1024.0)
    } else if size < 1024 * 1024 * 1024 {
        format!("{:.2} MB", val / 1024.0 / 1024.0)
    } else if size < 1024u64 * 1024 * 1024 * 1024 {
        format!("{:.2} GB", val / 1024.0 / 1024.0 / 1024.0)
    } else {
        format!("{:.2} TB", val / 1024.0 / 1024.0 / 1024.0 / 1024.0)
    };
    if !with_space {
        s.retain(|c| c != ' ');
    }
    s
}

/// Exact port of `CCommon::TemperatureToString`.
pub fn temperature_to_string(temperature: f32, cfg: &PublicFormatSettings) -> String {
    let mut out = if temperature <= 0.0 {
        "--".to_string()
    } else {
        format!("{}", temperature as i32)
    };
    if cfg.separate_value_unit_with_space {
        out.push(' ');
    }
    out.push_str("°C");
    out
}

/// Exact port of `CCommon::UsageToString`.
pub fn usage_to_string(usage: i32, cfg: &PublicFormatSettings) -> String {
    let mut out = if usage < 0 {
        "--".to_string()
    } else {
        format!("{usage}")
    };
    if !cfg.hide_percent {
        if cfg.separate_value_unit_with_space {
            out.push(' ');
        }
        out.push('%');
    }
    out
}

/// Exact port of `CCommon::FreqToString`.
pub fn freq_to_string(freq_ghz: f32, cfg: &PublicFormatSettings) -> String {
    let mut out = if freq_ghz < 0.0 {
        "--".to_string()
    } else {
        format!("{freq_ghz:.2}")
    };
    if cfg.separate_value_unit_with_space {
        out.push(' ');
    }
    out.push_str("GHz");
    out
}

/// Exact port of `CCommon::KBytesToString`.
pub fn kbytes_to_string(kb_size: u64) -> String {
    let val = kb_size as f64;
    if kb_size < 1024 {
        format!("{kb_size} KB")
    } else if kb_size < 1024 * 1024 {
        format!("{:.2} MB", val / 1024.0)
    } else if kb_size < 1024 * 1024 * 1024 {
        format!("{:.2} GB", val / 1024.0 / 1024.0)
    } else {
        format!("{:.2} TB", val / 1024.0 / 1024.0 / 1024.0)
    }
}

/// Formats a compact GB/TB byte size for drive capacity readouts (e.g. `342 GB`, `1.2 TB`).
pub fn format_capacity_compact(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= 10.0 * GB {
        format!("{:.0} GB", b / GB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else {
        format!("{:.0} MB", b / (1024.0 * 1024.0))
    }
}

/// Formats a single logical drive's storage usage according to `DriveSpaceDisplay`.
pub fn format_drive_space_value(
    drive: &DriveSpaceInfo,
    mode: DriveSpaceDisplay,
    cfg: &PublicFormatSettings,
) -> String {
    match mode {
        DriveSpaceDisplay::Percentage => usage_to_string(i32::from(drive.used_percent), cfg),
        DriveSpaceDisplay::UsedTotal => {
            const GB: f64 = 1024.0 * 1024.0 * 1024.0;
            const TB: f64 = GB * 1024.0;
            if drive.total_bytes as f64 >= TB {
                format!(
                    "{:.1}/{:.1}T",
                    drive.used_bytes as f64 / TB,
                    drive.total_bytes as f64 / TB
                )
            } else {
                format!(
                    "{:.0}/{:.0}G",
                    drive.used_bytes as f64 / GB,
                    drive.total_bytes as f64 / GB
                )
            }
        }
        DriveSpaceDisplay::FreeSpace => format!("{} free", format_capacity_compact(drive.free_bytes)),
    }
}

/// Exact port of `CommonDisplayItem::GetItemValueText(bool is_main_window)` for built-in items.
pub fn format_item_value(
    item: DisplayItem,
    snapshot: &MonitorSnapshot,
    cfg: &PublicFormatSettings,
    is_main_window: bool,
    swap_up_down: bool,
) -> String {
    match item {
        DisplayItem::Up | DisplayItem::Down | DisplayItem::TotalSpeed => {
            let mut in_speed = format_speed(snapshot.down_speed_bps, cfg);
            let mut out_speed = format_speed(snapshot.up_speed_bps, cfg);
            if is_main_window && swap_up_down {
                std::mem::swap(&mut in_speed, &mut out_speed);
            }
            match item {
                DisplayItem::Up => out_speed,
                DisplayItem::Down => in_speed,
                DisplayItem::TotalSpeed => format_speed(snapshot.total_speed_bps(), cfg),
                _ => unreachable!(),
            }
        }
        DisplayItem::Cpu => usage_to_string(snapshot.cpu_usage, cfg),
        DisplayItem::Memory => match cfg.memory_display {
            MemoryDisplay::MemoryUsed => data_size_to_string_simple(
                snapshot.used_memory_kb.saturating_mul(1024),
                cfg.separate_value_unit_with_space,
            ),
            MemoryDisplay::MemoryAvailable => data_size_to_string_simple(
                snapshot
                    .total_memory_kb
                    .saturating_sub(snapshot.used_memory_kb)
                    .saturating_mul(1024),
                cfg.separate_value_unit_with_space,
            ),
            MemoryDisplay::UsagePercentage => usage_to_string(snapshot.memory_usage, cfg),
        },
        DisplayItem::GpuUsage => usage_to_string(snapshot.gpu_usage, cfg),
        DisplayItem::HddUsage => usage_to_string(snapshot.hdd_usage, cfg),
        DisplayItem::CpuTemp => temperature_to_string(snapshot.cpu_temperature, cfg),
        DisplayItem::GpuTemp => temperature_to_string(snapshot.gpu_temperature, cfg),
        DisplayItem::HddTemp => temperature_to_string(snapshot.hdd_temperature, cfg),
        DisplayItem::MainBoardTemp => temperature_to_string(snapshot.main_board_temperature, cfg),
        DisplayItem::CpuFreq => freq_to_string(snapshot.cpu_freq_ghz, cfg),
        DisplayItem::TodayTraffic => kbytes_to_string(snapshot.today_total_bytes() / 1024),
        DisplayItem::DriveSpace => {
            if let Some(d) = snapshot.drives.first() {
                format!(
                    "{} {}",
                    d.mount,
                    format_drive_space_value(d, DriveSpaceDisplay::Percentage, cfg)
                )
            } else {
                "--".to_string()
            }
        }
    }
}

/// Exact port of `CommonDisplayItem::GetItemValueSampleText(bool is_main_window)` for built-in items.
pub fn sample_value_text(
    item: DisplayItem,
    total_memory_kb: u64,
    cfg: &PublicFormatSettings,
    is_main_window: bool,
    digits_number: usize,
) -> String {
    if is_main_window {
        return match item {
            DisplayItem::Up => "88.8 KB/s",
            DisplayItem::Down => "88.9 KB/s",
            DisplayItem::TotalSpeed => "90 KB/s",
            DisplayItem::TodayTraffic => "100 MB",
            DisplayItem::Cpu => "50 %",
            DisplayItem::Memory => "51 %",
            DisplayItem::CpuTemp
            | DisplayItem::GpuTemp
            | DisplayItem::HddTemp
            | DisplayItem::MainBoardTemp => "40 °C",
            DisplayItem::CpuFreq => "1.0 GHz",
            DisplayItem::GpuUsage | DisplayItem::HddUsage => "99",
            DisplayItem::DriveSpace => "C: 72%",
        }
        .to_string();
    }

    match item {
        DisplayItem::Up | DisplayItem::Down | DisplayItem::TotalSpeed => {
            let digits: String = std::iter::repeat_n('8', digits_number.max(1)).collect();
            let hide_unit = cfg.hide_unit && cfg.speed_unit != SpeedUnit::Auto;
            let mut s = if cfg.speed_short_mode {
                if hide_unit {
                    format!("{digits}.")
                } else {
                    format!("{digits}.M/s")
                }
            } else if hide_unit {
                format!("{digits}.8")
            } else {
                format!("{digits}.8MB/s")
            };
            if !hide_unit && cfg.separate_value_unit_with_space {
                s.push(' ');
            }
            if cfg.speed_short_mode && !cfg.unit_byte && !cfg.hide_unit {
                s.push('b');
            }
            s
        }
        DisplayItem::Cpu | DisplayItem::Memory | DisplayItem::GpuUsage | DisplayItem::HddUsage => {
            if item == DisplayItem::Memory
                && matches!(
                    cfg.memory_display,
                    MemoryDisplay::MemoryUsed | MemoryDisplay::MemoryAvailable
                )
            {
                return data_size_to_string_simple(
                    total_memory_kb.saturating_mul(1024),
                    cfg.separate_value_unit_with_space,
                );
            }
            let mut s = "100".to_string();
            if !cfg.hide_percent {
                if cfg.separate_value_unit_with_space {
                    s.push_str(" %");
                } else {
                    s.push('%');
                }
            }
            s
        }
        DisplayItem::CpuTemp
        | DisplayItem::GpuTemp
        | DisplayItem::HddTemp
        | DisplayItem::MainBoardTemp => {
            if cfg.separate_value_unit_with_space {
                "99 °C".to_string()
            } else {
                "99°C".to_string()
            }
        }
        DisplayItem::CpuFreq => {
            if cfg.separate_value_unit_with_space {
                "1.00 GHz".to_string()
            } else {
                "1.00GHz".to_string()
            }
        }
        DisplayItem::TodayTraffic => {
            if cfg.separate_value_unit_with_space {
                "999.99 MB".to_string()
            } else {
                "999.99MB".to_string()
            }
        }
        DisplayItem::DriveSpace => "C: 100%".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_formatting_matches_common_cpp() {
        let mut cfg = PublicFormatSettings::default();
        assert_eq!(format_speed(0, &cfg), "0.00 KB/s");
        assert_eq!(format_speed(1024 * 5, &cfg), "5.00 KB/s");
        assert_eq!(format_speed(1024 * 500, &cfg), "500.0 KB/s");
        assert_eq!(format_speed(1024 * 1024 * 12, &cfg), "12.00 MB/s");

        // Short mode + space (legacy TrafficMonitor config.ini taskbar style)
        cfg.speed_short_mode = true;
        assert_eq!(format_speed(1024 * 5, &cfg), "5.0 K/s");
        assert_eq!(format_speed(1024 * 500, &cfg), "500 K/s");
        assert_eq!(format_speed(1024 * 1024 * 12, &cfg), "12.0 M/s");

        // Bits mode
        cfg.unit_byte = false;
        assert_eq!(format_speed(1024, &cfg), "8.0 Kb/s");
        cfg.speed_short_mode = false;
        assert_eq!(format_speed(1024, &cfg), "8.00 Kb/s");

        // Fixed KBps with hide_unit
        cfg.unit_byte = true;
        cfg.speed_unit = SpeedUnit::KBps;
        cfg.hide_unit = true;
        assert_eq!(format_speed(1024 * 50, &cfg), "50.0");

        // Fixed MBps without space
        cfg.speed_unit = SpeedUnit::MBps;
        cfg.hide_unit = false;
        cfg.separate_value_unit_with_space = false;
        assert_eq!(format_speed(1024 * 1024 * 2, &cfg), "2.00MB/s");
    }

    #[test]
    fn usage_temp_freq_kbytes_formatting() {
        let mut cfg = PublicFormatSettings::default();
        assert_eq!(usage_to_string(-1, &cfg), "-- %");
        assert_eq!(usage_to_string(42, &cfg), "42 %");
        cfg.hide_percent = true;
        assert_eq!(usage_to_string(42, &cfg), "42");
        assert_eq!(usage_to_string(-1, &cfg), "--");

        cfg.separate_value_unit_with_space = false;
        assert_eq!(temperature_to_string(0.0, &cfg), "--°C");
        assert_eq!(temperature_to_string(65.9, &cfg), "65°C");
        cfg.separate_value_unit_with_space = true;
        assert_eq!(temperature_to_string(65.9, &cfg), "65 °C");

        assert_eq!(freq_to_string(-1.0, &cfg), "-- GHz");
        assert_eq!(freq_to_string(3.456, &cfg), "3.46 GHz");

        assert_eq!(kbytes_to_string(512), "512 KB");
        assert_eq!(kbytes_to_string(2048), "2.00 MB");
        assert_eq!(kbytes_to_string(2 * 1024 * 1024), "2.00 GB");
        assert_eq!(kbytes_to_string(2 * 1024 * 1024 * 1024), "2.00 TB");
    }

    #[test]
    fn memory_display_modes() {
        let snap = MonitorSnapshot {
            memory_usage: 50,
            used_memory_kb: 8 * 1024 * 1024,
            total_memory_kb: 16 * 1024 * 1024,
            ..Default::default()
        };
        let mut cfg = PublicFormatSettings::default();
        assert_eq!(
            format_item_value(DisplayItem::Memory, &snap, &cfg, false, false),
            "50 %"
        );
        cfg.memory_display = MemoryDisplay::MemoryUsed;
        assert_eq!(
            format_item_value(DisplayItem::Memory, &snap, &cfg, false, false),
            "8.00 GB"
        );
        cfg.memory_display = MemoryDisplay::MemoryAvailable;
        cfg.separate_value_unit_with_space = false;
        assert_eq!(
            format_item_value(DisplayItem::Memory, &snap, &cfg, false, false),
            "8.00GB"
        );
    }
}

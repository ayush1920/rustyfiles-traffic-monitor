use serde::{Deserialize, Serialize};
use tm_config::{
    AppConfig, BucketPeriod, Options, PLATFORMS, ProviderFeatures, Source, provider_capability,
};
use tm_core::{
    CommonDisplayItem, DisplayItem, DriveSpaceInfo, MonitorSnapshot, format_capacity_compact,
    format_drive_space_value, format_item_value,
};

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub icon: String,
    pub label: String,
    pub value: String,
    pub timer: String,
    pub style: u8,
    pub pct: Option<u8>,
    pub dim: bool,
    pub fixed: bool,
    pub align: bool,
    #[serde(skip)]
    pub single_line: bool,
    pub span: u16,
}
impl Cell {
    pub fn text(&self) -> String {
        let symbol = if self.style == 3 { "● " } else { "" };
        let prefix = if self.icon.is_empty() {
            String::new()
        } else {
            format!("{} ", self.icon)
        };
        let sep = if self.timer.is_empty() {
            ""
        } else if self.style == 1 {
            " · "
        } else {
            " "
        };
        let bar = if self.style == 2 {
            format!(
                " {}",
                "▰".repeat(self.pct.unwrap_or_default().div_ceil(20) as usize)
            )
        } else {
            String::new()
        };
        let s = format!(
            "{symbol}{prefix}{} {}{bar}{sep}{}",
            self.label, self.value, self.timer
        );
        if self.style == 4 {
            format!("〔{}〕", s.trim())
        } else {
            s.trim().into()
        }
    }
    pub fn width(&self) -> usize {
        let label = self.label.chars().count() * 7;
        let timer = if self.timer.is_empty() {
            0
        } else {
            self.timer
                .chars()
                .count()
                .max(if self.align { 6 } else { 0 })
                * 7
                + 4
        };
        let n = self.value.chars().count();
        let value = if self.fixed || self.align {
            n.max(
                if self.pct.is_some()
                    || self.value.ends_with('%')
                    || self.value.chars().all(|c| c.is_ascii_digit())
                {
                    4
                } else {
                    8
                },
            )
        } else {
            n
        };
        10 + label
            + timer
            + value * 7
            + if self.icon.is_empty() { 0 } else { 16 }
            + match self.style {
                2 => 32,
                3 => 12,
                4 => 10,
                5 => 26,
                _ => 0,
            }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub v: u8,
    pub slot: u8,
    pub monitor: u32,
    pub width: u16,
    #[serde(default)]
    pub font: String,
    #[serde(default)]
    pub font_px: u8,
    pub rows: Vec<Vec<Cell>>,
    pub tip: String,
}
impl Frame {
    pub fn text(&self) -> String {
        self.rows
            .iter()
            .map(|r| r.iter().map(Cell::text).collect::<Vec<_>>().join("   "))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    pub key: String,
    pub label: String,
    pub period: BucketPeriod,
    pub remaining: Option<f64>,
    pub amounts: Option<(f64, f64)>,
    pub unlimited: bool,
    pub reset: Option<i64>,
}
#[derive(Clone, Debug, Default)]
pub struct Quota {
    pub id: String,
    pub title: String,
    pub buckets: Vec<Bucket>,
    pub updated: i64,
    pub status: String,
}
#[derive(Default, Clone, Debug)]
pub struct Smart {
    account: String,
    prev: [Option<f64>; 3],
    pub shown: u8,
    last_single: u8,
}
impl Smart {
    pub fn observe(&mut self, q: &Quota) {
        if self.account != q.id {
            *self = Self {
                account: q.id.clone(),
                ..Self::default()
            };
        }
        let mut available = 0;
        let mut dropping = 0;
        for (i, key) in ["g_5h", "c_5h", "a_wk"].iter().enumerate() {
            let next = q
                .buckets
                .iter()
                .find(|b| b.key == *key)
                .and_then(|b| b.remaining);
            if let Some(n) = next {
                available |= 1u8 << i;
                if self.prev[i].is_some_and(|p| p - n > 0.0001) {
                    dropping |= 1u8 << i;
                }
            }
            self.prev[i] = next;
        }
        if dropping != 0 {
            self.last_single = if dropping.count_ones() == 1 {
                dropping
            } else {
                0
            };
        }
        self.shown = if dropping != 0 {
            dropping
        } else if available & self.last_single != 0 {
            self.last_single
        } else {
            available & available.wrapping_neg()
        };
    }
}
pub fn countdown(seconds: i64, short: bool) -> String {
    let m = seconds.max(0) / 60;
    let (v, u, r, b) = if m >= 1440 {
        (m / 1440, "d", m % 1440 / 60, "h")
    } else if m >= 60 {
        (m / 60, "h", m % 60, "m")
    } else {
        (m, "m", 0, "")
    };
    if seconds <= 0 {
        "now".into()
    } else if m == 0 {
        "<1m".into()
    } else if short || r == 0 {
        format!("{v}{u}")
    } else {
        format!("{v}{u} {r}{b}")
    }
}
fn number(v: f64) -> String {
    let n = format!("{v:.1}");
    n.trim_end_matches(".0").to_string()
}
fn human_bucket_name(platform: usize, key: &str, fallback: &str) -> String {
    if let Some(cap) = provider_capability(platform)
        && let Some(spec) = cap.buckets.iter().find(|b| b.key == key)
    {
        return spec.display_name.to_string();
    }
    if !fallback.is_empty() {
        fallback.to_string()
    } else {
        key.to_string()
    }
}
pub fn project(
    i: usize,
    q: &Quota,
    src: &Source,
    o: &Options,
    smart: &Smart,
    now: i64,
) -> (Vec<Cell>, String) {
    let mut out = Vec::new();
    let mut tip = PLATFORMS[i].to_string();
    if o.show_account && !q.title.is_empty() && !q.title.contains('@') {
        tip.push_str(&format!(" ({})", q.title));
    }
    if !q.status.is_empty() {
        tip.push_str(&format!(" · {}", q.status));
    }
    if q.updated > 0 {
        let age = (now - q.updated).max(0);
        if age < 90 {
            tip.push_str(&format!(" · {age}s ago"));
        } else {
            tip.push_str(&format!(" · {}m ago", age / 60));
        }
    }
    for b in &q.buckets {
        let fraction = b.remaining.map(|v| if o.count_up { 1. - v } else { v });
        let pct = fraction.map(|v| (v * 100.).round().clamp(0., 100.) as u8);
        let mut value = if b.unlimited {
            "Unlim".into()
        } else if let Some(p) = fraction {
            format!(
                "{}{}",
                if i == 2 {
                    number(p * 100.)
                } else {
                    format!("{:.0}", p * 100.)
                },
                if o.hide_percent { "" } else { "%" }
            )
        } else {
            "—".into()
        };
        let tip_pct = if b.unlimited {
            "Unlimited".into()
        } else if let Some(p) = fraction {
            if i == 2 {
                format!("{}%", number(p * 100.))
            } else {
                format!("{:.0}%", p * 100.)
            }
        } else {
            "—".into()
        };
        let amounts = b.amounts.map_or(String::new(), |(used, total)| {
            format!(" ({}/{})", number(used), number(total))
        });
        let timer = |short| {
            b.reset
                .map(|t| countdown(t - now, short))
                .unwrap_or_default()
        };
        let pretty = human_bucket_name(i, &b.key, &b.label);
        let t_long = timer(false);
        if t_long.is_empty() {
            tip.push_str(&format!("\n{pretty} | {tip_pct}{amounts}"));
        } else {
            tip.push_str(&format!("\n{pretty} | {tip_pct}{amounts} | {t_long}"));
        }
        let weekly = b.period == BucketPeriod::Weekly && b.key != "a_wk";
        let monthly = b.period == BucketPeriod::Monthly;
        let overage = b.period == BucketPeriod::Overage;
        let has_non_monthly = q.buckets.iter().any(|x| x.period != BucketPeriod::Monthly);
        if src.hidden.contains(&b.key)
            || (weekly && o.hide_weekly)
            || (monthly && o.hide_monthly && has_non_monthly)
            || (overage && !o.show_overage)
        {
            continue;
        }
        let supports_smart = provider_capability(i)
            .is_some_and(|cap| cap.features.has(ProviderFeatures::DYNAMIC_SWITCHING));
        if supports_smart && o.smart_mode {
            let mask = match b.key.as_bytes().first() {
                Some(b'g') => 1,
                Some(b'c') => 2,
                _ => 4,
            };
            if smart.shown & mask == 0 || (weekly && smart.shown.count_ones() > 1) {
                continue;
            }
        }
        if o.show_amounts {
            value += &amounts;
        }
        let icon = if out.is_empty() && src.show_icon {
            PLATFORMS[i].to_string()
        } else {
            String::new()
        };
        let label = if o.hide_labels || (!icon.is_empty() && i == 2) {
            String::new()
        } else {
            o.labels
                .get(&b.key)
                .cloned()
                .unwrap_or_else(|| b.label.clone())
        };
        out.push(Cell {
            icon,
            label,
            value,
            timer: if o.hide_reset || o.style == 3 {
                String::new()
            } else {
                timer(o.short_reset)
            },
            pct,
            style: o.style.min(4),
            dim: o.dim_secondary,
            fixed: o.tabular_digits,
            align: o.align_columns,
            single_line: !o.two_lines,
            span: 0,
        });
    }
    if out.is_empty() && !q.status.is_empty() {
        out.push(Cell {
            icon: if src.show_icon {
                PLATFORMS[i].into()
            } else {
                String::new()
            },
            label: if src.show_icon {
                String::new()
            } else {
                PLATFORMS[i].into()
            },
            value: "—".into(),
            ..Cell::default()
        });
    }
    if !q.status.is_empty()
        && q.status != "Stale"
        && let Some(c) = out.first_mut()
    {
        c.value.push_str(" ⚠");
    }
    (out, tip)
}

/// Picks which logical drives appear inline in the HUD/Dock when `DisplayItem::DriveSpace` is enabled.
pub fn selected_drives_for_hud<'a>(
    cfg: &AppConfig,
    drives: &'a [DriveSpaceInfo],
) -> Vec<&'a DriveSpaceInfo> {
    if drives.is_empty() {
        return Vec::new();
    }
    if cfg.general.selected_drives.is_empty() {
        return drives.iter().take(2).collect();
    }
    let mut picked = Vec::new();
    for wanted in &cfg.general.selected_drives {
        let w = wanted.trim();
        if w.is_empty() {
            continue;
        }
        if let Some(d) = drives.iter().find(|d| d.mount.eq_ignore_ascii_case(w))
            && !picked.iter().any(|existing: &&DriveSpaceInfo| existing.mount == d.mount)
        {
            picked.push(d);
        }
    }
    if picked.is_empty() {
        drives.iter().take(1).collect()
    } else {
        picked
    }
}

pub fn system_items(cfg: &AppConfig, snap: &MonitorSnapshot) -> Vec<Cell> {
    let mut out = Vec::new();
    for entry in cfg
        .taskbar_item_order(&[])
        .resolve(&[], Some(cfg.hardware_items()))
    {
        let CommonDisplayItem::BuiltIn(id) = entry else {
            continue;
        };
        if !cfg.display_item_set().contains(id) {
            continue;
        }
        let configured = cfg.taskbar_label(id);
        let mut icon = String::new();
        let label = if configured.contains('\u{1F321}') {
            icon = "Temp".into();
            configured
                .replace('\u{1F321}', "")
                .replace('\u{FE0F}', "")
                .trim()
                .to_owned()
        } else {
            // Preserve the user's exact label verbatim (including blank "" = no label, or "↑:" with colon).
            configured.trim_end().to_owned()
        };

        if id == DisplayItem::DriveSpace {
            let chosen = selected_drives_for_hud(cfg, &snap.drives);
            if chosen.is_empty() {
                out.push(Cell {
                    icon,
                    label: if label.is_empty() { "Disk".into() } else { label },
                    value: "--".into(),
                    fixed: true,
                    ..Cell::default()
                });
            } else {
                for drive in chosen {
                    let drive_label = if label.is_empty() {
                        drive.mount.clone()
                    } else {
                        format!("{label} {}", drive.mount)
                    };
                    let val = format_drive_space_value(
                        drive,
                        cfg.general.drive_space_display,
                        &cfg.taskbar.format,
                    );
                    let show_bar = cfg.taskbar.show_status_bar;
                    out.push(Cell {
                        icon: icon.clone(),
                        label: drive_label,
                        value: val,
                        pct: if show_bar {
                            Some(drive.used_percent)
                        } else {
                            None
                        },
                        style: if show_bar { 5 } else { 0 },
                        fixed: true,
                        ..Cell::default()
                    });
                }
            }
            continue;
        }

        let usage_pct = match id {
            DisplayItem::Cpu if snap.cpu_usage >= 0 => Some(snap.cpu_usage.clamp(0, 100) as u8),
            DisplayItem::Memory if snap.memory_usage >= 0 => {
                Some(snap.memory_usage.clamp(0, 100) as u8)
            }
            DisplayItem::GpuUsage if snap.gpu_usage >= 0 => {
                Some(snap.gpu_usage.clamp(0, 100) as u8)
            }
            DisplayItem::HddUsage if snap.hdd_usage >= 0 => {
                Some(snap.hdd_usage.clamp(0, 100) as u8)
            }
            _ => None,
        };
        let show_bar = cfg.taskbar.show_status_bar && usage_pct.is_some();
        out.push(Cell {
            icon,
            label,
            value: format_item_value(
                id,
                snap,
                &cfg.taskbar.format,
                false,
                cfg.main_wnd.swap_up_down,
            ),
            pct: if show_bar { usage_pct } else { None },
            style: if show_bar { 5 } else { 0 },
            fixed: true,
            ..Cell::default()
        });
    }
    out
}
pub fn build_rich_tooltip(
    cfg: &AppConfig,
    snap: &MonitorSnapshot,
    extras: &[(Vec<Cell>, String)],
) -> String {
    use tm_core::{format_speed, freq_to_string, kbytes_to_string, temperature_to_string, usage_to_string};
    if !cfg.taskbar.show_tool_tip {
        return String::new();
    }
    let fmt = &cfg.main_wnd.format;
    let adapter = snap
        .active_adapter_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("No active adapter");
    let mut lines = Vec::new();
    lines.push(format!(
        "Adapter: {adapter} | Today {}",
        kbytes_to_string(snap.today_total_bytes() / 1024),
    ));
    lines.push(format!(
        "Speed: ↑ {} | ↓ {}",
        format_speed(snap.up_speed_bps, fmt),
        format_speed(snap.down_speed_bps, fmt),
    ));
    let freq = if snap.cpu_freq_ghz >= 0.0 {
        format!(" · {}", freq_to_string(snap.cpu_freq_ghz, fmt))
    } else {
        String::new()
    };
    let mem_detail = if snap.total_memory_kb > 0 {
        format!(" · {}", kbytes_to_string(snap.used_memory_kb))
    } else {
        String::new()
    };
    lines.push(format!(
        "CPU: {}{} | Mem: {}{}",
        usage_to_string(snap.cpu_usage, fmt),
        freq,
        usage_to_string(snap.memory_usage, fmt),
        mem_detail,
    ));
    if snap.gpu_usage >= 0 || snap.hdd_usage >= 0 {
        lines.push(format!(
            "GPU: {} | Disk: {}",
            usage_to_string(snap.gpu_usage, fmt),
            usage_to_string(snap.hdd_usage, fmt),
        ));
    }
    let mut temps = Vec::new();
    if snap.cpu_temperature > 0.0 {
        temps.push(format!("CPU {}", temperature_to_string(snap.cpu_temperature, fmt)));
    }
    if snap.gpu_temperature > 0.0 {
        temps.push(format!("GPU {}", temperature_to_string(snap.gpu_temperature, fmt)));
    }
    if snap.hdd_temperature > 0.0 {
        temps.push(format!("HDD {}", temperature_to_string(snap.hdd_temperature, fmt)));
    }
    if snap.main_board_temperature > 0.0 {
        temps.push(format!("MBD {}", temperature_to_string(snap.main_board_temperature, fmt)));
    }
    if !temps.is_empty() {
        lines.push(format!("Thermals: {}", temps.join(" · ")));
    }
    if !snap.drives.is_empty() {
        let drive_parts: Vec<String> = snap
            .drives
            .iter()
            .take(4)
            .map(|d| {
                format!(
                    "{} {}% ({}/{})",
                    d.mount,
                    d.used_percent,
                    format_capacity_compact(d.used_bytes),
                    format_capacity_compact(d.total_bytes),
                )
            })
            .collect();
        lines.push(format!("Storage: {}", drive_parts.join(" · ")));
    }
    for (_, tip) in extras {
        let trimmed = tip.trim();
        if !trimmed.is_empty() {
            lines.push("---".into());
            lines.push(trimmed.to_string());
        }
    }
    let mut out = lines.join("\n");
    while out.len() > 2000 {
        out.pop();
    }
    out
}
pub fn frame(cfg: &AppConfig, snap: &MonitorSnapshot, extras: &[(Vec<Cell>, String)]) -> Frame {
    let two_row_font_px = match cfg.taskbar.font.size.clamp(7, 16) {
        7 => 9,
        8 => 10,
        9 | 10 => 11,
        _ => 12,
    };
    let mut f = Frame {
        v: 1,
        font: cfg.taskbar.font.name.clone(),
        font_px: if cfg.taskbar.horizontal_arrange {
            ((cfg.taskbar.font.size.clamp(7, 16) * 4 + 1) / 3).clamp(9, 18) as u8
        } else {
            two_row_font_px
        },
        slot: cfg.panel.effective_dock_slot(),
        monitor: cfg.panel.monitor,
        ..Default::default()
    };
    let mut system = system_items(cfg, snap);
    f.tip = build_rich_tooltip(cfg, snap, extras);
    // Keep every provider's first quota in reach on crowded horizontal Docks.
    // Retain complete readings and reset times in the tooltip.
    let limit = if cfg.taskbar.horizontal_arrange {
        500
    } else {
        980
    };
    let full_width = system
        .iter()
        .chain(extras.iter().flat_map(|(cells, _)| cells))
        .map(Cell::width)
        .sum::<usize>();
    let mut compact;
    let extras = if full_width > limit {
        compact = extras.to_vec();
        for (cells, _) in &mut compact {
            for c in cells {
                c.timer.clear();
            }
        }
        if system
            .iter()
            .chain(compact.iter().flat_map(|(cells, _)| cells))
            .map(Cell::width)
            .sum::<usize>()
            > limit
        {
            for c in &mut system {
                if c.label == "Memory: " {
                    c.label = "RAM".into();
                }
            }
            for (cells, _) in &mut compact {
                if cells.len() > 1 && cells[0].pct.is_some() {
                    cells.truncate(1);
                }
            }
        }
        compact.as_slice()
    } else {
        extras
    };
    let mut rows = [Vec::new(), Vec::new()];
    let mut widths = [0usize; 2];
    let mut overflow = 0;
    for (group, (cells, _tip)) in std::iter::once(&(system, String::new()))
        .chain(extras)
        .enumerate()
    {
        // A two-line plugin starts a new column even with an odd system item count.
        if group > 0 && cells.len() > 1 && !cells[0].single_line && !cfg.taskbar.horizontal_arrange
        {
            let short = usize::from(rows[1].len() < rows[0].len());
            if rows[short].len() < rows[1 - short].len() {
                rows[short].push(Cell::default());
            }
        }
        let first = if group == 0 || cells.len() > 1 {
            0
        } else {
            usize::from(widths[1] < widths[0])
        };
        for (j, cell) in cells.iter().enumerate() {
            let row = if cfg.taskbar.horizontal_arrange {
                0
            } else if cell.single_line {
                first
            } else {
                (first + j) % 2
            };
            let mut safe = cell.clone();
            for s in [
                &mut safe.label,
                &mut safe.value,
                &mut safe.icon,
                &mut safe.timer,
            ] {
                s.retain(|ch| !ch.is_control());
                if s.len() > 96 {
                    s.truncate(s.floor_char_boundary(96));
                }
            }
            let w = safe.width();
            if widths[row] + w > 520 || rows[row].len() >= 10 {
                overflow += 1;
                continue;
            }
            widths[row] += w;
            rows[row].push(safe);
        }
    }
    if overflow > 0 {
        rows[0].push(Cell {
            value: format!("+{overflow}"),
            ..Cell::default()
        });
        widths[0] += 32;
    }
    let mut columns = Vec::new();
    let col_count = rows[0].len().max(rows[1].len());
    let measure = |s: &str, font_px: usize| -> usize {
        let raw: usize = s
            .chars()
            .map(|ch| match ch {
                ' ' | '.' | ':' | 'i' | 'l' | '!' | '|' => 3,
                '/' | 't' | 'f' | 'r' => 5,
                '0'..='9' => 7,
                'W' | 'M' | 'm' | '%' => 10,
                'A'..='Z' => 7,
                '↑' | '↓' => 7,
                '°' => 6,
                _ if ch.is_ascii() => 6,
                _ => 12,
            })
            .sum();
        (raw * font_px).div_ceil(12)
    };
    for j in 0..col_count {
        let col_has_icon = rows
            .iter()
            .filter_map(|r| r.get(j))
            .any(|c| !c.icon.is_empty());
        let col_align = rows.iter().filter_map(|r| r.get(j)).any(|c| c.align);
        let col_label_w = if col_align {
            rows.iter()
                .filter_map(|r| r.get(j))
                .map(|c| measure(&c.label, f.font_px as usize))
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        let col_has_pct_sign = rows
            .iter()
            .filter_map(|r| r.get(j))
            .any(|c| c.value.contains('%'));
        let col_has_quota = rows
            .iter()
            .filter_map(|r| r.get(j))
            .any(|c| c.pct.is_some());
        let min_quota_val_w = if col_align && col_has_quota {
            if col_has_pct_sign {
                ((f.font_px as usize * 23).div_ceil(10)).max(24)
            } else {
                ((f.font_px as usize * 17).div_ceil(10)).max(18)
            }
        } else {
            0
        };
        let width = rows
            .iter()
            .filter_map(|r| r.get(j))
            .map(|c| {
                if c.label.is_empty() && c.value.is_empty() && c.icon.is_empty() && c.timer.is_empty()
                {
                    return 0;
                }
                let mut w = 0usize;
                if col_has_icon {
                    w += 16;
                }
                if c.style == 3 {
                    w += 12;
                }
                let lw = if col_align {
                    col_label_w
                } else {
                    measure(&c.label, f.font_px as usize)
                };
                if lw > 0 {
                    w += lw + 4;
                }
                let vw = measure(&c.value, f.font_px as usize).max(min_quota_val_w);
                w += vw;
                if c.style == 2 && c.pct.is_some() {
                    w += 32;
                } else if c.style == 5 && c.pct.is_some() {
                    w += 26;
                }
                if !c.timer.is_empty() {
                    let sep = if c.style == 1 { 8 } else { 0 };
                    w += 4 + sep + measure(&c.timer, f.font_px as usize);
                }
                if c.style == 4 {
                    w += 8;
                }
                let min_speed = if c.value.ends_with("/s") {
                    let base = if c.label.is_empty() { 48 } else { 62 };
                    (base * f.font_px as usize).div_ceil(12)
                } else {
                    0
                };
                w.max(min_speed) + 2
            })
            .max()
            .unwrap_or_default();
        columns.push(width);
    }
    let col_gaps = columns.len().saturating_sub(1) * 8;
    let total: usize = columns.iter().sum::<usize>() + col_gaps + 10;
    if total <= 560 {
        for row in &mut rows {
            for (c, width) in row.iter_mut().zip(&columns) {
                c.span = *width as u16;
            }
        }
        f.width = total.max(58) as u16;
    } else {
        f.width = (widths[0].max(widths[1]) + 8).clamp(64, 560) as u16;
    }
    f.rows = rows.into_iter().filter(|r| !r.is_empty()).collect();
    if f.rows.is_empty() {
        f.rows.push(vec![Cell {
            value: "Monitor".into(),
            ..Cell::default()
        }]);
    }
    while f.tip.len() > 2000 {
        f.tip.pop();
    }
    f
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_drops_and_switches() {
        let mut smart = Smart::default();
        let mut q = Quota::default();
        for k in ["g_5h", "c_5h", "a_wk"] {
            q.buckets.push(Bucket {
                key: k.into(),
                remaining: Some(1.),
                ..Bucket::default()
            });
        }
        smart.observe(&q);
        assert_eq!(smart.shown, 1);
        q.buckets[1].remaining = Some(0.8);
        smart.observe(&q);
        smart.observe(&q);
        assert_eq!(smart.shown, 2);
        q.buckets[2].remaining = Some(0.8);
        q.buckets[0].remaining = Some(0.9);
        smart.observe(&q);
        assert_eq!(smart.shown, 5);
        smart.observe(&q);
        assert_eq!(smart.shown, 1);
        q.id = "other".into();
        q.buckets[2].remaining = Some(0.1);
        smart.observe(&q);
        assert_eq!(smart.shown, 1);
    }
    #[test]
    fn columns_share_width_after_odd_metric() {
        let mut cfg = AppConfig::default();
        cfg.taskbar.display_item_mask = 7;
        cfg.taskbar.horizontal_arrange = false;
        let first = Cell {
            icon: "Antigravity".into(),
            value: "90%".into(),
            pct: Some(90),
            ..Default::default()
        };
        let second = Cell {
            label: "Wk".into(),
            value: "50%".into(),
            pct: Some(50),
            ..Default::default()
        };
        let f = frame(
            &cfg,
            &Default::default(),
            &[(vec![first, second], String::new())],
        );
        assert_eq!(f.rows[0].last().unwrap().icon, "Antigravity");
        assert_eq!(f.rows[1].last().unwrap().label, "Wk");
        assert_eq!(f.rows[0].len(), f.rows[1].len());
        assert!(
            f.rows[0]
                .iter()
                .zip(&f.rows[1])
                .all(|(a, b)| a.span == b.span && a.span > 0)
        );
        assert!(f.width < 200);
    }
    #[test]
    fn icons_and_kiro_layout_are_independent() {
        let mut cfg = AppConfig::default();
        cfg.taskbar.display_item_mask = 0;
        let quota = Quota {
            buckets: vec![
                Bucket {
                    key: "credits".into(),
                    label: "Kiro".into(),
                    remaining: Some(0.825),
                    ..Default::default()
                },
                Bucket {
                    key: "overage".into(),
                    label: "Ov".into(),
                    remaining: Some(0.5),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        for show in [false, true] {
            for two in [false, true] {
                let src = Source {
                    show_icon: show,
                    ..Default::default()
                };
                let opt = Options {
                    two_lines: two,
                    ..Default::default()
                };
                let extra = project(2, &quota, &src, &opt, &Smart::default(), 0);
                assert_eq!(extra.0[0].icon, if show { "Kiro" } else { "" });
                assert_eq!(extra.0[0].label, if show { "" } else { "Kiro" });
                assert_eq!(extra.0[0].value, "82.5%");
                let f = frame(&cfg, &MonitorSnapshot::default(), &[extra]);
                assert_eq!(f.rows.len(), if two { 2 } else { 1 });
            }
        }
    }
    #[test]
    fn timers() {
        assert_eq!(countdown(15900, false), "4h 25m");
        assert_eq!(countdown(15900, true), "4h");
    }

    #[test]
    fn exact_labels_preserve_blank_and_colons() {
        let mut cfg = AppConfig::default();
        cfg.taskbar
            .display_strings
            .insert(DisplayItem::Up.ini_key_name().into(), String::new());
        cfg.taskbar
            .display_strings
            .insert(DisplayItem::Down.ini_key_name().into(), "↓: ".into());
        cfg.taskbar.display_item_mask = DisplayItem::Up.bit() | DisplayItem::Down.bit();

        let items = system_items(&cfg, &MonitorSnapshot::default());
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "", "blank upload label must render NO label");
        assert_eq!(items[1].label, "↓:", "colon in download label must be preserved");
    }

    #[test]
    fn drive_space_emits_selected_volumes_and_tooltip_storage() {
        let mut cfg = AppConfig::default();
        cfg.taskbar.display_item_mask = DisplayItem::DriveSpace.bit();
        cfg.taskbar.show_status_bar = true;
        cfg.general.selected_drives = vec!["C:".into(), "D:".into()];
        let snap = MonitorSnapshot {
            drives: vec![
                DriveSpaceInfo {
                    mount: "C:".into(),
                    label: "OS".into(),
                    used_bytes: 350 * 1024 * 1024 * 1024,
                    total_bytes: 500 * 1024 * 1024 * 1024,
                    free_bytes: 150 * 1024 * 1024 * 1024,
                    used_percent: 70,
                },
                DriveSpaceInfo {
                    mount: "D:".into(),
                    label: "Data".into(),
                    used_bytes: 200 * 1024 * 1024 * 1024,
                    total_bytes: 1000 * 1024 * 1024 * 1024,
                    free_bytes: 800 * 1024 * 1024 * 1024,
                    used_percent: 20,
                },
            ],
            ..Default::default()
        };
        let items = system_items(&cfg, &snap);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "C:");
        assert_eq!(items[0].pct, Some(70));
        assert_eq!(items[1].label, "D:");
        assert_eq!(items[1].pct, Some(20));

        let tip = build_rich_tooltip(&cfg, &snap, &[]);
        assert!(tip.contains("Storage: C: 70%"), "tooltip missing storage: {tip}");
        assert!(tip.contains("D: 20%"));
    }

    #[test]
    fn unified_hide_weekly_and_hide_monthly_work_across_providers() {
        let q = Quota {
            buckets: vec![
                Bucket {
                    key: "primary".into(),
                    label: "5h".into(),
                    period: BucketPeriod::Session,
                    remaining: Some(0.8),
                    ..Default::default()
                },
                Bucket {
                    key: "codex_wk".into(),
                    label: "Wk".into(),
                    period: BucketPeriod::Weekly,
                    remaining: Some(0.6),
                    ..Default::default()
                },
                Bucket {
                    key: "codex_mo".into(),
                    label: "Mo".into(),
                    period: BucketPeriod::Monthly,
                    remaining: Some(0.9),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let src = Source::default();
        let all = project(1, &q, &src, &Options::default(), &Smart::default(), 0);
        assert_eq!(all.0.len(), 3);

        let no_wk = project(
            1,
            &q,
            &src,
            &Options {
                hide_weekly: true,
                ..Options::default()
            },
            &Smart::default(),
            0,
        );
        assert_eq!(no_wk.0.len(), 2);
        assert!(no_wk.0.iter().all(|c| c.label != "Wk"));

        let no_mo = project(
            1,
            &q,
            &src,
            &Options {
                hide_monthly: true,
                ..Options::default()
            },
            &Smart::default(),
            0,
        );
        assert_eq!(no_mo.0.len(), 2);
        assert!(no_mo.0.iter().all(|c| c.label != "Mo"));
    }
}

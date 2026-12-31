use crate::display::HistoryTrafficViewType;
use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryTraffic {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub up_kb: u64,
    pub down_kb: u64,
    pub mixed: bool,
}

impl HistoryTraffic {
    pub fn for_date(date: NaiveDate) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
            day: date.day(),
            up_kb: 0,
            down_kb: 0,
            mixed: false,
        }
    }

    pub fn naive_date(&self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.year, self.month, self.day)
    }

    pub const fn total_kb(&self) -> u64 {
        self.up_kb.saturating_add(self.down_kb)
    }

    pub const fn date_tuple(&self) -> (i32, u32, u32) {
        (self.year, self.month, self.day)
    }

    pub fn week(&self, sunday_first: bool) -> i32 {
        date_week_in_year(self.year, self.month, self.day, sunday_first)
    }
}

pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Returns `0` = Sunday, `1` = Monday, ..., `6` = Saturday (matching `CCalendarHelper::CaculateWeekDay`).
pub const fn calculate_weekday(mut y: i32, mut m: i32, d: i32) -> i32 {
    if m <= 2 {
        m += 12;
        y -= 1;
    }
    (d + 2 * m + 3 * (m + 1) / 5 + y + y / 4 - y / 100 + y / 400 + 1).rem_euclid(7)
}

/// Exact port of `Date::week()` in `CommonData.cpp`.
pub fn date_week_in_year(year: i32, month: u32, day: u32, sunday_first: bool) -> i32 {
    let mut days = 0i32;
    for m in 1..month {
        days += days_in_month(year, m) as i32;
    }
    days += day as i32;
    let jan1_weekday = calculate_weekday(year, 1, 1);
    if sunday_first {
        days += jan1_weekday - 1;
    } else {
        days += jan1_weekday - 2;
    }
    days / 7 + 1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryAggregationRow {
    pub label: String,
    pub year: i32,
    pub period_index: u32,
    pub up_kb: u64,
    pub down_kb: u64,
    pub total_kb: u64,
    pub mixed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CalendarCell {
    pub day: u32,
    pub up_kb: u64,
    pub down_kb: u64,
    pub total_kb: u64,
    pub mixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryTrafficFile {
    today_traffic: HistoryTraffic,
    history_traffics: Vec<HistoryTraffic>,
    today_up_bytes: u64,
    today_down_bytes: u64,
    last_saved_total_bytes: u64,
}

impl HistoryTrafficFile {
    pub fn new(today: NaiveDate) -> Self {
        Self {
            today_traffic: HistoryTraffic::for_date(today),
            history_traffics: Vec::new(),
            today_up_bytes: 0,
            today_down_bytes: 0,
            last_saved_total_bytes: 0,
        }
    }

    pub fn new_now() -> Self {
        Self::new(Local::now().date_naive())
    }

    pub fn load(path: &Path) -> Result<Self, HistoryError> {
        Self::load_with_today(path, Local::now().date_naive())
    }

    pub fn load_with_today(path: &Path, today: NaiveDate) -> Result<Self, HistoryError> {
        let bak = bak_path_for(path);
        let mut primary = if path.exists() {
            match std::fs::read_to_string(path) {
                Ok(content) => Self::parse_str(&content, today),
                Err(err) => {
                    if bak.exists()
                        && let Ok(bak_content) = std::fs::read_to_string(&bak)
                    {
                        Self::parse_str(&bak_content, today)
                    } else {
                        return Err(HistoryError::Io(err));
                    }
                }
            }
        } else if bak.exists() {
            let bak_content = std::fs::read_to_string(&bak)?;
            Self::parse_str(&bak_content, today)
        } else {
            return Ok(Self::new(today));
        };

        // Reconcile against `.bak` shadow file so partial writes or truncated files never lose records or volume.
        if bak.exists()
            && let Ok(bak_content) = std::fs::read_to_string(&bak)
        {
            let backup = Self::parse_str(&bak_content, today);
            primary.merge(&backup, true, today);
        }
        primary.last_saved_total_bytes = primary.today_total_bytes();
        Ok(primary)
    }

    pub fn parse_str(content: &str, today: NaiveDate) -> Self {
        let mut today_record: Option<HistoryTraffic> = None;
        let mut history = Vec::new();

        for (line_idx, raw_line) in content.lines().enumerate() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() {
                continue;
            }
            if line_idx == 0 && line.starts_with("lines:") {
                continue;
            }
            if let Some(rec) = parse_history_line(line) {
                if rec.total_kb() == 0 {
                    continue;
                }
                if today_record.is_none() {
                    today_record = Some(rec);
                } else {
                    history.push(rec);
                }
            }
        }

        let mut model = Self {
            today_traffic: today_record.unwrap_or_else(|| HistoryTraffic::for_date(today)),
            history_traffics: history,
            today_up_bytes: 0,
            today_down_bytes: 0,
            last_saved_total_bytes: 0,
        };
        model.normalize(today);
        model.last_saved_total_bytes = model.today_total_bytes();
        model
    }

    pub fn serialize_to_string(&self) -> String {
        let total_lines = 1 + self.history_traffics.len();
        let mut out = format!("lines: \"{total_lines}\"\n");
        out.push_str(&format_history_line(&self.today_traffic));
        out.push('\n');
        for rec in &self.history_traffics {
            out.push_str(&format_history_line(rec));
            out.push('\n');
        }
        out
    }

    pub fn save(&mut self, path: &Path) -> Result<(), HistoryError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let data = self.serialize_to_string();
        let tmp = tmp_path_for(path);
        std::fs::write(&tmp, data.as_bytes())?;
        if let Err(err) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(HistoryError::Io(err));
        }
        // Maintain an atomic `.bak` shadow copy whenever we have meaningful traffic data.
        if self.today_traffic.total_kb() > 0 || !self.history_traffics.is_empty() {
            let bak = bak_path_for(path);
            let bak_tmp = tmp_path_for(&bak);
            if std::fs::write(&bak_tmp, data.as_bytes()).is_ok()
                && std::fs::rename(&bak_tmp, &bak).is_err()
            {
                let _ = std::fs::remove_file(&bak_tmp);
            }
        }
        self.last_saved_total_bytes = self.today_total_bytes();
        Ok(())
    }

    pub fn today_traffic(&self) -> &HistoryTraffic {
        &self.today_traffic
    }

    pub fn history_traffics(&self) -> &[HistoryTraffic] {
        &self.history_traffics
    }

    /// Returns all records starting with today followed by descending historical records.
    pub fn all_records(&self) -> Vec<HistoryTraffic> {
        let mut all = Vec::with_capacity(1 + self.history_traffics.len());
        all.push(self.today_traffic.clone());
        all.extend(self.history_traffics.iter().cloned());
        all
    }

    pub fn total_record_count(&self) -> usize {
        1 + self.history_traffics.len()
    }

    pub const fn today_up_bytes(&self) -> u64 {
        self.today_up_bytes
    }

    pub const fn today_down_bytes(&self) -> u64 {
        self.today_down_bytes
    }

    pub const fn today_total_bytes(&self) -> u64 {
        self.today_up_bytes.saturating_add(self.today_down_bytes)
    }

    /// Returns `true` if delta since last save is >= `threshold_bytes`.
    pub const fn should_autosave(&self, threshold_bytes: u64) -> bool {
        self.today_total_bytes()
            .saturating_sub(self.last_saved_total_bytes)
            >= threshold_bytes
    }

    /// Returns `true` if any unsaved traffic has accumulated since the last save.
    pub const fn has_unsaved_traffic(&self) -> bool {
        self.today_total_bytes() > self.last_saved_total_bytes
    }

    /// Adds traffic bytes for `current_date`, automatically rolling over if the date advanced.
    /// Returns `true` if a date rollover occurred.
    pub fn add_today_traffic_bytes(
        &mut self,
        delta_up_bytes: u64,
        delta_down_bytes: u64,
        current_date: NaiveDate,
    ) -> bool {
        let mut rolled_over = false;
        if current_date > self.today_date() {
            self.on_date_changed(current_date);
            rolled_over = true;
        }
        self.today_up_bytes = self.today_up_bytes.saturating_add(delta_up_bytes);
        self.today_down_bytes = self.today_down_bytes.saturating_add(delta_down_bytes);
        self.today_traffic.up_kb = self.today_up_bytes / 1024;
        self.today_traffic.down_kb = self.today_down_bytes / 1024;
        self.today_traffic.mixed = false;
        rolled_over
    }

    pub fn today_date(&self) -> NaiveDate {
        self.today_traffic
            .naive_date()
            .unwrap_or_else(|| Local::now().date_naive())
    }

    /// Moves today's record into `history_traffics` (if non-zero) and resets today to `new_today`.
    pub fn on_date_changed(&mut self, new_today: NaiveDate) {
        if self.today_traffic.total_kb() > 0 {
            self.history_traffics.insert(0, self.today_traffic.clone());
            self.history_traffics
                .sort_by(|a, b| b.date_tuple().cmp(&a.date_tuple()));
        }
        self.today_traffic = HistoryTraffic::for_date(new_today);
        self.today_up_bytes = 0;
        self.today_down_bytes = 0;
        self.last_saved_total_bytes = 0;
    }

    pub fn merge(&mut self, other: &HistoryTrafficFile, ignore_same_data: bool, today: NaiveDate) {
        let today_tuple = (today.year(), today.month(), today.day());
        if self.today_traffic.date_tuple() == other.today_traffic.date_tuple() {
            reconcile_record(&mut self.today_traffic, &other.today_traffic, ignore_same_data);
        } else if other.today_traffic.date_tuple() <= today_tuple
            && other.today_traffic.total_kb() > 0
        {
            if let Some(existing) = self
                .history_traffics
                .iter_mut()
                .find(|e| e.date_tuple() == other.today_traffic.date_tuple())
            {
                reconcile_record(existing, &other.today_traffic, ignore_same_data);
            } else {
                self.history_traffics.push(other.today_traffic.clone());
            }
        }

        for rec in &other.history_traffics {
            if rec.date_tuple() > today_tuple || rec.total_kb() == 0 {
                continue;
            }
            if rec.date_tuple() == self.today_traffic.date_tuple() {
                reconcile_record(&mut self.today_traffic, rec, ignore_same_data);
                continue;
            }
            if let Some(existing) = self
                .history_traffics
                .iter_mut()
                .find(|e| e.date_tuple() == rec.date_tuple())
            {
                reconcile_record(existing, rec, ignore_same_data);
                continue;
            }
            self.history_traffics.push(rec.clone());
        }

        self.normalize(today);
    }

    /// Sorts history descending, merges duplicate dates, removes future dates, and ensures `today_traffic` matches `today`.
    pub fn normalize(&mut self, today: NaiveDate) {
        let today_tuple = (today.year(), today.month(), today.day());

        // Sort descending by date and merge duplicate dates
        self.history_traffics
            .sort_by(|a, b| b.date_tuple().cmp(&a.date_tuple()));

        let mut deduped: Vec<HistoryTraffic> = Vec::with_capacity(self.history_traffics.len());
        for rec in self.history_traffics.drain(..) {
            if rec.date_tuple() > today_tuple {
                continue;
            }
            if let Some(last) = deduped.last_mut()
                && last.date_tuple() == rec.date_tuple()
            {
                last.up_kb = last.up_kb.saturating_add(rec.up_kb);
                last.down_kb = last.down_kb.saturating_add(rec.down_kb);
                last.mixed = last.mixed && rec.mixed;
                continue;
            }
            deduped.push(rec);
        }
        self.history_traffics = deduped;

        // If today_traffic is in the future, reset it
        if self.today_traffic.date_tuple() > today_tuple {
            self.today_traffic = HistoryTraffic::for_date(today);
        }

        // Check if history contains a record for `today`
        if let Some(pos) = self
            .history_traffics
            .iter()
            .position(|r| r.date_tuple() == today_tuple)
        {
            let hist_today = self.history_traffics.remove(pos);
            if self.today_traffic.date_tuple() == today_tuple {
                self.today_traffic.up_kb =
                    self.today_traffic.up_kb.saturating_add(hist_today.up_kb);
                self.today_traffic.down_kb = self
                    .today_traffic
                    .down_kb
                    .saturating_add(hist_today.down_kb);
            } else {
                if self.today_traffic.total_kb() > 0 {
                    self.history_traffics.push(self.today_traffic.clone());
                    self.history_traffics
                        .sort_by(|a, b| b.date_tuple().cmp(&a.date_tuple()));
                }
                self.today_traffic = hist_today;
            }
        } else if self.today_traffic.date_tuple() != today_tuple {
            if self.today_traffic.total_kb() > 0 {
                self.history_traffics.push(self.today_traffic.clone());
                self.history_traffics
                    .sort_by(|a, b| b.date_tuple().cmp(&a.date_tuple()));
            }
            self.today_traffic = HistoryTraffic::for_date(today);
        }

        let rem_up = if self.today_up_bytes / 1024 == self.today_traffic.up_kb {
            self.today_up_bytes % 1024
        } else {
            0
        };
        let rem_down = if self.today_down_bytes / 1024 == self.today_traffic.down_kb {
            self.today_down_bytes % 1024
        } else {
            0
        };
        self.today_up_bytes = self
            .today_traffic
            .up_kb
            .saturating_mul(1024)
            .saturating_add(rem_up);
        self.today_down_bytes = self
            .today_traffic
            .down_kb
            .saturating_mul(1024)
            .saturating_add(rem_down);
        self.today_traffic.mixed = false;
    }

    /// Aggregates traffic records into Day/Week/Month/Quarter/Year rows matching `HistoryTrafficListDlg.cpp`.
    pub fn aggregate(
        &self,
        view_type: HistoryTrafficViewType,
        sunday_first: bool,
    ) -> Vec<HistoryAggregationRow> {
        let records = self.all_records();
        if view_type == HistoryTrafficViewType::Day {
            return records
                .into_iter()
                .map(|r| HistoryAggregationRow {
                    label: format!("{:04}/{:02}/{:02}", r.year, r.month, r.day),
                    year: r.year,
                    period_index: r.month * 100 + r.day,
                    up_kb: r.up_kb,
                    down_kb: r.down_kb,
                    total_kb: r.total_kb(),
                    mixed: r.mixed,
                })
                .collect();
        }

        let mut rows: Vec<HistoryAggregationRow> = Vec::new();
        for r in records {
            let (label, period_index) = match view_type {
                HistoryTrafficViewType::Week => {
                    let w = r.week(sunday_first).max(1) as u32;
                    (format!("{:04}/W{:02}", r.year, w), w)
                }
                HistoryTrafficViewType::Month => {
                    (format!("{:04}/{:02}", r.year, r.month), r.month)
                }
                HistoryTrafficViewType::Quarter => {
                    let q = (r.month - 1) / 3 + 1;
                    (format!("{:04}/Q{q}", r.year), q)
                }
                HistoryTrafficViewType::Year => (format!("{:04}", r.year), r.year as u32),
                HistoryTrafficViewType::Day => unreachable!(),
            };

            if let Some(last) = rows.last_mut()
                && last.label == label
            {
                last.up_kb = last.up_kb.saturating_add(r.up_kb);
                last.down_kb = last.down_kb.saturating_add(r.down_kb);
                last.total_kb = last.up_kb.saturating_add(last.down_kb);
                last.mixed = last.mixed && r.mixed;
            } else {
                rows.push(HistoryAggregationRow {
                    label,
                    year: r.year,
                    period_index,
                    up_kb: r.up_kb,
                    down_kb: r.down_kb,
                    total_kb: r.total_kb(),
                    mixed: r.mixed,
                });
            }
        }
        rows
    }

    /// Generates a 6x7 calendar grid for `(year, month)` matching `CCalendarHelper::GetCalendar`.
    pub fn calendar_month(
        &self,
        year: i32,
        month: u32,
        sunday_first: bool,
    ) -> [[CalendarCell; 7]; 6] {
        let mut grid = [[CalendarCell::default(); 7]; 6];
        let days = days_in_month(year, month);
        let mut first_weekday = calculate_weekday(year, month as i32, 1);
        if !sunday_first {
            first_weekday -= 1;
            if first_weekday < 0 {
                first_weekday = 6;
            }
        }

        let records = self.all_records();
        for n in 0..(6 * 7) {
            let row = n / 7;
            let col = n % 7;
            let offset = n as i32 - first_weekday;
            if offset >= 0 && (offset as u32) < days {
                let day = (offset as u32) + 1;
                let mut cell = CalendarCell {
                    day,
                    ..Default::default()
                };
                if let Some(rec) = records
                    .iter()
                    .find(|r| r.year == year && r.month == month && r.day == day)
                {
                    cell.up_kb = rec.up_kb;
                    cell.down_kb = rec.down_kb;
                    cell.total_kb = rec.total_kb();
                    cell.mixed = rec.mixed;
                }
                grid[row][col] = cell;
            }
        }
        grid
    }
}

fn parse_history_line(line: &str) -> Option<HistoryTraffic> {
    if line.len() < 12 {
        return None;
    }
    let bytes = line.as_bytes();
    if bytes.get(4) != Some(&b'/') || bytes.get(7) != Some(&b'/') {
        return None;
    }
    let year: i32 = line.get(0..4)?.parse().ok()?;
    let month: u32 = line.get(5..7)?.parse().ok()?;
    let day: u32 = line.get(8..10)?.parse().ok()?;
    if !(1900..=3000).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Validate actual calendar date
    NaiveDate::from_ymd_opt(year, month, day)?;

    let rest = line.get(11..)?.trim();
    if let Some((up_str, down_str)) = rest.split_once('/') {
        let up_kb: u64 = up_str.trim().parse().ok()?;
        let down_kb: u64 = down_str.trim().parse().ok()?;
        Some(HistoryTraffic {
            year,
            month,
            day,
            up_kb,
            down_kb,
            mixed: false,
        })
    } else {
        let total_kb: u64 = rest.parse().ok()?;
        Some(HistoryTraffic {
            year,
            month,
            day,
            up_kb: 0,
            down_kb: total_kb,
            mixed: true,
        })
    }
}

fn format_history_line(rec: &HistoryTraffic) -> String {
    if rec.mixed {
        format!(
            "{:04}/{:02}/{:02} {}",
            rec.year, rec.month, rec.day, rec.down_kb
        )
    } else {
        format!(
            "{:04}/{:02}/{:02} {}/{}",
            rec.year, rec.month, rec.day, rec.up_kb, rec.down_kb
        )
    }
}

fn reconcile_record(dst: &mut HistoryTraffic, src: &HistoryTraffic, ignore_same_data: bool) {
    if ignore_same_data {
        match (dst.mixed, src.mixed) {
            (false, false) => {
                dst.up_kb = dst.up_kb.max(src.up_kb);
                dst.down_kb = dst.down_kb.max(src.down_kb);
            }
            (true, false) => {
                // Upgrade legacy mixed total to split up/down when split total is at least as complete.
                if src.total_kb() >= dst.total_kb() {
                    dst.up_kb = src.up_kb;
                    dst.down_kb = src.down_kb;
                    dst.mixed = false;
                }
            }
            (false, true) => {
                if src.total_kb() > dst.total_kb() {
                    let extra = src.total_kb() - dst.total_kb();
                    dst.down_kb = dst.down_kb.saturating_add(extra);
                }
            }
            (true, true) => {
                dst.down_kb = dst.down_kb.max(src.down_kb);
            }
        }
    } else {
        dst.up_kb = dst.up_kb.saturating_add(src.up_kb);
        dst.down_kb = dst.down_kb.saturating_add(src.down_kb);
        dst.mixed = dst.mixed && src.mixed;
    }
}

fn tmp_path_for(path: &Path) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    std::path::PathBuf::from(os)
}

fn bak_path_for(path: &Path) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    std::path::PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_legacy_mixed_lines() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let sample = "\
lines: \"4\"
2026/12/27 331397/2049543
2026/12/26 1260233/2499441
2026/12/25 500000
2099/01/01 999/999
";
        let mut parsed = HistoryTrafficFile::parse_str(sample, today);
        // Future date 2099/01/01 must be ignored
        assert_eq!(parsed.total_record_count(), 3);
        assert_eq!(parsed.today_traffic().up_kb, 331397);
        assert_eq!(parsed.today_traffic().down_kb, 2049543);
        assert!(!parsed.today_traffic().mixed);
        assert_eq!(parsed.history_traffics()[1].mixed, true);
        assert_eq!(parsed.history_traffics()[1].total_kb(), 500000);

        let serialized = parsed.serialize_to_string();
        assert!(serialized.starts_with("lines: \"3\"\n"));
        let reparsed = HistoryTrafficFile::parse_str(&serialized, today);
        assert_eq!(parsed.all_records(), reparsed.all_records());

        // Date rollover
        let tomorrow = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let rolled = parsed.add_today_traffic_bytes(2048, 4096, tomorrow);
        assert!(rolled);
        assert_eq!(parsed.today_traffic().day, 28);
        assert_eq!(parsed.today_traffic().up_kb, 2);
        assert_eq!(parsed.today_traffic().down_kb, 4);
        assert_eq!(parsed.history_traffics()[0].day, 27);
        assert_eq!(parsed.history_traffics()[0].up_kb, 331397);
    }

    #[test]
    fn aggregation_day_week_month_quarter_year() {
        let today = NaiveDate::from_ymd_opt(2026, 4, 2).unwrap();
        let data = "\
lines: \"4\"
2026/04/02 100/200
2026/03/31 300/400
2026/03/30 50/50
2025/12/31 1000/2000
";
        let file = HistoryTrafficFile::parse_str(data, today);
        let months = file.aggregate(HistoryTrafficViewType::Month, true);
        assert_eq!(months.len(), 3);
        assert_eq!(months[0].label, "2026/04");
        assert_eq!(months[1].label, "2026/03");
        assert_eq!(months[1].total_kb, 800);

        let quarters = file.aggregate(HistoryTrafficViewType::Quarter, true);
        assert_eq!(quarters[0].label, "2026/Q2");
        assert_eq!(quarters[1].label, "2026/Q1");
        assert_eq!(quarters[2].label, "2025/Q4");

        let years = file.aggregate(HistoryTrafficViewType::Year, true);
        assert_eq!(years.len(), 2);
        assert_eq!(years[0].label, "2026");
        assert_eq!(years[0].total_kb, 1100);
    }

    #[test]
    fn atomic_save_and_reload() {
        let dir = std::env::temp_dir().join("tm_core_history_test");
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("history_traffic.dat");
        let _ = std::fs::remove_file(&file_path);

        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let mut hist = HistoryTrafficFile::new(today);
        hist.add_today_traffic_bytes(10 * 1024, 20 * 1024, today);
        hist.save(&file_path).unwrap();

        let reloaded = HistoryTrafficFile::load_with_today(&file_path, today).unwrap();
        assert_eq!(reloaded.today_traffic().up_kb, 10);
        assert_eq!(reloaded.today_traffic().down_kb, 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_history_dat_if_present() {
        let Some(path) = std::env::var_os("TRAFFICMONITOR_TEST_HISTORY") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        if path.exists() {
            let today = Local::now().date_naive();
            let loaded = HistoryTrafficFile::load_with_today(&path, today).unwrap();
            assert!(loaded.total_record_count() >= 1);
        }
    }

    #[test]
    fn merge_duplicates_and_calendar_grid() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let data = "\
lines: \"3\"
2026/12/27 10/20
2026/12/25 100/200
2026/12/25 50/50
";
        let file = HistoryTrafficFile::parse_str(data, today);
        assert_eq!(file.history_traffics().len(), 1);
        assert_eq!(file.history_traffics()[0].up_kb, 150);
        assert_eq!(file.history_traffics()[0].down_kb, 250);

        let grid = file.calendar_month(2026, 12, true);
        // 2026-12-01 is Tuesday -> col 2 in Sunday-first grid
        assert_eq!(grid[0][0].day, 0);
        assert_eq!(grid[0][1].day, 0);
        assert_eq!(grid[0][2].day, 1);
        let dec27 = grid.iter().flatten().find(|c| c.day == 27).unwrap();
        assert_eq!(dec27.total_kb, 30);
    }

    #[test]
    fn reconcile_partial_historical_days_and_bak_shadow_recovery() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let rust_partial = "\
lines: \"3\"
2026/12/29 277505/1707609
2026/12/28 3623729/13175096
2026/12/27 1436308/12616587
";
        let orig_partial = "\
lines: \"3\"
2026/12/29 277143/1669273
2026/12/28 3662192/13341163
2026/12/27 1436308/12616587
";
        let mut a = HistoryTrafficFile::parse_str(rust_partial, today);
        // Add 700 sub-KB remainder bytes in memory before reconciliation
        a.add_today_traffic_bytes(700, 900, today);
        let b = HistoryTrafficFile::parse_str(orig_partial, today);

        a.merge(&b, true, today);
        // Today keeps higher Rust KB + sub-KB remainder
        assert_eq!(a.today_traffic().up_kb, 277505);
        assert_eq!(a.today_traffic().down_kb, 1707609);
        assert_eq!(a.today_up_bytes(), 277505 * 1024 + 700);
        assert_eq!(a.today_down_bytes(), 1707609 * 1024 + 900);
        // Yesterday (2026/12/28) upgrades to higher Orig KB without double-counting!
        assert_eq!(a.history_traffics()[0].date_tuple(), (2026, 12, 28));
        assert_eq!(a.history_traffics()[0].up_kb, 3662192);
        assert_eq!(a.history_traffics()[0].down_kb, 13341163);
        // 2026/12/27 unchanged (not doubled)
        assert_eq!(a.history_traffics()[1].up_kb, 1436308);
        assert_eq!(a.history_traffics()[1].down_kb, 12616587);

        // Verify .bak shadow backup creation and automatic recovery if primary is truncated
        let dir = std::env::temp_dir().join("tm_core_history_bak_recovery");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dat = dir.join("history_traffic.dat");
        let bak = dir.join("history_traffic.dat.bak");

        a.save(&dat).unwrap();
        assert!(bak.exists(), "expected .bak shadow backup to be written");

        // Simulate truncated primary file missing historical days
        std::fs::write(&dat, "lines: \"1\"\n2026/12/29 100/200\n").unwrap();
        let recovered = HistoryTrafficFile::load_with_today(&dat, today).unwrap();
        assert_eq!(recovered.total_record_count(), 3);
        assert_eq!(recovered.today_traffic().up_kb, 277505);
        assert_eq!(recovered.history_traffics()[0].down_kb, 13341163);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

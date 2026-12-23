//! Duration, relative-time, elapsed and calendar formatting helpers.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `formatDuration(s)` (`Components.swift:185-190`):
/// `<10` -> `%.1f s`, `<60` -> `%.0f s`, `<3600` -> `%.0f min`, else `%.0f h`.
pub fn format_duration(s: f64) -> String {
    let s = s.max(0.0);
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 60.0 {
        format!("{s:.0} s")
    } else if s < 3600.0 {
        format!("{:.0} min", s / 60.0)
    } else {
        format!("{:.0} h", s / 3600.0)
    }
}

/// Popover elapsed timer: `"m:ss"`.
pub fn format_elapsed(s: f64) -> String {
    let secs = s.max(0.0).floor() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// `ago` in Popover Recent (`PopoverView.swift`):
/// `<3600` -> `{max(1, s/60)} m`; `<86400` -> `{s/3600} h`; else 3-letter weekday.
pub fn format_ago(started_unix: f64, now_unix: f64) -> String {
    let diff = (now_unix - started_unix).max(0.0) as u64;
    if diff < 3600 {
        format!("{} m", (diff / 60).max(1))
    } else if diff < 86400 {
        format!("{} h", diff / 3600)
    } else {
        weekday_short(started_unix).to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayGroup {
    Today,
    Yesterday,
    Earlier,
}

impl DayGroup {
    pub fn title(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::Earlier => "Earlier",
        }
    }
}

/// UTC day index (days since 1970-01-01).
fn day_number(unix_secs: f64) -> i64 {
    (unix_secs.floor() as i64).div_euclid(86400)
}

pub fn day_group(started_unix: f64, now_unix: f64) -> DayGroup {
    let d_now = day_number(now_unix);
    let d_then = day_number(started_unix);
    if d_then >= d_now {
        DayGroup::Today
    } else if d_then == d_now - 1 {
        DayGroup::Yesterday
    } else {
        DayGroup::Earlier
    }
}

pub fn weekday_short(unix_secs: f64) -> &'static str {
    // 1970-01-01 was Thursday (index 4 where Sun=0).
    let days = day_number(unix_secs);
    match (days + 4).rem_euclid(7) {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

/// Short `"HH:MM"` time string.
pub fn format_short_time(unix_secs: f64) -> String {
    let secs = (unix_secs.floor() as i64).rem_euclid(86400);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

/// `"{Today|Yesterday|d MMM} {short time}"` for History detail metadata.
pub fn format_day_and_time(started_unix: f64, now_unix: f64) -> String {
    let time = format_short_time(started_unix);
    match day_group(started_unix, now_unix) {
        DayGroup::Today => format!("Today {time}"),
        DayGroup::Yesterday => format!("Yesterday {time}"),
        DayGroup::Earlier => {
            let (_y, m, d) = civil_from_days(day_number(started_unix));
            let mon = match m {
                1 => "Jan",
                2 => "Feb",
                3 => "Mar",
                4 => "Apr",
                5 => "May",
                6 => "Jun",
                7 => "Jul",
                8 => "Aug",
                9 => "Sep",
                10 => "Oct",
                11 => "Nov",
                _ => "Dec",
            };
            format!("{d} {mon} {time}")
        }
    }
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> (year, month 1..=12, day 1..=31)).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_formatting() {
        assert_eq!(format_duration(0.0), "0.0 s");
        assert_eq!(format_duration(8.4), "8.4 s");
        assert_eq!(format_duration(14.0), "14 s");
        assert_eq!(format_duration(125.0), "2 min");
        assert_eq!(format_duration(7200.0), "2 h");
    }

    #[test]
    fn ago_and_elapsed() {
        let now = 1_700_000_000.0;
        assert_eq!(format_ago(now - 10.0, now), "1 m");
        assert_eq!(format_ago(now - 600.0, now), "10 m");
        assert_eq!(format_ago(now - 7200.0, now), "2 h");
        assert_eq!(format_ago(now - 90_000.0, now).len(), 3);
        assert_eq!(format_elapsed(67.0), "1:07");
        assert_eq!(format_elapsed(6.0), "0:06");
    }

    #[test]
    fn day_groups() {
        let now = 86400.0 * 20_000.0 + 43200.0;
        assert_eq!(day_group(now - 600.0, now), DayGroup::Today);
        assert_eq!(day_group(now - 86400.0, now), DayGroup::Yesterday);
        assert_eq!(day_group(now - 86400.0 * 3.0, now), DayGroup::Earlier);
    }
}

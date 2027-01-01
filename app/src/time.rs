//! Shared civil calendar, UTC/local date, and clock formatting helpers.

/// Converts UTC epoch ms to local civil (year, month, day, hour, minute).
#[cfg(windows)]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // Unix epoch (1970-01-01) in Windows FILETIME 100ns ticks since 1601-01-01.
    if let Some(ticks) = ms.checked_mul(10_000).and_then(|t| t.checked_add(116_444_736_000_000_000))
        && ticks >= 0
    {
        let ticks = ticks as u64;
        let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let mut utc = SYSTEMTIME::default();
        let mut loc = SYSTEMTIME::default();
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).is_ok()
            {
                return (loc.wYear as i64, loc.wMonth as i64, loc.wDay as i64, loc.wHour as i64, loc.wMinute as i64);
            }
        }
    }
    utc_parts(ms)
}

#[cfg(unix)]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1000);
    if let Ok(t) = libc::time_t::try_from(secs) {
        let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
        let ptr = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let tm = unsafe { tm.assume_init() };
            return (
                tm.tm_year as i64 + 1900,
                tm.tm_mon as i64 + 1,
                tm.tm_mday as i64,
                tm.tm_hour as i64,
                tm.tm_min as i64,
            );
        }
    }
    utc_parts(ms)
}

#[cfg(not(any(windows, unix)))]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    utc_parts(ms)
}

fn utc_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let secs = ms.div_euclid(1000).rem_euclid(86_400);
    (y, m, d, secs / 3600, (secs % 3600) / 60)
}

/// Epoch milliseconds to YYYY-MM-DD in UTC (for tracker API dates and deterministic formatting).
pub fn ymd_utc(ms: i64) -> String {
    let (y, m, d, _, _) = utc_parts(ms);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Epoch milliseconds to YYYY-MM-DD in the user's local timezone (DST-aware on Windows and Unix).
pub fn ymd(ms: i64) -> String {
    let (y, m, d, _, _) = local_parts(ms);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Civil Gregorian date (year, month 1..=12, day 1..=31) to days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let d = i64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Local civil day index since 1970-01-01 (Howard Hinnant's days_from_civil).
pub fn local_day(ms: i64) -> i64 {
    let (y, m, d, _, _) = local_parts(ms);
    days_from_civil(y, m as u32, d as u32)
}

fn format_iso_date(iso: &str, fmt: &str) -> String {
    if iso.len() < 10 || !iso.is_ascii() || iso.as_bytes()[4] != b'-' || iso.as_bytes()[7] != b'-' {
        return iso.to_owned();
    }
    let (y, m, d) = (&iso[..4], &iso[5..7], &iso[8..10]);
    match fmt {
        "dmy" => format!("{d}/{m}/{y}"),
        "mdy" => format!("{m}/{d}/{y}"),
        "short" => {
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let name = MONTHS[m.parse::<usize>().unwrap_or(1).clamp(1, 12) - 1];
            let day = d.trim_start_matches('0');
            format!("{} {name} {y}", if day.is_empty() { d } else { day })
        }
        _ => iso.to_owned(),
    }
}

/// Formats a Unix millisecond timestamp as a UTC civil date (e.g. tracker start/finish dates) honoring `fmt`.
pub fn format_date_utc(ms: i64, fmt: &str) -> String {
    format_iso_date(&ymd_utc(ms), if fmt.is_empty() { "short" } else { fmt })
}

/// Formats a Unix millisecond timestamp in local time, respecting relative-timestamp and date-format prefs.
pub fn format_date(ms: i64, relative: bool, fmt: &str) -> String {
    if relative {
        let now = crate::store::now_ms();
        let diff = now.saturating_sub(ms);
        // Days 0..13 use the unified relative ladder aligned to local calendar days so items under
        // `WED 30 DEC` never say `"Yesterday"`; day 14+ uses `date_fmt` (defaulting to `"short"`).
        if (-300_000..14 * 86_400_000).contains(&diff) {
            let clamped = ms.min(now);
            let mins = (now - clamped).max(0) / 60_000;
            let day_diff = local_day(now) - local_day(clamped);
            if mins < 1 {
                return "just now".into();
            } else if mins < 60 {
                return format!("{mins} min ago");
            } else if day_diff <= 0 {
                return format!("{}h ago", mins / 60);
            } else if day_diff == 1 {
                return "Yesterday".into();
            } else if day_diff < 7 {
                return format!("{day_diff} days ago");
            } else if day_diff < 14 {
                return "1 week ago".into();
            }
        }
        return format_iso_date(&ymd(ms), if fmt.is_empty() { "short" } else { fmt });
    }
    format_iso_date(&ymd(ms), fmt)
}

/// Formats local clock time in 12h or 24h style.
pub fn format_clock(ms: i64, mode: &str) -> String {
    let (_, _, _, h, m) = local_parts(ms);
    if mode == "12h" {
        let suffix = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 { 0 => 12, x => x };
        format!("{h12}:{m:02} {suffix}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn formats_dates() {
        assert_eq!(super::ymd_utc(0), "1970-01-01");
        assert_eq!(super::ymd_utc(951_782_400_000), "2000-02-29");
        assert_eq!(super::ymd_utc(1_763_337_600_000), "2025-11-17");
        assert_eq!(super::format_iso_date("2025-11-17", ""), "2025-11-17");
        assert_eq!(super::format_iso_date("2025-11-17", "dmy"), "17/11/2025");
        assert_eq!(super::format_iso_date("2025-11-17", "mdy"), "11/17/2025");
        assert_eq!(super::format_iso_date("2025-11-17", "short"), "17 Nov 2025");
        assert_eq!(super::format_iso_date("2025-11", "dmy"), "2025-11");
        assert_eq!(super::format_iso_date("今日は", "short"), "今日は");
        assert_eq!(super::format_iso_date("2025-01-00", "short"), "00 Jan 2025");
        assert_eq!(super::ymd(1_763_337_600_000).len(), 10);
    }
    #[test]
    fn days_from_civil_handles_epoch_leap_and_pre_epoch() {
        assert_eq!(super::days_from_civil(1970, 1, 1), 0);
        assert_eq!(super::days_from_civil(1969, 12, 31), -1);
        assert_eq!(super::days_from_civil(2000, 2, 29), 11_016);
        assert_eq!(super::days_from_civil(1900, 3, 1) - super::days_from_civil(1900, 2, 28), 1);
        assert_eq!(super::days_from_civil(-1, 12, 31) + 1, super::days_from_civil(0, 1, 1));
    }
    #[test]
    fn format_date_uses_week_ladder_then_requested_format() {
        let now = crate::store::now_ms();
        assert_eq!(super::format_date(now - 9 * 86_400_000, true, "short"), "1 week ago");
        assert_eq!(super::format_date(now - 2 * 86_400_000, true, ""), "2 days ago");
        let old = super::format_date(now - 20 * 86_400_000, true, "short");
        assert!(!old.contains('-'), "expected short date after 14 days, got {old}");
        let old_default = super::format_date(now - 20 * 86_400_000, true, "");
        assert!(!old_default.contains('-'), "expected short date for empty fmt when relative, got {old_default}");
    }
}

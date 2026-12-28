//! Upload timestamps and the rest of the Updates screen use UTC dates.
use serde_json::Value;

pub const DAY: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forecast {
    pub interval: i64,
    pub due: i64,
}

#[cfg(test)]
pub fn predict(manga: &Value, chapters: &[Value], today: i64) -> Option<Forecast> {
    predict_with_status(manga["status"].as_i64(), chapters, today)
}

pub fn predict_with_status(status: Option<i64>, chapters: &[Value], today: i64) -> Option<Forecast> {
    if matches!(status, Some(2 | 4 | 5 | 6)) {
        return None;
    }
    let mut dates: Vec<_> = chapters.iter().filter_map(|c| c["dateUpload"].as_i64())
        .map(|ms| ms / DAY).filter(|&d| d > 0 && d <= today).collect();
    dates.sort_unstable_by(|a, b| b.cmp(a));
    dates.dedup();
    if dates.len() < 3 { return None }
    // Same-day batches count once. Limit the median to recent release history.
    let mut gaps: Vec<_> = dates.windows(2).take(10).map(|pair| pair[0] - pair[1]).collect();
    gaps.sort_unstable();
    let interval = (gaps[(gaps.len() - 1) / 2] + gaps[gaps.len() / 2] + 1) / 2;
    if interval > 90 || today - dates[0] > (interval * 3).max(30) { return None }
    Some(Forecast { interval, due: dates[0] + interval })
}

pub fn month_start(day: i64) -> i64 {
    let date = crate::manga::ymd_utc(day * DAY);
    day + 1 - date.rsplit('-').next().and_then(|d| d.parse::<i64>().ok()).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn median_ignores_batches_outliers_and_future_dates() {
        let chapters = [110, 100, 100, 94, 88, 34, 0].map(|d| json!({"dateUpload": d * DAY}));
        assert_eq!(predict(&Value::Null, &chapters, 101), Some(Forecast { interval: 6, due: 106 }));
        assert_eq!(predict(&json!({"status": 2}), &chapters, 101), None);
        assert_eq!(predict(&Value::Null, &chapters, 200), None);
        assert_eq!(predict(&Value::Null, &chapters[..3], 101), None);
    }

    #[test]
    fn month_navigation_handles_leap_days_and_new_year() {
        assert_eq!(month_start(19782), 19754);
        assert_eq!(month_start(19754 + 32), 19783);
        assert_eq!(month_start(19723 - 1), 19692);
    }
}

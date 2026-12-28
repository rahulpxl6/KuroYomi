//! Release interval forecasting using consistent civil days (DST-aware local days for live UI, UTC helper for deterministic tests).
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

fn predict_with_day_fn(
    status: Option<i64>,
    chapters: &[Value],
    today: i64,
    day_of: impl Fn(i64) -> i64,
) -> Option<Forecast> {
    if matches!(status, Some(2 | 4 | 5 | 6)) {
        return None;
    }
    let mut dates: Vec<_> = chapters
        .iter()
        .filter_map(|c| c["dateUpload"].as_i64())
        .map(day_of)
        .filter(|&d| d > 0 && d <= today)
        .collect();
    dates.sort_unstable_by(|a, b| b.cmp(a));
    dates.dedup();
    if dates.len() < 3 {
        return None;
    }
    // Same-day batches count once. Limit the median to recent release history.
    let mut gaps: Vec<_> = dates.windows(2).take(10).map(|pair| pair[0] - pair[1]).collect();
    gaps.sort_unstable();
    let interval = (gaps[(gaps.len() - 1) / 2] + gaps[gaps.len() / 2] + 1) / 2;
    if interval > 90 || today - dates[0] > (interval * 3).max(30) {
        return None;
    }
    Some(Forecast { interval, due: dates[0] + interval })
}

#[cfg(test)]
pub fn predict_with_status(status: Option<i64>, chapters: &[Value], today: i64) -> Option<Forecast> {
    predict_with_day_fn(status, chapters, today, |ms| ms.div_euclid(DAY))
}

/// Predicts next release using DST-aware local civil days for both chapter uploads and `today`,
/// honoring `SeriesOverride.status` via `Store::effective_status`.
pub fn predict_local(status: Option<i64>, chapters: &[Value], today_local_day: i64) -> Option<Forecast> {
    predict_with_day_fn(status, chapters, today_local_day, crate::manga::local_day)
}

/// Returns the first civil day index of the month containing `day` (pure calendar bijection; works for local or UTC day indices).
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
    fn override_status_and_local_day_forecast() {
        let base_ms = 100 * DAY + 12 * 3_600_000;
        let t0 = crate::manga::local_day(base_ms);
        let chapters = [100, 93, 86].map(|d| json!({"dateUpload": d * DAY + 12 * 3_600_000}));
        // Raw completed series overridden to Ongoing should forecast; Ongoing overridden to Completed/Hiatus returns None.
        assert_eq!(predict_local(Some(1), &chapters, t0 + 1), Some(Forecast { interval: 7, due: t0 + 7 }));
        assert_eq!(predict_local(Some(2), &chapters, t0 + 1), None);
        assert_eq!(predict_local(Some(6), &chapters, t0 + 1), None);
        // Custom 23h/25h DST-like day gaps still yield civil day intervals when day_of maps accurately.
        let dst_chapters = [0, 23, 48].map(|h| json!({"dateUpload": 1_000 * DAY + h * 3_600_000}));
        assert_eq!(
            predict_with_day_fn(Some(1), &dst_chapters, 1_002, |ms| match (ms - 1_000 * DAY) / 3_600_000 {
                0 => 1_000,
                23 => 1_001,
                _ => 1_002,
            }),
            Some(Forecast { interval: 1, due: 1_003 })
        );
    }

    #[test]
    fn month_navigation_handles_leap_days_and_new_year() {
        assert_eq!(month_start(19782), 19754);
        assert_eq!(month_start(19754 + 32), 19783);
        assert_eq!(month_start(19723 - 1), 19692);
    }
}

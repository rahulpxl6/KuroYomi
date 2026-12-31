//! Reading statistics and activity insights computed from the local library and reading sessions.

use crate::store::{SessionStat, Store, now_ms};
use crate::{fonts, scrollbar::scrollbar, theme, u, ui};
use gpui::{AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, rgb};
use std::collections::{BTreeMap, HashMap};

pub enum StatsEvent {
    OpenHistory,
    OpenBrowse,
}

impl EventEmitter<StatsEvent> for StatsView {}

pub struct StatsView {
    store: Entity<Store>,
    registry: Entity<crate::registry::Registry>,
    scroll: ScrollHandle,
    hm_scroll: ScrollHandle,
    snapshot: Option<(Summary, bool, i64)>,
    load_error: Option<String>,
    selected_year: Option<String>,
    available_years: Vec<String>,
    sessions_cache: Vec<SessionStat>,
    snapshot_gen: u64,
    load_gen: u64,
    loading: Option<gpui::Task<()>>,
    downloaded_info: Option<(usize, u64)>,
    dl_loading: bool,
    dl_gen: u64,
    dl_completed_gen: u64,
    data_gen_seen: (u64, u64, u64, u64, u64),
    dl_gen_seen: (u64, u64),
    recap_copied: Option<std::time::Instant>,
    recap_task: Option<gpui::Task<()>>,
}

impl StatsView {
    pub fn new(store: Entity<Store>, registry: Entity<crate::registry::Registry>, cx: &mut Context<Self>) -> Self {
        let downloads = crate::downloads::get(cx);
        let dl_completed_gen = downloads.read(cx).completed_gen;
        let (data_gen_seen, dl_gen_seen) = {
            let s = store.read(cx);
            (
                (s.library_gen(), s.history_gen(), s.progress_gen(), s.overrides_gen(), s.prefs_gen()),
                (s.library_gen(), s.downloads_gen()),
            )
        };
        cx.observe(&downloads, |this, dl, cx| {
            let cg = dl.read(cx).completed_gen;
            let dl_g = {
                let s = this.store.read(cx);
                (s.library_gen(), s.downloads_gen())
            };
            if cg != this.dl_completed_gen || dl_g != this.dl_gen_seen {
                this.dl_completed_gen = cg;
                this.dl_gen_seen = dl_g;
                this.downloaded_info = None;
                this.dl_loading = false;
                this.dl_gen = this.dl_gen.wrapping_add(1);
                cx.notify();
            }
        }).detach();
        let mut reg_seen = {
            let r = registry.read(cx);
            (r.ready, r.sources.len())
        };
        cx.observe(&registry, move |this, reg, cx| {
            let cur = {
                let r = reg.read(cx);
                (r.ready, r.sources.len())
            };
            if cur != reg_seen {
                reg_seen = cur;
                this.downloaded_info = None;
                this.dl_loading = false;
                this.dl_gen = this.dl_gen.wrapping_add(1);
                cx.notify();
            }
        }).detach();
        cx.observe(&store, |this, store, cx| {
            let s = store.read(cx);
            let data_g = (s.library_gen(), s.history_gen(), s.progress_gen(), s.overrides_gen(), s.prefs_gen());
            let dl_g = (s.library_gen(), s.downloads_gen());
            let mut changed = false;
            if data_g != this.data_gen_seen {
                let data_changed = (data_g.0, data_g.1, data_g.2, data_g.3) != (this.data_gen_seen.0, this.data_gen_seen.1, this.data_gen_seen.2, this.data_gen_seen.3);
                this.data_gen_seen = data_g;
                if data_changed {
                    this.load_gen = this.load_gen.wrapping_add(1);
                    this.loading = None;
                }
                changed = true;
            }
            if dl_g != this.dl_gen_seen {
                this.dl_gen_seen = dl_g;
                this.downloaded_info = None;
                this.dl_loading = false;
                this.dl_gen = this.dl_gen.wrapping_add(1);
                changed = true;
            }
            if changed {
                cx.notify();
            }
        }).detach();
        StatsView {
            store,
            registry,
            snapshot: None,
            load_error: None,
            selected_year: None,
            available_years: vec![],
            sessions_cache: vec![],
            snapshot_gen: u64::MAX,
            load_gen: 0,
            loading: None,
            downloaded_info: None,
            dl_loading: false,
            dl_gen: 0,
            dl_completed_gen,
            data_gen_seen,
            dl_gen_seen,
            recap_copied: None,
            recap_task: None,
            scroll: ScrollHandle::default(),
            hm_scroll: ScrollHandle::default(),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct HeatmapWeek {
    pub month_label: &'static str,
    /// 7 slots (Mon..Sun): `None` for future days beyond today.
    pub cells: Vec<Option<(usize, String, usize)>>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Summary {
    pub series_count: usize,
    pub completed_series: usize,
    pub unstarted_series: usize,
    pub tracked_series: usize,
    pub total_chapters: usize,
    pub mean_tenths: Option<u32>,
    pub total_chapters_read: usize,
    pub total_pages_read: u64,
    pub total_seconds: u64,
    pub current_streak: usize,
    pub longest_streak: usize,
    pub year_longest_streak: usize,
    pub status_counts: Vec<(&'static str, usize)>,
    pub category_counts: Vec<(String, usize)>,
    pub top_genres: Vec<(String, usize)>,
    pub top_sources: Vec<(String, usize)>,
    pub year_top_genre: Option<String>,
    pub year_top_source: Option<String>,
    pub daily_activity: BTreeMap<String, u64>,
    pub heatmap_weeks: Vec<HeatmapWeek>,
    pub year_pages: u64,
    pub year_chapters: u64,
    pub year_seconds: u64,
    pub year_days: usize,
    pub year_label: String,
}

fn heatmap_level(val: u64, max_day: u64) -> usize {
    if val == 0 || max_day == 0 {
        return 0;
    }
    let ratio = val as f64 / max_day as f64;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.50 {
        2
    } else if ratio <= 0.75 {
        3
    } else {
        4
    }
}

fn heatmap_color(level: usize) -> gpui::Rgba {
    match level {
        0 => rgb(theme::hover()),
        1 => theme::with_alpha(theme::accent(), 0x55),
        2 => theme::with_alpha(theme::accent(), 0x8C),
        3 => theme::with_alpha(theme::accent(), 0xC4),
        _ => theme::with_alpha(theme::accent(), 0xFF),
    }
}

pub(crate) fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn weekday_mon0(ymd: &str) -> Option<i64> {
    // parse_day_number(1970-01-01) == 0 (Thursday = 3 when Monday = 0).
    Some((parse_day_number(ymd)? + 3).rem_euclid(7))
}

fn month_abbr(ymd: &str) -> &'static str {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = ymd.get(5..7).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
    MONTHS[m.saturating_sub(1).min(11)]
}

fn format_duration(seconds: u64) -> String {
    if seconds == 0 {
        return "0m".into();
    }
    let hours = seconds / 3600;
    let mins = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{seconds}s")
    }
}

/// Computes current and longest daily reading streaks from YYYY-MM-DD day keys.
pub fn compute_streaks(days: &[String], today: &str) -> (usize, usize) {
    let mut unique: Vec<i64> = days.iter().filter_map(|d| parse_day_number(d)).collect();
    unique.sort_unstable();
    unique.dedup();
    if unique.is_empty() {
        return (0, 0);
    }
    let mut longest = 1usize;
    let mut run = 1usize;
    for pair in unique.windows(2) {
        if pair[1] == pair[0] + 1 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 1;
        }
    }
    let Some(today_num) = parse_day_number(today) else { return (0, longest) };
    let last = *unique.last().unwrap();
    let current = if last == today_num || last == today_num - 1 {
        let mut c = 1usize;
        for pair in unique.windows(2).rev() {
            if pair[1] == pair[0] + 1 {
                c += 1;
            } else {
                break;
            }
        }
        c
    } else {
        0
    };
    (current, longest)
}

/// Converts YYYY-MM-DD to a civil day index (Howard Hinnant algorithm).
pub fn parse_day_number(ymd: &str) -> Option<i64> {
    let mut it = ymd.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as u64;
    Some(era * 146097 + doe as i64 - 719468)
}

fn day_key_from_local(today_day: i64, days_ago: i64) -> String {
    crate::time::ymd_utc((today_day - days_ago) * 86_400_000)
}

// Give each rated series one vote, even when linked to multiple trackers.
fn rating(tracks: &[crate::store::Track]) -> Option<f32> {
    let mut total = 0.;
    let mut count = 0;
    for track in tracks {
        let max = match track.tracker {
            1 | 7 => 10.,
            2 | 11 => 100.,
            3 => 20.,
            _ => continue,
        };
        if track.score > 0. && track.score <= max {
            total += track.score * 10. / max;
            count += 1;
        }
    }
    (count > 0).then(|| total / count as f32)
}

#[cfg(test)]
pub fn summarize(store: &Store, sessions: &[SessionStat], today_ms: i64) -> Summary {
    summarize_for_year(store, sessions, today_ms, None)
}

pub fn summarize_for_year(store: &Store, sessions: &[SessionStat], today_ms: i64, selected_year: Option<&str>) -> Summary {
    let lib: Vec<_> = store
        .library()
        .into_iter()
        .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
        .collect();
    let hidden_cats = &store.prefs().hidden_categories;
    let cats: Vec<_> = store
        .categories()
        .into_iter()
        .filter(|c| !store.hides_category(c.id) && !hidden_cats.contains(&c.id))
        .collect();
    let mut cat_map: HashMap<i64, usize> = HashMap::new();
    let mut total_chapters = 0;
    let mut scores = 0.;
    let mut rated = 0;
    let mut total_chapters_read = 0usize;
    let mut completed_series = 0usize;
    let mut unstarted_series = 0usize;
    let mut tracked_series = 0usize;
    let mut status_map: [usize; 5] = [0; 5]; // Ongoing, Completed, Hiatus, Cancelled, Other
    let mut genres: HashMap<String, (String, usize)> = HashMap::new();
    let mut sources: HashMap<String, (String, usize)> = HashMap::new();

    for s in &lib {
        let (read_n, total_ch, loaded) = if !s.chapters_loaded {
            // `unread_count` tracks `new_flags`, not total unread (`not_read`), so never infer read count when unloaded.
            (0usize, s.chapter_count, false)
        } else {
            let counted = s.counted();
            let read_n = s.read_flags(&counted).into_iter().filter(|&r| r).count();
            (read_n, counted.len(), true)
        };
        total_chapters_read += read_n;
        total_chapters += total_ch;
        if let Some(score) = rating(&s.tracks) {
            scores += score;
            rated += 1;
        }
        if loaded && total_ch > 0 && read_n >= total_ch {
            completed_series += 1;
        }
        if loaded && (read_n > 0 || s.progress.is_some()) {
            // Track started explicitly instead of inverting `unstarted_series`, which falsely counted unloaded series.
        } else if !loaded && (s.progress.is_some() || s.marks.values().any(|&v| v)) {
            // Known started even while chapters are unloaded.
        } else {
            unstarted_series += 1;
        }
        if !s.tracks.is_empty() {
            tracked_series += 1;
        }
        for &cid in &s.categories {
            *cat_map.entry(cid).or_insert(0) += 1;
        }
        match store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()).unwrap_or(0) {
            1 => status_map[0] += 1,
            2 | 4 => status_map[1] += 1,
            6 => status_map[2] += 1,
            5 => status_map[3] += 1,
            _ => status_map[4] += 1,
        }
        let ov_genre = store.override_for(&s.source, s.url()).map(|o| o.genre.trim()).filter(|g| !g.is_empty());
        let genre_list: Vec<String> = if let Some(raw) = ov_genre {
            raw.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect()
        } else {
            match &s.manga["genre"] {
                serde_json::Value::Array(arr) => arr.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect(),
                serde_json::Value::String(raw) => raw.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect(),
                _ => vec![],
            }
        };
        for g in genre_list {
            let entry = genres.entry(g.to_lowercase()).or_insert_with(|| (g, 0));
            entry.1 += 1;
        }
        let src_entry = sources.entry(s.source.clone()).or_insert_with(|| (s.source_name.clone(), 0));
        src_entry.1 += 1;
    }

    let mut category_counts: Vec<(String, usize)> = cats
        .into_iter()
        .filter_map(|c| {
            let n = cat_map.get(&c.id).copied().unwrap_or(0);
            (n > 0).then_some((c.name, n))
        })
        .collect();
    category_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::chapter_num::natural_cmp(&a.0, &b.0)));
    category_counts.truncate(8);

    let today_day = crate::time::local_day(today_ms);
    let today = crate::time::ymd_utc(today_day * 86_400_000);
    let default_year = today.get(0..4).unwrap_or("—").to_string();
    let year_label = selected_year
        .filter(|y| y.len() == 4)
        .map(str::to_string)
        .unwrap_or(default_year);
    let year_prefix = format!("{year_label}-");
    let mut total_pages_read = 0u64;
    let mut total_seconds = 0u64;
    let mut year_pages = 0u64;
    let mut year_chapters = 0u64;
    let mut year_seconds = 0u64;
    let mut year_days_set = std::collections::HashSet::new();
    let mut year_genres: HashMap<String, (String, u64)> = HashMap::new();
    let mut year_sources: HashMap<String, (String, u64)> = HashMap::new();
    let mut daily_activity: BTreeMap<String, u64> = BTreeMap::new();
    for st in sessions {
        let Some((src, url)) = st.series_key.split_once('\u{1}') else {
            continue;
        };
        let series = store.get(src, url);
        let visible = match series {
            Some(s) => {
                store.is_visible(crate::store::Area::Library, s, false)
                    && store.is_visible(crate::store::Area::History, s, false)
            }
            None => {
                !store.hides(crate::store::Area::Library, src)
                    && !store.hides(crate::store::Area::History, src)
            }
        };
        if !visible {
            continue;
        }
        total_pages_read = total_pages_read.saturating_add(st.pages);
        total_seconds = total_seconds.saturating_add(st.seconds);
        if st.day.starts_with(&year_prefix) {
            year_pages = year_pages.saturating_add(st.pages);
            year_chapters = year_chapters.saturating_add(st.chapters);
            year_seconds = year_seconds.saturating_add(st.seconds);
            year_days_set.insert(st.day.clone());
            let weight = if st.chapters > 0 { st.chapters } else { 0 };
            let src_weight = weight.max(if st.pages > 0 { 1 } else { 0 });
            if let Some(s) = series {
                let s_entry = year_sources.entry(s.source.clone()).or_insert_with(|| (s.source_name.clone(), 0));
                s_entry.1 = s_entry.1.saturating_add(src_weight);
                let ov_g = store.override_for(&s.source, s.url()).map(|o| o.genre.trim()).filter(|g| !g.is_empty());
                let g_list: Vec<String> = if let Some(raw) = ov_g {
                    raw.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect()
                } else {
                    match &s.manga["genre"] {
                        serde_json::Value::Array(arr) => arr.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect(),
                        serde_json::Value::String(raw) => raw.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect(),
                        _ => vec![],
                    }
                };
                for g in g_list {
                    let g_entry = year_genres.entry(g.to_lowercase()).or_insert_with(|| (g, 0));
                    g_entry.1 = g_entry.1.saturating_add(src_weight);
                }
            } else if src_weight > 0 {
                // Still credit deleted series to their source ID so historical Year in Review stays accurate.
                let s_entry = year_sources.entry(src.to_string()).or_insert_with(|| (src.to_string(), 0));
                s_entry.1 = s_entry.1.saturating_add(src_weight);
            }
        }
        let act = st.pages.max(st.chapters.saturating_mul(10)).max(1);
        let entry = daily_activity.entry(st.day.clone()).or_insert(0);
        *entry = entry.saturating_add(act);
    }
    let year_days = year_days_set.len();

    let days: Vec<String> = daily_activity.keys().cloned().collect();
    let (current_streak, longest_streak) = compute_streaks(&days, &today);
    let year_day_vec: Vec<String> = year_days_set.into_iter().collect();
    let (_, year_longest_streak) = compute_streaks(&year_day_vec, &today);

    let today_dow = weekday_mon0(&today).unwrap_or(0);
    let weeks = 32usize;
    let oldest_offset = ((weeks - 1) as i64) * 7 + today_dow;
    let oldest_key = day_key_from_local(today_day, oldest_offset);
    // Scale heatmap levels against the visible 32-week window so an old spike doesn't flatten recent weeks.
    let max_day = daily_activity
        .range(oldest_key..=today)
        .map(|(_, &v)| v)
        .max()
        .unwrap_or(1)
        .max(1);
    let mut heatmap_weeks = Vec::with_capacity(weeks);
    let mut last_month = "";
    for w in (0..weeks).rev() {
        let mon_offset = (w as i64) * 7 + today_dow;
        let next_mon_starts_month = w > 0 && {
            let next_mon_offset = ((w - 1) as i64) * 7 + today_dow;
            (0..7i64).any(|d| {
                let off = next_mon_offset - d;
                off >= 0 && day_key_from_local(today_day, off).ends_with("-01")
            })
        };
        let mut week_month = "";
        let mut cells = Vec::with_capacity(7);
        for dow in 0..7i64 {
            let days_ago = mon_offset - dow;
            if days_ago < 0 {
                cells.push(None);
                continue;
            }
            let key = day_key_from_local(today_day, days_ago);
            if week_month.is_empty() && ((dow == 0 && !next_mon_starts_month) || key.ends_with("-01")) {
                let m = month_abbr(&key);
                if m != last_month {
                    week_month = m;
                }
            }
            let val = daily_activity.get(&key).copied().unwrap_or(0);
            let level = heatmap_level(val, max_day);
            let tip = if val == 0 {
                format!("{key} · no reading logged")
            } else if val == 1 {
                format!("{key} · 1 chapter/page read")
            } else {
                format!("{key} · {} chapters/pages read", fmt_num(val))
            };
            cells.push(Some((w * 7 + dow as usize, tip, level)));
        }
        if !week_month.is_empty() {
            last_month = week_month;
        }
        heatmap_weeks.push(HeatmapWeek { month_label: week_month, cells });
    }

    let mut top_genres: Vec<(String, usize)> = genres.into_values().collect();
    top_genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::chapter_num::natural_cmp(&a.0, &b.0)));
    top_genres.truncate(8);

    let mut top_sources: Vec<(String, usize)> = sources.into_values().collect();
    top_sources.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::chapter_num::natural_cmp(&a.0, &b.0)));
    top_sources.truncate(8);

    let year_top_genre = year_genres
        .into_values()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| crate::chapter_num::natural_cmp(&b.0, &a.0)))
        .map(|(g, _)| g);
    let year_top_source = year_sources
        .into_values()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| crate::chapter_num::natural_cmp(&b.0, &a.0)))
        .map(|(s, _)| s);

    Summary {
        series_count: lib.len(),
        completed_series,
        unstarted_series,
        tracked_series,
        total_chapters,
        mean_tenths: (rated > 0).then(|| (scores * 10. / rated as f32).round() as u32),
        total_chapters_read,
        total_pages_read,
        total_seconds,
        current_streak,
        longest_streak,
        year_longest_streak,
        status_counts: vec![
            ("Ongoing", status_map[0]),
            ("Completed", status_map[1]),
            ("Hiatus", status_map[2]),
            ("Canceled", status_map[3]),
            ("Unknown", status_map[4]),
        ],
        category_counts,
        top_genres,
        top_sources,
        year_top_genre,
        year_top_source,
        daily_activity,
        heatmap_weeks,
        year_pages,
        year_chapters,
        year_seconds,
        year_days,
        year_label,
    }
}

fn kpi(label: &'static str, value: String, sub: String, delta: Option<(gpui::SharedString, ui::StatusTone)>, accent_value: bool) -> gpui::Div {
    ui::kpi_cell(label, value, sub, delta, accent_value)
}

fn recap_tip(value: &str) -> Option<String> {
    (!value.is_empty() && value != "—").then(|| value.to_string())
}

fn recap_metric(id: &'static str, value: String, label: String, show_tip: bool) -> gpui::Div {
    let tip = show_tip.then(|| recap_tip(&value)).flatten();
    let label_tip = label.clone();
    let val_el = div()
        .id(id)
        .min_w_0()
        .max_w_full()
        .truncate()
        .font_family(fonts::display())
        .text_size(u(24.))
        .font_weight(FontWeight::BOLD)
        .child(value);
    let val_el = match tip {
        Some(t) => val_el.tooltip(move |_, cx| cx.new(|_| crate::Tip(t.clone().into())).into()).into_any_element(),
        None => val_el.into_any_element(),
    };
    div()
        .flex_1()
        .min_w(u(140.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(u(2.))
        .child(val_el)
        .child(
            div()
                .id(gpui::SharedString::from(format!("{id}-lbl")))
                .min_w_0()
                .max_w_full()
                .truncate()
                .text_size(u(11.5))
                .text_color(rgb(theme::muted()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(label_tip.clone().into())).into())
                .child(label),
        )
}

fn bar_section(title: &'static str, items: Vec<(String, usize)>, color: u32) -> gpui::Div {
    let r = crate::design::resolved();
    let max_v = items.iter().map(|(_, v)| *v).max().unwrap_or(1).max(1);
    let mut box_ = ui::apply_surface_rim(
        div()
            .flex_1()
            .min_w(u(220.))
            .max_w_full()
            .p(u(18.))
            .rounded(u(r.radii.card))
            .bg(rgb(theme::surface()))
            .flex()
            .flex_col()
            .gap(u(12.))
            .child(ui::section_label(title, None)),
        &r,
        r.radii.card,
    );
    if items.iter().all(|(_, v)| *v == 0) {
        return box_.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child("No data yet."));
    }
    for (idx, (name, count)) in items.into_iter().filter(|(_, v)| *v > 0).enumerate() {
        let pct = (count as f32 / max_v as f32).clamp(0.03, 1.0);
        let tip = name.clone();
        box_ = box_.child(
            div()
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .text_size(u(13.))
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("stats-bar-{title}-{idx}")))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(theme::body()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                                .child(name),
                        )
                        .child(div().flex_none().font_family(fonts::mono()).text_size(u(11.5)).text_color(rgb(theme::muted())).child(count.to_string())),
                )
                .child(
                    div()
                        .w_full()
                        .h(u(6.))
                        .rounded(u(r.radii.pill))
                        .bg(rgb(theme::hover()))
                        .overflow_hidden()
                        .child(div().h_full().w(gpui::relative(pct)).rounded(u(r.radii.pill)).bg(rgb(color))),
                ),
        );
    }
    box_
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let day = crate::time::local_day(now);
        let need_refresh = self.snapshot_gen != self.load_gen
            || self.snapshot.as_ref().is_none_or(|(_, _, d)| *d != day);
        if need_refresh && self.loading.is_none() {
            let seq = self.load_gen;
            let sel_year = self.selected_year.clone();
            let sessions = self.store.read(cx).session_stats_checked(cx);
            self.loading = Some(cx.spawn(async move |this, cx| {
                let res = sessions.await;
                let _ = this.update(cx, |this, cx| {
                    let cur_now = now_ms();
                    let cur_day = crate::time::local_day(cur_now);
                    let cur_year = crate::time::ymd_utc(cur_day * 86_400_000).get(0..4).unwrap_or("2026").to_string();
                    let (sessions, err) = match res {
                        Ok(s) => (s, None),
                        Err(e) => (vec![], Some(e)),
                    };
                    let mut years: Vec<String> = sessions
                        .iter()
                        .filter_map(|s| s.day.get(0..4).filter(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit())).map(str::to_string))
                        .collect();
                    years.push(cur_year);
                    years.sort();
                    years.dedup();
                    let chosen = sel_year.filter(|y| years.contains(y)).or_else(|| years.last().cloned());
                    let summary = summarize_for_year(this.store.read(cx), &sessions, cur_now, chosen.as_deref());
                    this.load_error = err;
                    this.available_years = years;
                    this.selected_year = chosen;
                    this.snapshot = Some((summary, !sessions.is_empty(), cur_day));
                    this.sessions_cache = sessions;
                    this.snapshot_gen = seq;
                    this.loading = None;
                    cx.notify();
                });
            }));
        }
        let Some((summary, has_sessions, _)) = self.snapshot.clone() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(ui::empty_state("icons/refresh.svg", "Loading statistics…", "Computing reading totals and activity history.", None));
        };
        if self.downloaded_info.is_none() && !self.dl_loading {
            self.dl_loading = true;
            let generation = self.dl_gen;
                let (hidden_pairs, hidden_src_dirs, safe_src_dirs, hidden_bare_names, hidden_src_ids) = {
                let store = self.store.read(cx);
                let reg = self.registry.read(cx);
                // Match `downloads::source_dir()` verbatim (sanitize the combined `"Name (LANG)"` string).
                let dir_key = |name: &str, lang: &str| {
                    crate::downloads::valid_name(&format!("{} ({})", name, lang.to_uppercase()), 240).to_lowercase()
                };
                let mut pairs = std::collections::HashSet::new();
                let mut hidden_dirs = std::collections::HashSet::new();
                let mut safe_dirs = std::collections::HashSet::new();
                let mut bare_names: Vec<String> = Vec::new();
                let mut hidden_ids = std::collections::HashSet::new();
                let mut lang_by_id: HashMap<String, String> = HashMap::new();
                for info in &reg.sources {
                    lang_by_id.insert(info.id.clone(), info.lang.clone());
                    let key = dir_key(&info.name, &info.lang);
                    if store.hides(crate::store::Area::Downloaded, &info.id)
                        || store.hides(crate::store::Area::Library, &info.id)
                    {
                        hidden_dirs.insert(key);
                        hidden_ids.insert(info.id.clone());
                    } else {
                        safe_dirs.insert(key);
                    }
                }
                for s in store.all_series() {
                    let lang = lang_by_id.get(&s.source).map(String::as_str).unwrap_or("");
                    let sdir = if !lang.is_empty() {
                        Some(dir_key(&s.source_name, lang))
                    } else {
                        None
                    };
                    if store.hides(crate::store::Area::Downloaded, &s.source)
                        || store.hides(crate::store::Area::Library, &s.source)
                    {
                        hidden_ids.insert(s.source.clone());
                        if let Some(ref d) = sdir {
                            hidden_dirs.insert(d.clone());
                        } else {
                            bare_names.push(s.source_name.clone());
                        }
                    }
                    if !store.is_visible(crate::store::Area::Downloaded, s, false)
                        || !store.is_visible(crate::store::Area::Library, s, false)
                    {
                        let t_key = crate::downloads::valid_name(s.title(), 240).to_lowercase();
                        if let Some(d) = sdir {
                            pairs.insert((d, t_key));
                        } else {
                            pairs.insert((crate::downloads::valid_name(&s.source_name, 240).to_lowercase(), t_key));
                        }
                    }
                }
                (pairs, hidden_dirs, safe_dirs, bare_names, hidden_ids)
            };
            cx.spawn(async move |this, cx| {
                let info = cx
                    .background_executor()
                    .spawn(async move {
                        let mut chs = 0usize;
                        let mut bytes = 0u64;
                        let (items, _) = crate::downloads::scan_cached();
                        for f in items {
                            if let Some(sid) = f.saved["source_id"].as_str().filter(|s| !s.is_empty())
                                && hidden_src_ids.contains(sid)
                            {
                                continue;
                            }
                            let sdir_low = f.source_dir.to_lowercase();
                            if hidden_src_dirs.contains(&sdir_low) {
                                continue;
                            }
                            if !safe_src_dirs.contains(&sdir_low)
                                && hidden_bare_names
                                    .iter()
                                    .any(|name| crate::downloads::folder_matches_source_name(&f.source_dir, name))
                            {
                                continue;
                            }
                            let title_key = crate::downloads::valid_name(&f.title, 240).to_lowercase();
                            let bare_src = f.source_dir.rsplit_once(" (").map_or(f.source_dir.as_str(), |(n, _)| n);
                            if hidden_pairs.contains(&(sdir_low.clone(), title_key.clone()))
                                || (!safe_src_dirs.contains(&sdir_low)
                                    && hidden_pairs.contains(&(crate::downloads::valid_name(bare_src, 240).to_lowercase(), title_key)))
                            {
                                continue;
                            }
                            chs += f.names.len();
                            bytes = bytes.saturating_add(f.bytes);
                        }
                        (chs, bytes)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.dl_gen != generation {
                        return;
                    }
                    this.dl_loading = false;
                    this.downloaded_info = Some(info);
                    cx.notify();
                });
            })
            .detach();
        }
        if self.recap_copied.is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(2)) {
            self.recap_copied = None;
            self.recap_task = None;
        }
        let (dl_val, dl_sub) = match self.downloaded_info {
            Some((chs, bytes)) => (
                format!("{} ch", fmt_num(chs as u64)),
                crate::downloads::format_bytes(bytes),
            ),
            None => ("…".into(), "scanning disk".into()),
        };
        let top_genre = summary.year_top_genre.clone().unwrap_or_else(|| "—".into());
        let top_source = summary.year_top_source.clone().unwrap_or_else(|| "—".into());
        let recap_text = format!(
            "{} {} Year in Review\n• Library: {} series ({} completed)\n• Chapters read: {} ({} in {})\n• Pages read: {} ({} in {})\n• Time read in {}: {} ({} active days)\n• Longest streak in {}: {}d\n• Top genre in {}: {}\n• Top source in {}: {}",
            crate::ui::APP_NAME,
            summary.year_label,
            fmt_num(summary.series_count as u64),
            fmt_num(summary.completed_series as u64),
            fmt_num(summary.total_chapters_read as u64),
            fmt_num(summary.year_chapters),
            summary.year_label,
            fmt_num(summary.total_pages_read),
            fmt_num(summary.year_pages),
            summary.year_label,
            summary.year_label,
            format_duration(summary.year_seconds),
            summary.year_days,
            summary.year_label,
            summary.year_longest_streak,
            summary.year_label,
            top_genre,
            summary.year_label,
            top_source,
        );
        let content_w = crate::content_width(window) / crate::zoom().max(0.5);
        let kpi_cols = if content_w >= 1180. { 6 } else if content_w >= 540. { 3 } else { 2 };
        let stack_streak = content_w < 820.;
        let hm_card_inner_w = if stack_streak {
            (content_w - 80. - 36.).max(260.)
        } else {
            (content_w - 80. - 196. - 12. - 36.).max(320.)
        };
        let n_weeks = summary.heatmap_weeks.len().max(1) as f32;
        let hm_sz = if stack_streak {
            13.
        } else {
            ((hm_card_inner_w - 34. - (n_weeks - 1.) * 4.) / n_weeks).clamp(16., 28.)
        };
        let copied = self.recap_copied.is_some();
        let r = crate::design::resolved();
        let sq_r = if r.radius_scale == 0.0 { 0. } else { 2. * r.radius_scale };
        let mut month_row = div().flex().gap(u(4.)).pl(u(34.));
        let mut heatmap_cols = div().flex().gap(u(4.));
        for week in &summary.heatmap_weeks {
            month_row = month_row.child(
                div()
                    .w(u(hm_sz))
                    .h(u(12.))
                    .font_family(fonts::mono())
                    .text_size(u(9.5))
                    .whitespace_nowrap()
                    .text_color(rgb(theme::faint()))
                    .child(week.month_label),
            );
            let mut col = div().flex().flex_col().gap(u(4.));
            for slot in &week.cells {
                match slot {
                    None => {
                        col = col.child(div().size(u(hm_sz)).rounded(u(sq_r)));
                    }
                    Some((id, tip, level)) => {
                        let tip = tip.clone();
                        col = col.child(
                            div()
                                .id(("hm", *id))
                                .size(u(hm_sz))
                                .rounded(u(sq_r))
                                .bg(heatmap_color(*level))
                                .cursor_pointer()
                                .hover(|s| s.border_1().border_color(rgb(theme::text())))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::OpenHistory))),
                        );
                    }
                }
            }
            heatmap_cols = heatmap_cols.child(col);
        }
        let weekday_axis = div()
            .w(u(30.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(u(4.))
            .font_family(fonts::mono())
            .text_size(u(9.5))
            .text_color(rgb(theme::faint()))
            .children(["Mon", "", "Wed", "", "Fri", "", ""].into_iter().map(|lbl| {
                div().h(u(hm_sz)).flex().items_center().child(lbl)
            }));
        let hm_max_x = f32::from(self.hm_scroll.max_offset().x);
        let hm_x = (-f32::from(self.hm_scroll.offset().x)).max(0.);
        let hm_can_left = hm_x > 2.;
        let hm_can_right = hm_max_x > 2. && hm_x < hm_max_x - 2.;
        let hm_left = self.hm_scroll.clone();
        let hm_right = self.hm_scroll.clone();
        let heatmap = div()
            .relative()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id("stats-heatmap")
                    .track_scroll(&self.hm_scroll)
                    .w_full()
                    .min_w_0()
                    .pb(u(6.))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(month_row)
                    .child(div().flex().gap(u(4.)).child(weekday_axis).child(heatmap_cols)),
            )
            .when(hm_can_left, |d| {
                d.child(
                    div()
                        .id("stats-hm-left")
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom(u(6.))
                        .w(u(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(rgb(theme::surface()), 0.5),
                            gpui::linear_color_stop(theme::with_alpha(theme::surface(), 0x00), 1.),
                        ))
                        .cursor_pointer()
                        .child(
                            gpui::svg()
                                .path("icons/chevron.svg")
                                .size(u(12.))
                                .text_color(rgb(theme::text()))
                                .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let cur = hm_left.offset();
                            hm_left.set_offset(gpui::point((cur.x + u(180.)).min(gpui::px(0.)), cur.y));
                            cx.notify();
                        })),
                )
            })
            .when(hm_can_right, |d| {
                d.child(
                    div()
                        .id("stats-hm-right")
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom(u(6.))
                        .w(u(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::linear_gradient(
                            90.,
                            gpui::linear_color_stop(theme::with_alpha(theme::surface(), 0x00), 0.),
                            gpui::linear_color_stop(rgb(theme::surface()), 0.5),
                        ))
                        .cursor_pointer()
                        .child(
                            gpui::svg()
                                .path("icons/chevron.svg")
                                .size(u(12.))
                                .text_color(rgb(theme::text()))
                                .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let cur = hm_right.offset();
                            let mx = hm_right.max_offset().x;
                            hm_right.set_offset(gpui::point((cur.x - u(180.)).max(-mx), cur.y));
                            cx.notify();
                        })),
                )
            });

        let completion_pct = if summary.series_count > 0 {
            ((summary.completed_series as f32 / summary.series_count as f32) * 100.).round() as usize
        } else {
            0
        };

        let load_err = self.load_error.clone();
        let incognito = self.store.read(cx).prefs().incognito;
        let subtitle = if incognito {
            "local reading insights • incognito pauses tracking"
        } else {
            "local reading insights"
        };
        if summary.series_count == 0 && !has_sessions && load_err.is_none() {
            return div()
                .relative()
                .size_full()
                .px(u(ui::PAGE_PAD))
                .py(u(ui::TOP_PAD))
                .flex()
                .flex_col()
                .gap(u(16.))
                .child(ui::page_header_bar("Statistics", None, Some(subtitle.into()), vec![]))
                .child(ui::empty_state(
                    "icons/icon-folder.svg",
                    "No reading stats yet",
                    "Add series to your library and read chapters to track streaks, genres, and your yearly recap.",
                    Some(
                        ui::action_button("stats-empty-browse", "Browse", ui::ButtonTone::Primary)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::OpenBrowse)))
                            .into_any_element(),
                    ),
                ));
        }
        // Attach the yearly delta strictly to PAGES READ so the subset can never exceed its parent KPI total.
        let year_delta = (summary.year_pages > 0).then(|| {
            (
                gpui::SharedString::from(format!("+{} in {}", fmt_num(summary.year_pages), summary.year_label)),
                ui::StatusTone::Ok,
            )
        });
        let started_n = summary.series_count.saturating_sub(summary.unstarted_series);
        let series_sub = format!("{} ch · {started_n} started", fmt_num(summary.total_chapters as u64));
        let comp_sub = match summary.mean_tenths {
            Some(n) => format!("{} caught up · {:.1}/10 avg", fmt_num(summary.completed_series as u64), n as f32 / 10.),
            None => format!("{} caught up", fmt_num(summary.completed_series as u64)),
        };
        let can_copy_recap = summary.year_days > 0 || summary.year_pages > 0 || summary.year_chapters > 0;
        let years_list = self.available_years.clone();
        let year_idx = years_list.iter().position(|y| y == &summary.year_label).unwrap_or(0);
        let can_prev_year = year_idx > 0;
        let can_next_year = year_idx + 1 < years_list.len();
        let content = div()
            .id("stats-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(u(ui::PAGE_PAD))
                    .py(u(ui::TOP_PAD))
                    .flex()
                    .flex_col()
                    .gap(u(16.))
                    .child(ui::page_header_bar(
                        "Statistics",
                        None,
                        Some(subtitle.into()),
                        vec![],
                    ))
                    .when_some(load_err, |d, e| {
                        d.child(
                            div()
                                .px(u(12.))
                                .py(u(8.))
                                .rounded(u(r.radii.btn))
                                .bg(theme::wash_rgba(theme::danger()))
                                .text_size(u(12.5))
                                .text_color(rgb(theme::danger_text()))
                                .child(format!("Could not read session history: {e}")),
                        )
                    })
                    .child(ui::kpi_strip_cols(
                        vec![
                            kpi("SERIES", fmt_num(summary.series_count as u64), series_sub, None, false),
                            kpi("CHAPTERS READ", fmt_num(summary.total_chapters_read as u64), "marked complete".into(), None, false),
                            kpi("COMPLETION", format!("{completion_pct}%"), comp_sub, None, true),
                            kpi("PAGES READ", fmt_num(summary.total_pages_read), if has_sessions { "from reading history".into() } else { "starts tracking on read".into() }, year_delta, false),
                            kpi("READING TIME", format_duration(summary.total_seconds), "active reader time".into(), None, true),
                            kpi("DOWNLOADED", dl_val, dl_sub, None, false),
                        ],
                        kpi_cols,
                    ))
                    .child(ui::apply_surface_rim(
                        div()
                            .p(u(18.))
                            .rounded(u(r.radii.card))
                            .bg(rgb(theme::surface()))
                            .flex()
                            .flex_col()
                            .gap(u(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(10.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .max_w_full()
                                            .flex()
                                            .flex_col()
                                            .gap(u(2.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(u(6.))
                                                    .child(ui::section_label(format!("{} YEAR IN REVIEW", summary.year_label), None))
                                                    .when(years_list.len() > 1, |d| {
                                                        let prev_col = if can_prev_year { theme::muted() } else { theme::faint() };
                                                        let next_col = if can_next_year { theme::muted() } else { theme::faint() };
                                                        d.child(
                                                            div()
                                                                .id("stats-year-prev")
                                                                .size(u(22.))
                                                                .rounded(u(r.radii.btn))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .when(can_prev_year, |b| b.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                                                .when(!can_prev_year, |b| b.opacity(0.4))
                                                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Previous year".into())).into())
                                                                .child(
                                                                    gpui::svg()
                                                                        .path("icons/chevron.svg")
                                                                        .size(u(12.))
                                                                        .text_color(rgb(prev_col))
                                                                        .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))),
                                                                )
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    if can_prev_year && let Some(y) = this.available_years.get(year_idx - 1).cloned() {
                                                                        let now = now_ms();
                                                                        let day = crate::time::local_day(now);
                                                                        let summary = summarize_for_year(this.store.read(cx), &this.sessions_cache, now, Some(&y));
                                                                        let has = !this.sessions_cache.is_empty();
                                                                        this.selected_year = Some(y);
                                                                        this.snapshot = Some((summary, has, day));
                                                                        cx.notify();
                                                                    }
                                                                })),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("stats-year-next")
                                                                .size(u(22.))
                                                                .rounded(u(r.radii.btn))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .when(can_next_year, |b| b.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                                                .when(!can_next_year, |b| b.opacity(0.4))
                                                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Next year".into())).into())
                                                                .child(
                                                                    gpui::svg()
                                                                        .path("icons/chevron.svg")
                                                                        .size(u(12.))
                                                                        .text_color(rgb(next_col))
                                                                        .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                                                                )
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    if can_next_year && let Some(y) = this.available_years.get(year_idx + 1).cloned() {
                                                                        let now = now_ms();
                                                                        let day = crate::time::local_day(now);
                                                                        let summary = summarize_for_year(this.store.read(cx), &this.sessions_cache, now, Some(&y));
                                                                        let has = !this.sessions_cache.is_empty();
                                                                        this.selected_year = Some(y);
                                                                        this.snapshot = Some((summary, has, day));
                                                                        cx.notify();
                                                                    }
                                                                })),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .id("stats-recap-subtitle")
                                                    .min_w_0()
                                                    .max_w_full()
                                                    .truncate()
                                                    .text_size(u(13.))
                                                    .text_color(rgb(theme::muted()))
                                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("A shareable recap of your reading year.".into())).into())
                                                    .child("A shareable recap of your reading year."),
                                            ),
                                    )
                                    .child(
                                        ui::action_button(
                                            "stats-copy-recap",
                                            if copied { "Copied" } else { "Copy recap" },
                                            if copied { ui::ButtonTone::Primary } else { ui::ButtonTone::Secondary },
                                        )
                                        .when(!can_copy_recap, |b| b.opacity(0.45).cursor_default())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !can_copy_recap {
                                                return;
                                            }
                                            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(recap_text.clone()));
                                            let copied_at = std::time::Instant::now();
                                            this.recap_copied = Some(copied_at);
                                            this.recap_task = Some(cx.spawn(async move |this, cx| {
                                                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                                                let _ = this.update(cx, |this, cx| {
                                                    if this.recap_copied == Some(copied_at) {
                                                        this.recap_copied = None;
                                                        this.recap_task = None;
                                                        cx.notify();
                                                    }
                                                });
                                            }));
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .max_w_full()
                                    .flex()
                                    .flex_wrap()
                                    .gap(u(18.))
                                    .child(recap_metric("stats-recap-ch", fmt_num(summary.year_chapters), format!("chapters in {}", summary.year_label), true))
                                    .child(recap_metric("stats-recap-pg", fmt_num(summary.year_pages), "pages logged".into(), true))
                                    .child(recap_metric("stats-recap-time", format_duration(summary.year_seconds), format!("{} active days", summary.year_days), true))
                                    .child(recap_metric("stats-recap-streak", format!("{}d", summary.year_longest_streak), "longest streak".into(), true))
                                    .child(recap_metric("stats-recap-genre", top_genre, "top genre".into(), true))
                                    .child(recap_metric("stats-recap-source", top_source, "top source".into(), true)),
                            ),
                        &r,
                        r.radii.card,
                    ))
                    .child(
                        div()
                            .flex()
                            .when(stack_streak, |d| d.flex_col())
                            .when(!stack_streak, |d| d.items_stretch())
                            .gap(u(12.))
                            .child(ui::apply_surface_rim(
                                div()
                                    .when(stack_streak, |d| d.w_full())
                                    .when(!stack_streak, |d| d.w(u(196.)).flex_none())
                                    .p(u(18.))
                                    .rounded(u(r.radii.card))
                                    .bg(rgb(theme::surface()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(10.))
                                    .child(ui::section_label("CURRENT STREAK", None))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .max_w_full()
                                            .flex()
                                            .flex_col()
                                            .gap(u(4.))
                                            .child({
                                                let cur_s = format!("{}d", summary.current_streak);
                                                let tip = cur_s.clone();
                                                div()
                                                    .id("stats-cur-streak")
                                                    .min_w_0()
                                                    .max_w_full()
                                                    .truncate()
                                                    .font_family(fonts::display())
                                                    .text_size(u(46.))
                                                    .font_weight(FontWeight::EXTRA_BOLD)
                                                    .line_height(u(46.))
                                                    .text_color(rgb(theme::accent_text()))
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                                                    .child(cur_s)
                                            })
                                            .child({
                                                let longest_s = format!("longest streak · {}d", summary.longest_streak);
                                                let tip = longest_s.clone();
                                                div()
                                                    .id("stats-longest-streak")
                                                    .min_w_0()
                                                    .max_w_full()
                                                    .truncate()
                                                    .text_size(u(12.5))
                                                    .text_color(rgb(theme::muted()))
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                                                    .child(longest_s)
                                            }),
                                    )
                                    .child(div().text_size(u(11.5)).font_family(fonts::mono()).text_color(rgb(theme::faint())).child("active days in a row")),
                                &r,
                                r.radii.card,
                            ))
                            .child(ui::apply_surface_rim(
                                div()
                                    .when(stack_streak, |d| d.w_full())
                                    .when(!stack_streak, |d| d.flex_1().min_w(u(320.)))
                                    .max_w_full()
                                    .p(u(18.))
                                    .rounded(u(r.radii.card))
                                    .bg(rgb(theme::surface()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(12.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap(u(8.))
                                            .child(ui::section_label("ACTIVITY · LAST 32 WEEKS", None))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(u(12.))
                                                    .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(if has_sessions { "Daily reading activity" } else { "Read a chapter to fill the heatmap" }))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(u(4.))
                                                            .font_family(fonts::mono())
                                                            .text_size(u(10.))
                                                            .text_color(rgb(theme::faint()))
                                                            .child("Less")
                                                            .children((0..5usize).map(|level| {
                                                                div().size(u(10.)).rounded(u(sq_r)).bg(heatmap_color(level))
                                                            }))
                                                            .child("More"),
                                                    ),
                                            ),
                                    )
                                    .child(heatmap),
                                &r,
                                r.radii.card,
                            )),
                    )
                    .child({
                        let bar_cols: Vec<gpui::Div> = vec![
                            bar_section(
                                "STATUS BREAKDOWN",
                                summary.status_counts.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                                theme::accent(),
                            ),
                            bar_section("CATEGORIES", summary.category_counts, theme::info()),
                            bar_section("TOP SOURCES", summary.top_sources, theme::success()),
                            bar_section("TOP GENRES", summary.top_genres, theme::warning()),
                        ];
                        if content_w >= 1180. {
                            let mut row = div().w_full().flex().gap(u(14.));
                            for b in bar_cols {
                                row = row.child(b);
                            }
                            row.into_any_element()
                        } else if content_w >= 620. {
                            let mut it = bar_cols.into_iter();
                            let a = it.next();
                            let b = it.next();
                            let c = it.next();
                            let d = it.next();
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(u(14.))
                                .child(div().w_full().flex().gap(u(14.)).children(a).children(b))
                                .child(div().w_full().flex().gap(u(14.)).children(c).children(d))
                                .into_any_element()
                        } else {
                            div().w_full().flex().flex_col().gap(u(14.)).children(bar_cols).into_any_element()
                        }
                    }),
            );

        div().relative().size_full().child(content).child(scrollbar("stats-scroll", self.scroll.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_daily_streaks_accurately() {
        let days = vec![
            "2026-12-10".into(),
            "2026-12-11".into(),
            "2026-12-12".into(),
            "2026-12-13".into(),
            "2026-12-21".into(),
            "2026-12-22".into(),
        ];
        assert_eq!(compute_streaks(&days, "2026-12-22"), (2, 4));
        assert_eq!(compute_streaks(&days, "2026-12-23"), (2, 4));
        assert_eq!(compute_streaks(&days, "2026-12-25"), (0, 4));
    }

    #[test]
    fn formats_reading_duration() {
        assert_eq!(format_duration(0), "0m");
        assert_eq!(format_duration(45), "45s");
        assert_eq!(format_duration(125), "2m");
        assert_eq!(format_duration(3720), "1h 2m");
    }

    #[test]
    fn formats_numbers_with_commas() {
        assert_eq!(fmt_num(0), "0");
        assert_eq!(fmt_num(999), "999");
        assert_eq!(fmt_num(1000), "1,000");
        assert_eq!(fmt_num(15883), "15,883");
        assert_eq!(fmt_num(1_234_567), "1,234,567");
    }

    #[test]
    fn computes_monday_based_weekday() {
        // 1970-01-01 was Thursday (3); 2026-12-21 is Monday (0).
        assert_eq!(weekday_mon0("1970-01-01"), Some(3));
        assert_eq!(weekday_mon0("2026-12-21"), Some(0));
        assert_eq!(weekday_mon0("2026-12-23"), Some(2));
    }

    #[test]
    fn recap_tip_skips_empty_and_placeholder_dash() {
        assert_eq!(recap_tip(""), None);
        assert_eq!(recap_tip("—"), None);
        assert_eq!(recap_tip("Slice of Life"), Some("Slice of Life".into()));
    }
}

#[test]
fn normalizes_tracker_scores_and_skips_unrated() {
    let track = |tracker, score| crate::store::Track { tracker, score, ..Default::default() };
    assert_eq!(rating(&[track(1, 0.)]), None);
    assert_eq!(rating(&[track(1, 8.), track(2, 70.), track(3, 18.), track(7, 0.)]), Some(8.));
}

#[test]
fn summarize_excludes_hidden_and_nsfw_series_and_categories() {
    let dir = std::env::temp_dir().join(format!("kuro-stats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let cat = |id: i64, name: &str| crate::store::Category {
        id,
        name: name.into(),
        order: id,
        flags: 0,
        uid: id,
        version: 1,
        modified: 1,
    };
    let mk = |src: &str, url: &str, genre: &str, cats: Vec<i64>| {
        let mut s = crate::store::Series::new(
            src.into(),
            src.into(),
            serde_json::json!({ "url": url, "title": url, "genre": genre, "status": 1 }),
        );
        s.in_library = true;
        s.categories = cats;
        s.chapters = std::sync::Arc::new(vec![serde_json::json!({ "url": "/c1", "name": "Ch. 1" })]);
        s
    };
    store.test_setup(
        vec![cat(1, "Action"), cat(10, "Secret"), cat(20, "Mature")],
        vec![
            mk("safe-a", "/ok", "Fantasy", vec![1]),
            mk("safe-b", "/dual", "Fantasy", vec![1, 10]),
            mk("secret-src", "/hid", "SecretGenre", vec![10]),
            mk("safe-c", "/ncat", "NsfwGenre", vec![20]),
            mk("nsfw-src", "/nsrc", "NsfwSrcGenre", vec![1]),
        ],
        |p| {
            p.hidden_categories = vec![10];
            p.nsfw_categories = vec![20];
            p.nsfw_sources = vec!["nsfw-src".into()];
            p.nsfw.library = true;
        },
    );
    let sum = summarize(&store, &[], 0);
    assert_eq!(sum.series_count, 2);
    assert_eq!(sum.total_chapters, 2);
    assert_eq!(sum.category_counts, vec![("Action".to_string(), 2)]);
    assert_eq!(sum.top_genres, vec![("Fantasy".to_string(), 2)]);
    assert!(!sum.top_sources.iter().any(|(s, _)| s == "secret-src" || s == "nsfw-src"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn summarize_filters_hidden_sessions_and_scopes_year_in_review() {
    let dir = std::env::temp_dir().join(format!("kuro-stats-yr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let cat = |id: i64, name: &str| crate::store::Category {
        id,
        name: name.into(),
        order: id,
        flags: 0,
        uid: id,
        version: 1,
        modified: 1,
    };
    let mut s_ok = crate::store::Series::new(
        "src-a".into(),
        "SharedName".into(),
        serde_json::json!({ "url": "/ok", "title": "OK", "genre": "Action", "status": 4 }),
    );
    s_ok.in_library = true;
    s_ok.categories = vec![1];
    s_ok.chapters = std::sync::Arc::new(vec![serde_json::json!({ "url": "/c1", "name": "Ch. 1" })]);
    s_ok.marks.insert("/c1".into(), true);
    s_ok.marks.insert("/stale-deleted".into(), true);

    let mut s_hid = crate::store::Series::new(
        "src-b".into(),
        "SharedName".into(),
        serde_json::json!({ "url": "/hid", "title": "Secret", "genre": "HiddenGenre", "status": 1 }),
    );
    s_hid.in_library = true;
    s_hid.categories = vec![10];
    s_hid.chapters = std::sync::Arc::new(vec![serde_json::json!({ "url": "/c1", "name": "Ch. 1" })]);

    store.test_setup(vec![cat(1, "Main"), cat(10, "Vault")], vec![s_ok, s_hid], |p| {
        p.hidden_categories = vec![10];
        p.nsfw_sources = vec!["nsfw-x".into()];
        p.nsfw.library = true;
    });

    let sessions = vec![
        SessionStat { day: "2026-12-01".into(), series_key: "src-a\u{1}/ok".into(), seconds: 300, pages: 20, chapters: 2 },
        SessionStat { day: "2025-05-01".into(), series_key: "src-a\u{1}/ok".into(), seconds: 900, pages: 50, chapters: 5 },
        SessionStat { day: "2026-12-02".into(), series_key: "src-b\u{1}/hid".into(), seconds: 999, pages: 99, chapters: 9 },
        SessionStat { day: "2026-12-03".into(), series_key: "nsfw-x\u{1}/n".into(), seconds: 888, pages: 88, chapters: 8 },
    ];
    let dec_2026 = 1_796_083_200_000i64; // 2026-12-01T00:00:00Z
    let sum = summarize(&store, &sessions, dec_2026);
    assert_eq!(sum.total_chapters_read, 1, "stale marks must not count");
    assert_eq!(sum.status_counts.iter().find(|(k, _)| *k == "Completed").unwrap().1, 1, "status 4 counts as Completed");
    assert_eq!(sum.total_pages_read, 70);
    assert_eq!(sum.total_seconds, 1200);
    assert_eq!(sum.year_pages, 20);
    assert_eq!(sum.year_seconds, 300);
    assert_eq!(sum.year_top_genre.as_deref(), Some("Action"));
    assert_eq!(sum.year_top_source.as_deref(), Some("SharedName"));
    assert_eq!(heatmap_level(0, 100), 0);
    assert_eq!(heatmap_level(25, 100), 1);
    assert_eq!(heatmap_level(50, 100), 2);
    assert_eq!(heatmap_level(75, 100), 3);
    assert_eq!(heatmap_level(100, 100), 4);
    assert!(parse_day_number("2026-13-01").is_none());
    assert!(parse_day_number("2026-01-32").is_none());
    assert!(parse_day_number("2026-01-01-extra").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn summarize_excludes_sessions_hidden_only_by_nsfw_history() {
    let dir = std::env::temp_dir().join(format!("kuro-stats-nsfw-hist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let mut s_ok = crate::store::Series::new(
        "clean".into(),
        "Clean".into(),
        serde_json::json!({ "url": "/a", "title": "A" }),
    );
    s_ok.in_library = true;
    let mut s_nsfw = crate::store::Series::new(
        "adult".into(),
        "Adult".into(),
        serde_json::json!({ "url": "/b", "title": "B" }),
    );
    s_nsfw.in_library = true;
    store.test_setup(vec![], vec![s_ok, s_nsfw], |p| {
        p.nsfw_sources = vec!["adult".into()];
        p.nsfw.library = false;
        p.nsfw.history = true;
    });
    let sessions = vec![
        SessionStat { day: "2026-12-01".into(), series_key: "clean\u{1}/a".into(), seconds: 120, pages: 10, chapters: 1 },
        SessionStat { day: "2026-12-01".into(), series_key: "adult\u{1}/b".into(), seconds: 600, pages: 50, chapters: 5 },
    ];
    let sum = summarize(&store, &sessions, 1_796_083_200_000i64);
    assert_eq!(sum.total_pages_read, 10);
    assert_eq!(sum.total_seconds, 120);
    assert_eq!(sum.year_pages, 10);
    let _ = std::fs::remove_dir_all(&dir);
}

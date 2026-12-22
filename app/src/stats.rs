//! Reading statistics and activity insights computed from the local library and reading sessions.

use crate::store::{SessionStat, Store, now_ms};
use crate::{fonts, scrollbar::scrollbar, theme, u};
use gpui::{Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, rgb};
use std::collections::{BTreeMap, HashMap};

pub struct StatsView {
    store: Entity<Store>,
    scroll: ScrollHandle,
}

impl StatsView {
    pub fn new(store: Entity<Store>) -> Self {
        StatsView { store, scroll: ScrollHandle::default() }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Summary {
    pub series_count: usize,
    pub total_chapters_read: usize,
    pub total_pages_read: u64,
    pub total_seconds: u64,
    pub current_streak: usize,
    pub longest_streak: usize,
    pub status_counts: Vec<(&'static str, usize)>,
    pub top_genres: Vec<(String, usize)>,
    pub top_sources: Vec<(String, usize)>,
    pub daily_activity: BTreeMap<String, u64>,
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
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as u64;
    Some(era * 146097 + doe as i64 - 719468)
}

fn day_from_offset(now: i64, days_ago: i64) -> String {
    crate::manga::ymd(now - days_ago * 86_400_000)
}

pub fn summarize(store: &Store, sessions: &[SessionStat], today_ms: i64) -> Summary {
    let lib = store.library();
    let mut total_chapters_read = 0usize;
    let mut status_map: [usize; 5] = [0; 5]; // Ongoing, Completed, Hiatus, Cancelled, Other
    let mut genres: HashMap<String, usize> = HashMap::new();
    let mut sources: HashMap<String, usize> = HashMap::new();

    for s in &lib {
        total_chapters_read += s.marks.values().filter(|&&r| r).count();
        match s.manga["status"].as_i64().unwrap_or(0) {
            1 => status_map[0] += 1,
            2 => status_map[1] += 1,
            6 => status_map[2] += 1,
            5 => status_map[3] += 1,
            _ => status_map[4] += 1,
        }
        let g_str = store
            .override_for(&s.source, s.url())
            .map(|o| o.genre.as_str())
            .filter(|g| !g.is_empty())
            .or_else(|| s.manga["genre"].as_str())
            .unwrap_or_default();
        for g in g_str.split(',').map(str::trim).filter(|g| !g.is_empty()) {
            *genres.entry(g.to_string()).or_insert(0) += 1;
        }
        *sources.entry(s.source_name.clone()).or_insert(0) += 1;
    }

    let mut total_pages_read = 0u64;
    let mut total_seconds = 0u64;
    let mut daily_activity: BTreeMap<String, u64> = BTreeMap::new();
    for st in sessions {
        total_pages_read += st.pages;
        total_seconds += st.seconds;
        *daily_activity.entry(st.day.clone()).or_insert(0) += st.pages.max(st.chapters * 10).max(1);
    }

    let days: Vec<String> = daily_activity.keys().cloned().collect();
    let today = crate::manga::ymd(today_ms);
    let (current_streak, longest_streak) = compute_streaks(&days, &today);

    let mut top_genres: Vec<(String, usize)> = genres.into_iter().collect();
    top_genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_genres.truncate(8);

    let mut top_sources: Vec<(String, usize)> = sources.into_iter().collect();
    top_sources.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_sources.truncate(8);

    Summary {
        series_count: lib.len(),
        total_chapters_read,
        total_pages_read,
        total_seconds,
        current_streak,
        longest_streak,
        status_counts: vec![
            ("Ongoing", status_map[0]),
            ("Completed", status_map[1]),
            ("Hiatus", status_map[2]),
            ("Cancelled", status_map[3]),
            ("Unknown", status_map[4]),
        ],
        top_genres,
        top_sources,
        daily_activity,
    }
}

fn kpi(label: &'static str, value: String, sub: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w(u(150.))
        .p(u(16.))
        .rounded(u(10.))
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgb(theme::border()))
        .flex()
        .flex_col()
        .gap(u(6.))
        .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(label))
        .child(div().font_family(fonts::display()).text_size(u(28.)).font_weight(FontWeight::SEMIBOLD).line_height(u(32.)).text_color(rgb(theme::text())).child(value))
        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(sub))
}

fn bar_section(title: &'static str, items: Vec<(String, usize)>, color: u32) -> gpui::Div {
    let max_v = items.iter().map(|(_, v)| *v).max().unwrap_or(1).max(1);
    let mut box_ = div()
        .flex_1()
        .min_w(u(260.))
        .p(u(18.))
        .rounded(u(10.))
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgb(theme::border()))
        .flex()
        .flex_col()
        .gap(u(12.))
        .child(div().font_family(fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(title));
    if items.iter().all(|(_, v)| *v == 0) {
        return box_.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child("No data yet."));
    }
    for (name, count) in items.into_iter().filter(|(_, v)| *v > 0) {
        let pct = (count as f32 / max_v as f32).clamp(0.03, 1.0);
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
                        .text_size(u(13.))
                        .child(div().min_w_0().truncate().text_color(rgb(theme::body())).child(name))
                        .child(div().font_family(fonts::mono()).text_size(u(11.5)).text_color(rgb(theme::muted())).child(count.to_string())),
                )
                .child(
                    div()
                        .w_full()
                        .h(u(6.))
                        .rounded(u(3.))
                        .bg(rgb(theme::hover()))
                        .overflow_hidden()
                        .child(div().h_full().w(gpui::relative(pct)).rounded(u(3.)).bg(rgb(color))),
                ),
        );
    }
    box_
}

impl Render for StatsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let (summary, has_sessions) = {
            let store = self.store.read(cx);
            let sessions = store.session_stats();
            let has = !sessions.is_empty();
            (summarize(store, &sessions, now), has)
        };

        let weeks = 12usize;
        let max_day = summary.daily_activity.values().copied().max().unwrap_or(1).max(1);
        let mut heatmap = div().flex().gap(u(4.));
        for w in (0..weeks).rev() {
            let mut col = div().flex().flex_col().gap(u(4.));
            for d in (0..7).rev() {
                let days_ago = (w * 7 + d) as i64;
                let key = day_from_offset(now, days_ago);
                let val = summary.daily_activity.get(&key).copied().unwrap_or(0);
                let bg = if val == 0 {
                    rgb(theme::hover())
                } else {
                    let t = (val as f32 / max_day as f32).clamp(0.15, 1.0);
                    gpui::rgba((theme::accent() << 8) | ((55. + 200. * t) as u32))
                };
                col = col.child(div().size(u(16.)).rounded(u(3.)).bg(bg));
            }
            heatmap = heatmap.child(col);
        }

        let content = div()
            .id("stats-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .max_w(u(1060.))
                    .px(u(32.))
                    .py(u(28.))
                    .flex()
                    .flex_col()
                    .gap(u(22.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(div().font_family(fonts::display()).text_size(u(34.)).font_weight(FontWeight::SEMIBOLD).line_height(u(38.)).text_color(rgb(theme::text())).child("STATISTICS"))
                            .child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child("Local reading insights across your library and sessions.")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(12.))
                            .child(kpi("SERIES", summary.series_count.to_string(), "in your library".into()))
                            .child(kpi("CHAPTERS READ", summary.total_chapters_read.to_string(), "marked complete".into()))
                            .child(kpi("PAGES READ", summary.total_pages_read.to_string(), if has_sessions { "tracked in sessions".into() } else { "starts tracking on read".into() }))
                            .child(kpi("READING TIME", format_duration(summary.total_seconds), "active reader time".into()))
                            .child(kpi("STREAK", format!("{}d", summary.current_streak), format!("longest {}d", summary.longest_streak))),
                    )
                    .child(
                        div()
                            .p(u(18.))
                            .rounded(u(10.))
                            .bg(rgb(theme::surface()))
                            .border_1()
                            .border_color(rgb(theme::border()))
                            .flex()
                            .flex_col()
                            .gap(u(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(div().font_family(fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child("ACTIVITY · LAST 12 WEEKS"))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(12.))
                                            .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(if has_sessions { "Daily pages read" } else { "Read a chapter to fill the heatmap" }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(u(4.))
                                                    .font_family(fonts::mono())
                                                    .text_size(u(10.))
                                                    .text_color(rgb(theme::faint()))
                                                    .child("Less")
                                                    .children([0.0f32, 0.25, 0.5, 0.75, 1.0].into_iter().map(|t| {
                                                        let c = if t == 0.0 {
                                                            rgb(theme::hover())
                                                        } else {
                                                            gpui::rgba((theme::accent() << 8) | ((55. + 200. * t) as u32))
                                                        };
                                                        div().size(u(10.)).rounded(u(2.)).bg(c)
                                                    }))
                                                    .child("More"),
                                            ),
                                    ),
                            )
                            .child(heatmap),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(14.))
                            .child(bar_section(
                                "STATUS BREAKDOWN",
                                summary.status_counts.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                                theme::accent(),
                            ))
                            .child(bar_section("TOP SOURCES", summary.top_sources, theme::mix(theme::accent(), 0x4C9BFF, 0.55)))
                            .child(bar_section("TOP GENRES", summary.top_genres, theme::mix(theme::accent(), 0x34D399, 0.6))),
                    )
                    .when(cfg!(debug_assertions), |d| d.pb(px(16.))),
            );

        div().relative().size_full().child(content).child(scrollbar(self.scroll.clone()))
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
}

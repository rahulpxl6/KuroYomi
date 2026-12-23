use super::*;
use forecast::{DAY, month_start};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Panels {
    calendar: bool,
    month: i64,
    day: Option<i64>,
    pub(super) migration: bool,
    batch_add: bool,
    batch_input: Option<Entity<crate::input::TextInput>>,
    batch_status: String,
    batch_results: Vec<String>,
    missing: bool,
    by_count: bool,
    predictions: Vec<(i64, usize)>,
}

impl Panels {
    pub(super) fn close(&mut self) -> bool {
        let open = self.calendar || self.migration || self.batch_add;
        self.calendar = false;
        self.migration = false;
        self.batch_add = false;
        open
    }
}

impl Library {
    pub(super) fn open_batch_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panels.calendar = false;
        self.panels.migration = false;
        self.panels.batch_add = true;
        if self.panels.batch_input.is_none() {
            let input = cx.new(|cx| {
                let mut t = crate::input::TextInput::new("Paste URLs or titles (separated by ; or new lines)…", cx);
                t.icon = false;
                t
            });
            self.panels.batch_input = Some(input);
        }
        if let Some(input) = &self.panels.batch_input {
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    fn run_batch_add(&mut self, cx: &mut Context<Self>) {
        let raw = self.panels.batch_input.as_ref().map(|i| i.read(cx).text.clone()).unwrap_or_default();
        let entries: Vec<String> = raw
            .split(['\n', '\r', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if entries.is_empty() {
            self.panels.batch_status = "Enter at least one title or URL.".into();
            cx.notify();
            return;
        }
        let mut results = Vec::new();
        let mut added = 0usize;
        let mut skipped = 0usize;
        let mut missing = 0usize;
        self.store.update(cx, |store, cx| {
            let lib_titles: std::collections::HashSet<String> = store
                .all_series()
                .iter()
                .filter(|s| s.in_library)
                .map(|s| s.title().to_lowercase())
                .collect();
            let mut to_enable: Vec<(String, String)> = Vec::new();
            for q in &entries {
                let ql = q.to_lowercase();
                if lib_titles.contains(&ql) {
                    results.push(format!("• Already in library: {q}"));
                    skipped += 1;
                    continue;
                }
                if let Some(found) = store
                    .all_series()
                    .iter()
                    .find(|s| s.url().eq_ignore_ascii_case(q) || s.title().to_lowercase() == ql)
                {
                    if found.in_library {
                        results.push(format!("• Already in library: {}", found.title()));
                        skipped += 1;
                    } else {
                        to_enable.push((found.source.clone(), found.url().to_string()));
                        results.push(format!("✓ Added to library: {} ({})", found.title(), found.source_name));
                        added += 1;
                    }
                } else {
                    results.push(format!("? Not found locally (use Global search): {q}"));
                    missing += 1;
                }
            }
            if !to_enable.is_empty() {
                store.edit_series(cx, |all| {
                    for s in all {
                        if to_enable.iter().any(|(src, u)| s.source == *src && s.url() == u) {
                            s.in_library = true;
                        }
                    }
                });
            }
        });
        self.panels.batch_status = format!("Added {added} · skipped {skipped} · {missing} not cached");
        self.panels.batch_results = results;
        cx.notify();
    }
    pub(super) fn upcoming(&self, cx: &mut Context<Self>) -> AnyElement {
        small_button("upcoming", "Upcoming", false).on_click(cx.listener(|this, _, _, cx| {
            this.panels.calendar = true;
            this.panels.month = month_start(now_ms() / DAY);
            this.panels.day = None;
            this.predict_releases(cx);
            cx.notify();
        })).into_any_element()
    }

    pub(super) fn predict_releases(&mut self, cx: &App) {
        if !self.panels.calendar { return }
        let today = now_ms() / DAY;
        let mut predictions = Vec::new();
        for (i, s) in self.series[..self.library_len].iter().enumerate() {
            if self.is_hidden(s, cx) || s.source == crate::local::SOURCE_ID { continue }
            if let Some(f) = forecast::predict(&s.manga, &s.chapters, today) {
                let day = f.due + ((today - f.due).max(0) + f.interval - 1) / f.interval * f.interval;
                predictions.push((day, i));
            }
        }
        predictions.sort_by_key(|p| p.0);
        self.panels.predictions = predictions;
    }

    pub(super) fn panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let calendar = self.panels.calendar;
        let batch = self.panels.batch_add;
        if !calendar && !self.panels.migration && !batch { return None }
        let content = if calendar {
            self.calendar(cx)
        } else if batch {
            self.batch_add_panel(cx)
        } else {
            self.migration(cx)
        };
        let drawer = div().id("library-panel").w(u(if calendar { 820. } else { 460. })).max_w_full().h_full()
            .bg(rgb(theme::surface())).shadow_lg().p(u(22.)).flex().flex_col().gap(u(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(u(18.))
                    .child(if calendar { "Upcoming" } else if batch { "Batch add" } else { "Migrate by source" }))
                .child(small_button("close-panel", "Close", false).on_click(cx.listener(|this, _, _, cx| {
                    this.close_errors(cx);
                }))))
            .child(content);
        Some(div().id("library-overlay").absolute().inset_0().occlude().bg(theme::scrim(0x70))
            .flex().justify_end().on_click(cx.listener(|this, _, _, cx| { this.close_errors(cx); }))
            .child(drawer).into_any_element())
    }

    fn batch_add_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(u(12.))
            .min_h_0()
            .child(
                div()
                    .text_size(u(12.5))
                    .text_color(rgb(theme::muted()))
                    .child("Paste series URLs or exact titles separated by semicolons or new lines. Known cached entries are restored straight into your library; uncached titles are reported for Global search."),
            )
            .when_some(self.panels.batch_input.clone(), |d, input| {
                d.child(div().w_full().child(input))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(small_button("batch-run", "Add entries", true).on_click(cx.listener(|this, _, _, cx| this.run_batch_add(cx))))
                    .child(small_button("batch-clear", "Clear", false).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(input) = &this.panels.batch_input {
                            input.update(cx, |i, cx| i.clear(cx));
                        }
                        this.panels.batch_status.clear();
                        this.panels.batch_results.clear();
                        cx.notify();
                    }))),
            )
            .when(!self.panels.batch_status.is_empty(), |d| {
                d.child(div().text_size(u(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::accent_text())).child(self.panels.batch_status.clone()))
            })
            .child(
                div()
                    .id("batch-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .children(self.panels.batch_results.iter().enumerate().map(|(i, line)| {
                        div()
                            .id(("batch-res", i))
                            .text_size(u(12.))
                            .text_color(rgb(theme::body()))
                            .child(line.clone())
                    })),
            )
            .into_any_element()
    }

    fn calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let today = now_ms() / DAY;
        let start = self.panels.month;
        let end = month_start(start + 32);
        let first = start - (start + 3).rem_euclid(7);
        let mut counts = BTreeMap::new();
        let mut entries = Vec::new();
        for &(day, i) in &self.panels.predictions {
            if (start..end).contains(&day) {
                *counts.entry(day).or_insert(0usize) += 1;
                if self.panels.day.is_none_or(|d| day == d) { entries.push((day, i)) }
            }
        }
        let nav = |label: &'static str, day| small_button(label, label, false)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.panels.month = month_start(day);
                this.panels.day = None;
                cx.notify();
            }));
        let date = crate::manga::ymd(start * DAY);
        let months = ["January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December"];
        let month = months[date[5..7].parse::<usize>().unwrap_or(1) - 1];
        let grid = div().flex().flex_col().gap(u(5.)).w(u(355.)).max_w(relative(0.52))
            .child(div().flex().items_center().justify_between().pb(u(12.))
                .child(nav("‹", start - 1)).child(format!("{month} {}", &date[..4])).child(nav("Today", today)).child(nav("›", end)))
            .child(div().flex().children(["M","T","W","T","F","S","S"].map(|d|
                div().flex_1().text_center().text_size(u(12.)).text_color(rgb(theme::muted())).child(d))))
            .children((first..end).step_by(7).map(|week| div().flex().gap(u(3.)).children((week..week+7).map(|day| {
                let n = counts.get(&day).copied().unwrap_or_default();
                let selected = self.panels.day == Some(day);
                div().id(("forecast", day as usize)).flex_1().h(u(47.)).rounded(u(7.)).flex().flex_col().items_center()
                    .justify_center().text_size(u(13.)).when((start..end).contains(&day), |d| d
                        .bg(rgb(if selected { theme::hover() } else { theme::panel_bg() }))
                        .when(day == today || selected, |d| d.border_1().border_color(rgb(theme::accent())))
                        .child((day - start + 1).to_string())
                        .when(n > 0, |d| d.cursor_pointer()
                            .child(div().text_color(rgb(theme::accent_text())).text_size(u(11.)).child(format!("[{n}]")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.panels.day = (!selected).then_some(day);
                                cx.notify();
                            }))))
            }))))
            .child(div().pt(u(8.)).text_size(u(12.)).text_color(rgb(theme::muted()))
                .child("Next release estimates from recent upload intervals. Select a date to filter."));
        let rows = div().flex_1().min_w_0().when(entries.is_empty(), |d| d.child("No predicted releases this month."))
            .when(!entries.is_empty(), |d| d.child(gpui::uniform_list(("calendar-list", self.panels.day.unwrap_or(start) as usize), entries.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.map(|r| {
                    let (day, i) = entries[r];
                    let image = this.cover_of(i, cx);
                    let title = this.series[i].title();
                    let source = this.series[i].source_name.clone();
                    let art = if image.is_none() {
                        div().w(u(34.)).h(u(50.)).rounded(u(5.)).bg(rgb(theme::panel_bg()))
                            .flex().items_center().justify_center().text_color(rgb(theme::muted()))
                            .child(title.chars().next().unwrap_or('?').to_string()).into_any_element()
                    } else {
                        cover(image, "", 34., 50., 0)
                    };
                    let heading = if r > 0 && entries[r-1].0 == day { String::new() } else {
                        let when = match day - today {
                            0 => "Today".into(), 1 => "Tomorrow".into(), n => format!("In {n} days"),
                        };
                        format!("{month} {} · {when} [{}]", day - start + 1, counts[&day])
                    };
                    div().id(("release", i)).h(u(84.)).cursor_pointer().rounded(u(8.)).px(u(8.))
                        .hover(|d| d.bg(rgb(theme::hover())))
                        .child(div().h(u(22.)).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(heading))
                        .child(div().flex().items_center().gap(u(10.)).child(art)
                            .child(div().flex_1().min_w_0()
                                .child(div().truncate().text_size(u(14.)).child(title.to_owned()))
                                .child(div().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(source))))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.panels.close();
                            this.open(i, cx);
                        }))
                }).collect::<Vec<_>>())).size_full()));
        div().flex().flex_1().min_h_0().gap(u(20.)).child(grid).child(rows).into_any_element()
    }

    fn migration(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut sources = HashMap::new();
        for (i, s) in self.series[..self.library_len].iter().enumerate() {
            if self.is_hidden(s, cx) { continue }
            sources.entry(&s.source).or_insert_with(Vec::new).push(i);
        }
        let mut rows = sources.into_values().filter_map(|indices| {
            let s = &self.series[indices[0]];
            let missing = !self.registry.read(cx).source_or_saved(&s.source, &s.source_name).installed;
            (missing || !self.panels.missing).then_some((s.source_name.clone(), missing, indices))
        }).collect::<Vec<_>>();
        rows.sort_by_cached_key(|(name, _, items)| (std::cmp::Reverse(if self.panels.by_count { items.len() } else { 0 }), name.to_lowercase()));
        div().flex().flex_col().gap(u(12.)).min_h_0().child(div().flex().gap(u(8.))
            .child(chip("missing", "! Missing only", self.panels.missing).on_click(cx.listener(|this, _, _, cx| {
                this.panels.missing = !this.panels.missing;
                cx.notify();
            })))
            .child(chip("az", if self.panels.by_count { "Count ↓" } else { "A–Z" }, true)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.panels.by_count = !this.panels.by_count;
                    cx.notify();
                }))))
            .child(div().id("migrate-sources").overflow_y_scroll()
                .when(rows.is_empty(), |d| d.child("No matching sources."))
                .children(rows.into_iter().enumerate().map(|(i, (name, missing, indices))| {
                    let name = if missing { format!("!  {name}") } else { name };
                    div().id(("migrate-source", i)).py(u(14.)).px(u(8.)).cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::hover()))).flex().justify_between()
                        .child(name).child(format!("{}  ›", indices.len()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected = indices.iter().map(|&i| this.key_of(i)).collect();
                            this.panels.close();
                            this.bulk_migrate(cx);
                        }))
                }))).into_any_element()
    }
}

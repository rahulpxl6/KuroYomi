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
    batch_running: bool,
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
                let mut t = crate::input::TextInput::new("Paste URLs or titles (one per line or ; separated)…", cx);
                t.icon = false;
                t.multiline = true;
                t.lines_shown = 5;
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
        if self.panels.batch_running {
            return;
        }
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
        let sources: Vec<crate::Source> = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            reg.browsable(store)
                .into_iter()
                .filter(|s| s.id != crate::local::SOURCE_ID)
                .filter_map(|info| reg.source(&info.id))
                .collect()
        };
        let total = entries.len();
        self.panels.batch_running = true;
        self.panels.batch_status = format!("Checking 0 of {total}…");
        self.panels.batch_results.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut results = Vec::with_capacity(total);
            let mut added = 0usize;
            let mut skipped = 0usize;
            let mut missing = 0usize;
            for (idx, q) in entries.into_iter().enumerate() {
                enum LocalHit {
                    Visible(bool, String, String, String, String),
                    Hidden,
                }
                // 1) Fast local DB check first (never leak or mutate hidden/NSFW entries).
                let local_hit: Option<LocalHit> = this
                    .read_with(cx, |this, cx| {
                        let store = this.store.read(cx);
                        let tk = crate::store::Series::title_key(&q);
                        let by_tk = if !tk.is_empty() { store.by_title_key(&tk) } else { Default::default() };
                        let check = |s: &crate::store::Series| {
                            let disp = store.display_title(&s.source, s.url(), s.title());
                            let url_eq = s.url().eq_ignore_ascii_case(&q);
                            let full_url_eq = q.to_lowercase().ends_with(&s.url().to_lowercase()) && !s.url().is_empty() && s.url().len() > 3;
                            let title_eq = !tk.is_empty()
                                && (crate::store::Series::title_key(s.title()) == tk
                                    || crate::store::Series::title_key(disp) == tk);
                            if !(url_eq || full_url_eq || title_eq) {
                                return None;
                            }
                            if !store.is_visible(crate::store::Area::Library, s, this.show_hidden_cats) {
                                Some(LocalHit::Hidden)
                            } else {
                                Some(LocalHit::Visible(s.in_library, s.source.clone(), s.url().to_string(), disp.to_string(), s.source_name.clone()))
                            }
                        };
                        by_tk
                            .into_iter()
                            .find_map(|s| check(&s))
                            .or_else(|| store.all_series().iter().find_map(|s| check(s)))
                    })
                    .unwrap_or(None);
                if let Some(LocalHit::Hidden) = local_hit {
                    results.push(format!("• Skipped: {q}"));
                    skipped += 1;
                } else if let Some(LocalHit::Visible(in_lib, src_id, url, title, src_name)) = local_hit {
                    if in_lib {
                        results.push(format!("• Already in library: {title} ({src_name})"));
                        skipped += 1;
                    } else {
                        let _ = this.update(cx, |this, cx| {
                            this.store.update(cx, |store, cx| {
                                store.ensure_chapters(&src_id, &url);
                                let manga = store.get(&src_id, &url).map(|s| s.manga.clone());
                                if let Some(manga) = manga {
                                    store.update(&src_id, &src_name, &manga, cx, |s| s.in_library = true);
                                }
                            });
                        });
                        results.push(format!("✓ Restored to library: {title} ({src_name})"));
                        added += 1;
                    }
                } else if q.starts_with("http://") || q.starts_with("https://") {
                    // 2) URL resolution against installed sources' base_url (longest exact origin/path prefix wins).
                    let matched_src = sources
                        .iter()
                        .filter_map(|s| {
                            let rel = strip_source_base(&q, &s.base_url)?;
                            Some((s, rel))
                        })
                        .max_by_key(|(s, _)| s.base_url.trim_end_matches('/').len())
                        .map(|(s, rel)| (s.clone(), rel.to_string()));
                    if let Some((src, rel)) = matched_src {
                        match src.call(cx, "update", json!({ "manga": { "url": rel }, "chapters": [], "needsDetails": true, "needsChapters": true })).await {
                            Ok(v) => {
                                let manga = v["manga"].clone();
                                let chapters = v["chapters"].as_array().cloned().unwrap_or_default();
                                let mtitle = manga["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&q).to_string();
                                let murl = manga["url"].as_str().filter(|u| !u.is_empty()).unwrap_or(&rel).to_string();
                                let mut m = manga;
                                if m["url"].as_str().is_none_or(str::is_empty) {
                                    m["url"] = json!(murl);
                                }
                                let _ = this.update(cx, |this, cx| {
                                    this.store.update(cx, |store, cx| {
                                        let cats = store.default_category_ids();
                                        store.update(&src.id, &src.name, &m, cx, |s| {
                                            s.in_library = true;
                                            s.manga = m.clone();
                                            s.chapters = std::sync::Arc::new(chapters);
                                            if s.categories.is_empty() && !cats.is_empty() {
                                                s.categories = cats;
                                            }
                                        });
                                    });
                                });
                                results.push(format!("✓ Fetched & added: {mtitle} ({})", src.name));
                                added += 1;
                            }
                            Err(e) => {
                                results.push(format!("Failed URL ({}): {q} — {e}", src.name));
                                missing += 1;
                            }
                        }
                    } else {
                        results.push(format!("? No installed source matches URL host: {q}"));
                        missing += 1;
                    }
                } else if !sources.is_empty() {
                    // 3) Live search across installed browsable sources (bounded concurrency 4) for exact/title_key match.
                    let key_q = crate::store::Series::title_key(&q);
                    let queue = std::sync::Arc::new(std::sync::Mutex::new(
                        sources.iter().cloned().collect::<std::collections::VecDeque<_>>(),
                    ));
                    let exact = std::sync::Arc::new(std::sync::Mutex::new(None::<(crate::Source, Value)>));
                    let near = std::sync::Arc::new(std::sync::Mutex::new(None::<(crate::Source, String)>));
                    let workers = sources.len().min(4);
                    let mut futs = Vec::with_capacity(workers);
                    for _ in 0..workers {
                        let (queue, exact, near, q_search, key_q) = (queue.clone(), exact.clone(), near.clone(), q.clone(), key_q.clone());
                        let mut cx = cx.clone();
                        futs.push(async move {
                            loop {
                                if exact.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                                    break;
                                }
                                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                                let Some(src) = next else { break };
                                let Ok(v) = src.call(&mut cx, "search", json!({ "page": 1, "query": q_search })).await else {
                                    continue;
                                };
                                for m in v["mangas"].as_array().into_iter().flatten() {
                                    let t = m["title"].as_str().unwrap_or_default();
                                    if !key_q.is_empty() && crate::store::Series::title_key(t) == key_q {
                                        let mut slot = exact.lock().unwrap_or_else(|e| e.into_inner());
                                        if slot.is_none() {
                                            *slot = Some((src.clone(), m.clone()));
                                        }
                                        break;
                                    } else if near.lock().unwrap_or_else(|e| e.into_inner()).is_none() && !t.is_empty() {
                                        *near.lock().unwrap_or_else(|e| e.into_inner()) = Some((src.clone(), t.to_owned()));
                                    }
                                }
                            }
                        });
                    }
                    futures::future::join_all(futs).await;
                    let picked = exact.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some((src, manga)) = picked {
                        let title = manga["title"].as_str().unwrap_or(&q).to_string();
                        let updated = src.call(cx, "update", json!({ "manga": manga, "chapters": [], "needsDetails": true, "needsChapters": true })).await;
                        let (final_m, chapters) = match updated {
                            Ok(v) => (
                                if v["manga"].is_object() { v["manga"].clone() } else { manga.clone() },
                                v["chapters"].as_array().cloned().unwrap_or_default(),
                            ),
                            Err(_) => (manga.clone(), vec![]),
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.store.update(cx, |store, cx| {
                                let cats = store.default_category_ids();
                                store.update(&src.id, &src.name, &final_m, cx, |s| {
                                    s.in_library = true;
                                    s.manga = final_m.clone();
                                    if !chapters.is_empty() {
                                        s.chapters = std::sync::Arc::new(chapters);
                                    }
                                    if s.categories.is_empty() && !cats.is_empty() {
                                        s.categories = cats;
                                    }
                                });
                            });
                        });
                        results.push(format!("✓ Added from {}: {title}", src.name));
                        added += 1;
                    } else if let Some((src, best)) = near.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        results.push(format!("? No exact match for \"{q}\" (closest: \"{best}\" on {})", src.name));
                        missing += 1;
                    } else {
                        results.push(format!("? Not found on installed sources: {q}"));
                        missing += 1;
                    }
                } else {
                    results.push(format!("? No installed sources to search: {q}"));
                    missing += 1;
                }
                let _ = this.update(cx, |this, cx| {
                    this.panels.batch_status = format!("Checking {} of {total}… (added {added} · skipped {skipped})", idx + 1);
                    this.panels.batch_results = results.clone();
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.panels.batch_running = false;
                this.panels.batch_status = format!("Added {added} · skipped {skipped} · {missing} unresolved");
                this.panels.batch_results = results;
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn upcoming(&self, cx: &mut Context<Self>) -> AnyElement {
        crate::ui::action_button("upcoming", "Upcoming", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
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
        let store = self.store.read(cx);
        let mut predictions = Vec::new();
        for (i, s) in self.series[..self.library_len].iter().enumerate() {
            if self.is_hidden(s, cx) || s.source == crate::local::SOURCE_ID { continue }
            let status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
            if let Some(f) = forecast::predict_with_status(status, &s.chapters, today) {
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
        let drawer = crate::ui::drawer_shell("library-panel", if calendar { 820. } else { 460. })
            .p(u(22.)).gap(u(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(u(18.))
                    .child(if calendar { "Upcoming" } else if batch { "Batch add" } else { "Migrate by source" }))
                .child(crate::ui::action_button_compact("close-panel", "Close", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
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
                    .child("Paste series URLs or titles (one per line or semicolon-separated). Cached entries restore instantly, matching source URLs fetch full metadata & chapters, and titles search your installed extensions."),
            )
            .when_some(self.panels.batch_input.clone(), |d, input| {
                d.child(div().w_full().child(input))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(crate::ui::action_button_compact("batch-run", if self.panels.batch_running { "Adding…" } else { "Add entries" }, crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.run_batch_add(cx))))
                    .child(crate::ui::action_button_compact("batch-clear", "Clear", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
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
        let nav = |label: &'static str, day| crate::ui::action_button_compact(label, label, crate::ui::ButtonTone::Secondary)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.panels.month = month_start(day);
                this.panels.day = None;
                cx.notify();
            }));
        let date = crate::manga::ymd_utc(start * DAY);
        let months = ["January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December"];
        let (year_str, month_idx) = parse_ymd_year_month(&date);
        let month = months[month_idx];
        let grid = div().flex().flex_col().gap(u(5.)).w(u(355.)).max_w(relative(0.52))
            .child(div().flex().items_center().justify_between().pb(u(12.))
                .child(nav("‹", start - 1)).child(format!("{month} {year_str}")).child(nav("Today", today)).child(nav("›", end)))
            .child(div().flex().children(["M","T","W","T","F","S","S"].map(|d|
                div().flex_1().text_center().text_size(u(12.)).text_color(rgb(theme::muted())).child(d))))
            .children((first..end).step_by(7).map(|week| div().flex().gap(u(3.)).children((week..week+7).map(|day| {
                let n = counts.get(&day).copied().unwrap_or_default();
                let selected = self.panels.day == Some(day);
                let r_d = crate::design::resolved();
                div().id(("forecast", day as usize)).flex_1().h(u(47.)).rounded(u(if r_d.radius_scale == 0.0 { 0. } else { 7. * r_d.radius_scale })).flex().flex_col().items_center()
                    .justify_center().text_size(u(13.)).when((start..end).contains(&day), |d| d
                        .bg(if selected {
                            theme::wash_rgba(theme::accent())
                        } else if day == today {
                            theme::with_alpha(theme::accent(), 0x1A)
                        } else {
                            rgb(theme::panel_bg())
                        })
                        .when((day == today || selected) && r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            if r_d.allows_colored_outer_ring {
                                d.border_1().border_color(theme::with_alpha(
                                    theme::accent(),
                                    (r_d.max_accent_border_alpha * 255.).round() as u8,
                                ))
                            } else {
                                d.border_1().border_color(theme::rim_strong())
                            }
                        })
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
                    let title = {
                        let s = &this.series[i];
                        this.store.read(cx).display_title(&s.source, s.url(), s.title()).to_owned()
                    };
                    let source = this.series[i].source_name.clone();
                    let art = if image.is_none() {
                        div().w(u(34.)).h(u(50.)).rounded(u(crate::design::resolved().radii.badge)).bg(rgb(theme::panel_bg()))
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
                    div().id(("release", i)).h(u(84.)).cursor_pointer().rounded(u(crate::design::resolved().radii.ctrl)).px(u(8.))
                        .hover(|d| d.bg(rgb(theme::hover())))
                        .child(div().h(u(22.)).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(heading))
                        .child(div().flex().items_center().gap(u(10.)).child(art)
                            .child(div().flex_1().min_w_0()
                                .child(div().truncate().text_size(u(14.)).child(title))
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
        rows.sort_by(|a, b| {
            let ca = if self.panels.by_count { a.2.len() } else { 0 };
            let cb = if self.panels.by_count { b.2.len() } else { 0 };
            cb.cmp(&ca).then_with(|| crate::chapter_num::natural_cmp(&a.0, &b.0))
        });
        div().flex().flex_col().gap(u(12.)).min_h_0().child(div().flex().gap(u(8.))
            .child(crate::ui::filter_chip_compact("missing", "Missing only", self.panels.missing).on_click(cx.listener(|this, _, _, cx| {
                this.panels.missing = !this.panels.missing;
                cx.notify();
            })))
            .child(crate::ui::filter_chip_compact("az", if self.panels.by_count { "Count ↓" } else { "A–Z" }, true)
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

/// Strips `base_url` only at an exact URL origin/path boundary (`/`, `?`, `#`, or end of string),
/// preventing `https://mangadex.org` from matching `https://mangadex.org.evil.com/...`.
fn strip_source_base<'a>(url: &'a str, base_url: &str) -> Option<&'a str> {
    let base = base_url.trim_end_matches('/');
    if base.is_empty() || url.len() < base.len() || !url.is_char_boundary(base.len()) {
        return None;
    }
    let (prefix, rest) = url.split_at(base.len());
    if !prefix.eq_ignore_ascii_case(base) {
        return None;
    }
    if rest.is_empty() || matches!(rest.as_bytes()[0], b'/' | b'?' | b'#') {
        Some(if rest.is_empty() { "/" } else { rest })
    } else {
        None
    }
}

/// Safely extracts `(year, 0-based month index)` from a `YYYY-MM-DD` string (including negative or 5-digit years).
fn parse_ymd_year_month(date: &str) -> (&str, usize) {
    let mut parts = date.rsplitn(3, '-');
    let _day = parts.next();
    let month_str = parts.next().unwrap_or("1");
    let year_str = parts.next().unwrap_or("");
    let idx = month_str.parse::<usize>().unwrap_or(1).clamp(1, 12) - 1;
    (year_str, idx)
}

#[cfg(test)]
mod tests {
    use super::{parse_ymd_year_month, strip_source_base};

    #[test]
    fn strip_source_base_enforces_origin_and_path_boundaries() {
        assert_eq!(strip_source_base("https://mangadex.org/title/1", "https://mangadex.org"), Some("/title/1"));
        assert_eq!(strip_source_base("HTTPS://MANGADEX.ORG/title/1", "https://mangadex.org/"), Some("/title/1"));
        assert_eq!(strip_source_base("https://mangadex.org", "https://mangadex.org/"), Some("/"));
        assert_eq!(strip_source_base("https://mangadex.org/en?tab=1", "https://mangadex.org/en"), Some("?tab=1"));
        assert_eq!(strip_source_base("https://mangadex.org.evil.com/title/1", "https://mangadex.org"), None);
        assert_eq!(strip_source_base("https://mangadex.org:8443/title/1", "https://mangadex.org"), None);
        assert_eq!(strip_source_base("https://example.com/manga2", "https://example.com/manga"), None);
        assert_eq!(strip_source_base("https://é", "https://a/b"), None);
    }

    #[test]
    fn parse_ymd_year_month_handles_invalid_and_extreme_dates() {
        assert_eq!(parse_ymd_year_month("2026-12-25"), ("2026", 11));
        assert_eq!(parse_ymd_year_month("2026-00-01"), ("2026", 0));
        assert_eq!(parse_ymd_year_month("2026-13-01"), ("2026", 11));
        assert_eq!(parse_ymd_year_month("-0001-02-03"), ("-0001", 1));
        assert_eq!(parse_ymd_year_month("10000-03-04"), ("10000", 2));
        assert_eq!(parse_ymd_year_month(""), ("", 0));
    }
}

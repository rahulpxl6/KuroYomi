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
    batch_cancel: Arc<std::sync::atomic::AtomicBool>,
    batch_gen: u64,
    batch_status: String,
    batch_results: Vec<SharedString>,
    missing: bool,
    by_count: bool,
    predictions: Vec<(i64, usize)>,
    batch_scroll: gpui::ScrollHandle,
    migrate_src_scroll: gpui::ScrollHandle,
    calendar_scroll: gpui::ScrollHandle,
}

impl Panels {
    pub(super) fn is_open(&self) -> bool {
        self.calendar || self.migration || self.batch_add
    }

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
        self.panels.batch_cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        self.panels.batch_gen = self.panels.batch_gen.wrapping_add(1);
        let run_gen = self.panels.batch_gen;
        let cancel = self.panels.batch_cancel.clone();
        self.panels.batch_running = true;
        self.panels.batch_status = format!("Checking 0 of {total}…");
        self.panels.batch_results.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut added = 0usize;
            let mut skipped = 0usize;
            let mut missing = 0usize;
            let mut cancelled = false;
            let mut processed = 0usize;
            for (idx, q) in entries.into_iter().enumerate() {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                processed = idx + 1;
                enum LocalHit {
                    Visible(bool, String, String, String, String),
                    Hidden,
                }
                // 1) Fast local DB check first (never leak or mutate hidden/NSFW entries; visible beats hidden).
                let local_hit: Option<LocalHit> = this
                    .read_with(cx, |this, cx| {
                        let store = this.store.read(cx);
                        let reg = this.registry.read(cx);
                        let base_urls: HashMap<&str, &str> =
                            reg.sources.iter().map(|src| (src.id.as_str(), src.base_url.as_str())).collect();
                        let tk = crate::store::Series::title_key(&q);
                        let by_tk = if !tk.is_empty() { store.by_title_key(&tk) } else { Default::default() };
                        let mut hidden_seen = false;
                        let mut check_match = |s: &crate::store::Series, check_title: bool| -> Option<LocalHit> {
                            let base_url = base_urls.get(s.source.as_str()).copied().unwrap_or("");
                            let url_eq = matches_series_url(&q, s.url(), base_url);
                            let title_eq = check_title
                                && !tk.is_empty()
                                && {
                                    let disp = store.display_title(&s.source, s.url(), s.title());
                                    crate::store::Series::title_key(s.title()) == tk
                                        || crate::store::Series::title_key(disp) == tk
                                };
                            if !(url_eq || title_eq) {
                                return None;
                            }
                            if !store.is_visible(crate::store::Area::Library, s, this.show_hidden_cats) {
                                hidden_seen = true;
                                None
                            } else {
                                let disp = store.display_title(&s.source, s.url(), s.title());
                                Some(LocalHit::Visible(
                                    s.in_library,
                                    s.source.clone(),
                                    s.url().to_string(),
                                    disp.to_string(),
                                    s.source_name.clone(),
                                ))
                            }
                        };
                        for s in by_tk {
                            if let Some(hit) = check_match(&s, true) {
                                return Some(hit);
                            }
                        }
                        if is_http_candidate(&q) {
                            for s in store.all_series() {
                                if let Some(hit) = check_match(s, false) {
                                    return Some(hit);
                                }
                            }
                        }
                        hidden_seen.then_some(LocalHit::Hidden)
                    })
                    .unwrap_or(None);
                let line: SharedString;
                if let Some(LocalHit::Hidden) = local_hit {
                    line = format!("• Skipped: {q}").into();
                    skipped += 1;
                } else if let Some(LocalHit::Visible(in_lib, src_id, url, title, src_name)) = local_hit {
                    if in_lib {
                        line = format!("• Already in library: {title} ({src_name})").into();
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
                        line = format!("✓ Restored to library: {title} ({src_name})").into();
                        added += 1;
                    }
                } else if is_http_candidate(&q) {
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
                                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                    cancelled = true;
                                    processed = idx;
                                    break;
                                }
                                let chapters = v["chapters"].as_array().cloned().unwrap_or_default();
                                let Some(merged_m) = resolve_manga_payload(&v["manga"], None, &rel) else {
                                    line = format!("Failed URL ({}): {q} — empty response", src.name).into();
                                    missing += 1;
                                    let _ = this.update(cx, |this, cx| {
                                        if this.panels.batch_gen == run_gen {
                                            this.panels.batch_status = format!("Checking {} of {total}… (added {added} · skipped {skipped})", idx + 1);
                                            this.panels.batch_results.push(line);
                                            cx.notify();
                                        }
                                    });
                                    continue;
                                };
                                let target_url = merged_m["url"].as_str().unwrap_or(&rel).to_string();
                                let outcome = this
                                    .update(cx, |this, cx| {
                                        this.store.update(cx, |store, cx| {
                                            if let Some(existing) = store.get(&src.id, &target_url) {
                                                if !store.is_visible(crate::store::Area::Library, existing, this.show_hidden_cats) {
                                                    return (format!("• Skipped: {q}"), false);
                                                }
                                                if existing.in_library {
                                                    let disp = store.display_title(&existing.source, existing.url(), existing.title());
                                                    return (format!("• Already in library: {disp} ({})", src.name), false);
                                                }
                                            }
                                            let cats = store.default_category_ids();
                                            let final_obj = merge_manga_fields(store.get(&src.id, &target_url).map(|s| &s.manga), &merged_m, &target_url);
                                            let mtitle = final_obj["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&q).to_string();
                                            store.update(&src.id, &src.name, &final_obj, cx, |s| {
                                                s.in_library = true;
                                                s.manga = final_obj.clone();
                                                if !chapters.is_empty() {
                                                    s.chapters = std::sync::Arc::new(chapters);
                                                }
                                                if s.categories.is_empty() && !cats.is_empty() {
                                                    s.categories = cats;
                                                }
                                            });
                                            (format!("✓ Fetched & added: {mtitle} ({})", src.name), true)
                                        })
                                    })
                                    .unwrap_or_else(|_| (format!("Failed URL ({}): {q}", src.name), false));
                                line = outcome.0.into();
                                if outcome.1 {
                                    added += 1;
                                } else {
                                    skipped += 1;
                                }
                            }
                            Err(e) => {
                                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                    cancelled = true;
                                    processed = idx;
                                    break;
                                }
                                line = format!("Failed URL ({}): {q} — {e}", src.name).into();
                                missing += 1;
                            }
                        }
                    } else {
                        line = format!("? No installed source matches URL host: {q}").into();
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
                        let (queue, exact, near, q_search, key_q, cancel) = (
                            queue.clone(),
                            exact.clone(),
                            near.clone(),
                            q.clone(),
                            key_q.clone(),
                            cancel.clone(),
                        );
                        let mut cx = cx.clone();
                        futs.push(async move {
                            loop {
                                if cancel.load(std::sync::atomic::Ordering::Relaxed)
                                    || exact.lock().unwrap_or_else(|e| e.into_inner()).is_some()
                                {
                                    break;
                                }
                                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                                let Some(src) = next else { break };
                                let Ok(v) = src.call(&mut cx, "search", json!({ "page": 1, "query": q_search })).await else {
                                    continue;
                                };
                                for m in v["mangas"].as_array().into_iter().flatten() {
                                    let t = m["title"].as_str().unwrap_or_default();
                                    let u = m["url"].as_str().unwrap_or_default();
                                    if !key_q.is_empty() && !u.trim().is_empty() && crate::store::Series::title_key(t) == key_q {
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
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        cancelled = true;
                        processed = idx;
                        break;
                    }
                    let picked = exact.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some((src, manga)) = picked {
                        let fallback_url = manga["url"].as_str().unwrap_or_default().to_string();
                        let updated = src.call(cx, "update", json!({ "manga": manga, "chapters": [], "needsDetails": true, "needsChapters": true })).await;
                        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            cancelled = true;
                            processed = idx;
                            break;
                        }
                        let (final_m, chapters) = match updated {
                            Ok(v) => (
                                resolve_manga_payload(&v["manga"], Some(&manga), &fallback_url).unwrap_or_else(|| manga.clone()),
                                v["chapters"].as_array().cloned().unwrap_or_default(),
                            ),
                            Err(_) => (manga.clone(), vec![]),
                        };
                        let target_url = final_m["url"].as_str().unwrap_or(&fallback_url).to_string();
                        if target_url.trim().is_empty() {
                            line = format!("? Missing URL for \"{q}\" on {}", src.name).into();
                            missing += 1;
                        } else {
                            let outcome = this
                                .update(cx, |this, cx| {
                                    this.store.update(cx, |store, cx| {
                                        if let Some(existing) = store.get(&src.id, &target_url) {
                                            if !store.is_visible(crate::store::Area::Library, existing, this.show_hidden_cats) {
                                                return (format!("• Skipped: {q}"), false);
                                            }
                                            if existing.in_library {
                                                let disp = store.display_title(&existing.source, existing.url(), existing.title());
                                                return (format!("• Already in library: {disp} ({})", src.name), false);
                                            }
                                        }
                                        let cats = store.default_category_ids();
                                        let final_obj = merge_manga_fields(store.get(&src.id, &target_url).map(|s| &s.manga), &final_m, &target_url);
                                        let title = final_obj["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&q).to_string();
                                        store.update(&src.id, &src.name, &final_obj, cx, |s| {
                                            s.in_library = true;
                                            s.manga = final_obj.clone();
                                            if !chapters.is_empty() {
                                                s.chapters = std::sync::Arc::new(chapters);
                                            }
                                            if s.categories.is_empty() && !cats.is_empty() {
                                                s.categories = cats;
                                            }
                                        });
                                        (format!("✓ Added from {}: {title}", src.name), true)
                                    })
                                })
                                .unwrap_or_else(|_| (format!("? Failed adding \"{q}\" from {}", src.name), false));
                            line = outcome.0.into();
                            if outcome.1 {
                                added += 1;
                            } else {
                                skipped += 1;
                            }
                        }
                    } else if let Some((src, best)) = near.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        line = format!("? No exact match for \"{q}\" (closest: \"{best}\" on {})", src.name).into();
                        missing += 1;
                    } else {
                        line = format!("? Not found on installed sources: {q}").into();
                        missing += 1;
                    }
                } else {
                    line = format!("? No installed sources to search: {q}").into();
                    missing += 1;
                }
                let _ = this.update(cx, |this, cx| {
                    if this.panels.batch_gen == run_gen {
                        this.panels.batch_status = format!("Checking {} of {total}… (added {added} · skipped {skipped})", idx + 1);
                        this.panels.batch_results.push(line);
                        cx.notify();
                    }
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.panels.batch_running = false;
                this.panels.batch_cancel.store(false, std::sync::atomic::Ordering::Relaxed);
                if this.panels.batch_gen == run_gen {
                    this.panels.batch_status = if cancelled {
                        format!("Canceled after {processed} of {total} (added {added} · skipped {skipped} · {missing} unresolved)")
                    } else {
                        format!("Added {added} · skipped {skipped} · {missing} unresolved")
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_calendar(&mut self, cx: &mut Context<Self>) {
        self.close_updates_popovers();
        self.errors.open = false;
        self.panels.calendar = true;
        self.panels.month = month_start(crate::time::local_day(now_ms()));
        self.panels.day = None;
        self.predict_releases(cx);
        cx.notify();
    }

    pub(super) fn upcoming(&self, cx: &mut Context<Self>) -> AnyElement {
        crate::ui::action_button("upcoming", "Upcoming", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
            this.open_calendar(cx);
        })).into_any_element()
    }

    pub(super) fn predict_releases(&mut self, cx: &App) {
        if !self.panels.calendar { return }
        let today = crate::time::local_day(now_ms());
        let store = self.store.read(cx);
        let respect_hidden = self.updates_page && store.prefs().show_excluded_updates;
        let mut predictions = Vec::new();
        for (i, s) in self.series[..self.library_len].iter().enumerate() {
            if self.is_hidden(s, cx) || s.source == crate::local::SOURCE_ID { continue }
            let status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
            let pred = if respect_hidden {
                store.get(&s.source, s.url()).and_then(|orig| forecast::predict_local(status, &orig.visible(), today))
            } else {
                forecast::predict_local(status, &s.chapters, today)
            };
            if let Some(f) = pred {
                let day = f.due + ((today - f.due).max(0) + f.interval - 1) / f.interval * f.interval;
                predictions.push((day, i));
            }
        }
        predictions.sort_by_key(|p| p.0);
        self.panels.predictions = predictions;
    }

    pub(super) fn panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        let drawer = crate::ui::drawer_shell_min("library-panel", if calendar { 820. } else { 460. }, calendar.then_some(680.))
            .py(u(24.)).pl(u(24.)).pr(u(4.)).gap(u(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().pr(u(20.)).child(crate::ui::modal_header(
                if calendar { "Upcoming" } else if batch { "Batch add" } else { "Migrate by source" },
                "close-panel",
                cx.listener(|this, _, _, cx| {
                    this.close_errors(cx);
                }),
            )))
            .child(content);
        Some(div().id("library-overlay").absolute().inset_0().occlude().bg(theme::scrim(0x66))
            .flex().justify_end().on_click(cx.listener(|this, _, _, cx| { this.close_errors(cx); }))
            .child(drawer).into_any_element())
    }

    fn batch_add_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(u(12.))
            .min_h_0()
            .child(
                div()
                    .pr(u(20.))
                    .text_size(u(12.5))
                    .text_color(rgb(theme::muted()))
                    .child("Paste series URLs or titles (one per line or semicolon-separated). Cached entries restore instantly, matching source URLs fetch full metadata & chapters, and titles search your installed extensions."),
            )
            .when_some(self.panels.batch_input.clone(), |d, input| {
                d.child(div().w_full().pr(u(20.)).child(input))
            })
            .child(
                div()
                    .pr(u(20.))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(crate::ui::action_button_compact("batch-run", if self.panels.batch_running { "Adding…" } else { "Add entries" }, crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.run_batch_add(cx))))
                    .when(self.panels.batch_running, |d| {
                        d.child(crate::ui::action_button_compact("batch-cancel", "Cancel", crate::ui::ButtonTone::Danger).on_click(cx.listener(|this, _, _, cx| {
                            this.panels.batch_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                            this.panels.batch_status = "Canceling…".into();
                            cx.notify();
                        })))
                    })
                    .child(crate::ui::action_button_compact("batch-clear", "Clear", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.panels.batch_gen = this.panels.batch_gen.wrapping_add(1);
                        if this.panels.batch_running {
                            this.panels.batch_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        if let Some(input) = &this.panels.batch_input {
                            input.update(cx, |i, cx| i.clear(cx));
                        }
                        this.panels.batch_status.clear();
                        this.panels.batch_results.clear();
                        cx.notify();
                    }))),
            )
            .when(!self.panels.batch_status.is_empty(), |d| {
                d.child(div().pr(u(20.)).text_size(u(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::accent_text())).child(self.panels.batch_status.clone()))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("batch-results")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.panels.batch_scroll.max_offset().y))))
                            .track_scroll(&self.panels.batch_scroll)
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .children(self.panels.batch_results.iter().enumerate().map(|(i, line)| {
                                let (icon_path, tone_color, text) = if let Some(rest) = line.strip_prefix('✓') {
                                    (Some("icons/check.svg"), theme::success(), rest.trim_start().to_string())
                                } else if let Some(rest) = line.strip_prefix('✗') {
                                    (Some("icons/close.svg"), theme::danger_text(), rest.trim_start().to_string())
                                } else if line.starts_with("Failed") {
                                    (Some("icons/close.svg"), theme::danger_text(), line.to_string())
                                } else if let Some(rest) = line.strip_prefix('?') {
                                    (Some("icons/warning.svg"), theme::warning(), rest.trim_start().to_string())
                                } else {
                                    (None, theme::body(), line.to_string())
                                };
                                let tip = text.clone();
                                div()
                                    .id(("batch-res", i))
                                    .flex()
                                    .items_center()
                                    .gap(u(6.))
                                    .text_size(u(12.))
                                    .text_color(rgb(tone_color))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                                    .when_some(icon_path, |d, path| {
                                        d.child(gpui::svg().path(path).flex_none().size(u(12.)).text_color(rgb(tone_color)))
                                    })
                                    .child(div().min_w_0().truncate().child(text))
                            })),
                    )
                    .child(crate::scrollbar("library-batch-res", self.panels.batch_scroll.clone())),
            )
            .into_any_element()
    }

    fn calendar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let today = crate::time::local_day(now_ms());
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
        let nav = |id: &'static str, icon: Option<&'static str>, rot_right: Option<bool>, label: Option<&'static str>, day: Option<i64>| {
            let mut b = crate::ui::action_button_compact(id, label.unwrap_or(""), crate::ui::ButtonTone::Secondary);
            if let Some(path) = icon {
                let mut svg = gpui::svg().path(path).size(u(12.)).text_color(rgb(theme::body()));
                if let Some(right) = rot_right {
                    svg = svg.with_transformation(gpui::Transformation::rotate(gpui::radians(if right { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 })));
                }
                b = b.child(svg);
            }
            b.on_click(cx.listener(move |this, _, _, cx| {
                let target = day.unwrap_or_else(|| crate::time::local_day(now_ms()));
                this.panels.month = month_start(target);
                this.panels.day = None;
                if day.is_none() {
                    this.predict_releases(cx);
                }
                cx.notify();
            }))
        };
        let date = crate::time::ymd_utc(start * DAY);
        let months = ["January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December"];
        let (year_str, month_idx) = parse_ymd_year_month(&date);
        let month = months[month_idx];
        let grid = div().flex().flex_col().gap(u(5.)).w(u(355.)).max_w(relative(0.52))
            .child(div().flex().items_center().justify_between().pb(u(12.))
                .child(nav("forecast-prev", Some("icons/chevron.svg"), Some(false), None, Some(start - 1)))
                .child(format!("{month} {year_str}"))
                .child(nav("forecast-today", None, None, Some("Today"), None))
                .child(nav("forecast-next", Some("icons/chevron.svg"), Some(true), None, Some(end))))
            .child(div().flex().children(["Mon","Tue","Wed","Thu","Fri","Sat","Sun"].map(|d|
                div().flex_1().text_center().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::muted())).child(d))))
            .children((first..end).step_by(7).map(|week| div().flex().gap(u(3.)).children((week..week+7).map(|day| {
                let n = counts.get(&day).copied().unwrap_or_default();
                let selected = self.panels.day == Some(day);
                let r_d = crate::design::resolved();
                div().id(("forecast", day as usize)).flex_1().h(u(47.)).rounded(u(if r_d.radius_scale == 0.0 { 0. } else { 7. * r_d.radius_scale })).flex().flex_col().items_center()
                    .justify_center().gap(u(2.)).text_size(u(13.)).when((start..end).contains(&day), |d| d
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
                            .child(crate::ui::badge_count(format!("{n}"), selected))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.panels.day = (!selected).then_some(day);
                                cx.notify();
                            }))))
            }))))
            .child(
                div()
                    .pt(u(8.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(u(12.))
                            .text_color(rgb(theme::muted()))
                            .child("Next release estimates from recent upload intervals. Select a date to filter."),
                    )
                    .when(self.panels.day.is_some(), |d| {
                        d.child(
                            crate::ui::action_button_compact("forecast-clear-day", "Clear day filter", crate::ui::ButtonTone::Secondary).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.panels.day = None;
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            );
        let rows = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(entries.is_empty(), |d| {
                d.child(
                    div().pr(u(20.)).pt(u(24.)).child(crate::ui::empty_state(
                        "icons/calendar.svg",
                        "No predicted releases",
                        "No upcoming chapter releases are predicted for this month.",
                        None,
                    )),
                )
            })
            .when(!entries.is_empty(), |d| {
                let row_items: Vec<AnyElement> = (0..entries.len())
                    .map(|r| {
                        let (day, i) = entries[r];
                        let image = self.cover_of(i, cx);
                        let title = {
                            let s = &self.series[i];
                            self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_owned()
                        };
                        let source = self.series[i].source_name.clone();
                        let art = if image.is_none() {
                            div().w(u(34.)).h(u(50.)).rounded(u(crate::design::resolved().radii.badge)).bg(rgb(theme::panel_bg()))
                                .flex().items_center().justify_center().text_color(rgb(theme::muted()))
                                .child(title.chars().next().unwrap_or('?').to_string()).into_any_element()
                        } else {
                            cover(image, "", 34., 50., 0)
                        };
                        let same_day = r > 0 && entries[r - 1].0 == day;
                        let when = match day - today {
                            n if n <= 0 => "Today".into(),
                            1 => "Tomorrow".into(),
                            n => format!("In {n} days"),
                        };
                        let head_text = format!("{month} {} · {when}", day - start + 1);
                        let day_count = counts[&day];
                        div()
                            .id(("release", i))
                            .w_full()
                            .flex_none()
                            .py(u(if same_day { 4. } else { 6. }))
                            .when(!same_day && r > 0, |d| d.mt(u(6.)))
                            .cursor_pointer()
                            .rounded(u(crate::design::resolved().radii.ctrl))
                            .px(u(8.))
                            .pr(u(20.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(u(4.))
                            .hover(|d| d.bg(rgb(theme::hover())))
                            .when(!same_day, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(div().text_size(u(12.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::accent_text())).child(head_text))
                                        .child(crate::ui::badge_count(format!("{day_count}"), true)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(10.))
                                    .when(same_day, |d| d.pl(u(12.)).border_l_2().border_color(rgb(theme::rule())))
                                    .child(art)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().truncate().text_size(u(14.)).child(title))
                                            .child(div().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(source)),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.panels.close();
                                this.open(i, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                d.child(
                    div()
                        .id(("calendar-list", self.panels.day.map_or(0usize, |d| (d - start + 1).max(1) as usize)))
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.panels.calendar_scroll)
                        .flex()
                        .flex_col()
                        .children(row_items),
                )
                .child(crate::scrollbar("library-calendar", self.panels.calendar_scroll.clone()))
            });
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
        div().flex_1().flex().flex_col().gap(u(12.)).min_h_0().child(div().pr(u(20.)).flex().gap(u(8.))
            .child(crate::ui::filter_chip_compact("missing", "Missing only", self.panels.missing).on_click(cx.listener(|this, _, _, cx| {
                this.panels.missing = !this.panels.missing;
                cx.notify();
            })))
            .child(crate::ui::filter_chip_compact("az", if self.panels.by_count { "By count" } else { "A-Z" }, true)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.panels.by_count = !this.panels.by_count;
                    cx.notify();
                }))))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("migrate-sources")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.panels.migrate_src_scroll.max_offset().y))))
                            .track_scroll(&self.panels.migrate_src_scroll)
                .when(rows.is_empty(), |d| d.child("No matching sources."))
                .children(rows.into_iter().enumerate().map(|(i, (name, missing, indices))| {
                    div().id(("migrate-source", i)).py(u(14.)).px(u(8.)).pr(u(20.)).cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::hover()))).flex().items_center().justify_between().gap(u(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child(div().min_w_0().truncate().child(name))
                                .when(missing, |d| d.child(crate::ui::status_pill("Uninstalled", crate::ui::StatusTone::Warn))),
                        )
                        .child(
                            div().flex().items_center().gap(u(6.))
                                .child(indices.len().to_string())
                                .child(gpui::svg().path("icons/chevron.svg").size(u(12.)).text_color(rgb(theme::muted())).with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2)))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected = indices.iter().map(|&i| this.key_of(i)).collect();
                            this.panels.close();
                            this.bulk_migrate(cx);
                        }))
                })),
                    )
                    .child(crate::scrollbar("library-migrate-src", self.panels.migrate_src_scroll.clone())),
            )
            .into_any_element()
    }
}

/// True when `s` is an HTTP(S) URL with a non-empty host.
fn is_http_candidate(s: &str) -> bool {
    let rest = if let Some(p) = s.get(..8).filter(|p| p.eq_ignore_ascii_case("https://")) {
        &s[p.len()..]
    } else if let Some(p) = s.get(..7).filter(|p| p.eq_ignore_ascii_case("http://")) {
        &s[p.len()..]
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty()
}

/// Normalizes a manga JSON response from `update` without letting `{}` or missing `url` wipe state.
fn resolve_manga_payload(incoming: &Value, fallback: Option<&Value>, fallback_url: &str) -> Option<Value> {
    let base = if incoming.is_object() && incoming.as_object().is_some_and(|m| !m.is_empty()) {
        incoming
    } else {
        fallback?
    };
    let merged = merge_manga_fields(fallback, base, fallback_url);
    let has_url = merged["url"].as_str().is_some_and(|u| !u.trim().is_empty());
    has_url.then_some(merged)
}

/// Merges non-null, non-empty incoming fields over existing manga JSON so partial objects never wipe metadata.
fn merge_manga_fields(existing: Option<&Value>, incoming: &Value, fallback_url: &str) -> Value {
    let mut out = existing
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(inc) = incoming.as_object() {
        for (k, v) in inc {
            let empty_str = v.as_str().is_some_and(|s| s.trim().is_empty());
            let empty_arr = v.as_array().is_some_and(Vec::is_empty)
                && out.get(k).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
            let unknown_status = k == "status"
                && v.as_i64() == Some(0)
                && out.get("status").and_then(Value::as_i64).is_some_and(|st| st > 0);
            if !v.is_null() && (!empty_str || !out.contains_key(k)) && !empty_arr && !unknown_status {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    if out.get("url").and_then(Value::as_str).is_none_or(|u| u.trim().is_empty()) && !fallback_url.trim().is_empty() {
        out.insert("url".into(), json!(fallback_url));
    }
    Value::Object(out)
}

fn trim_url_slash_and_frag(s: &str) -> &str {
    let no_frag = s.split('#').next().unwrap_or(s);
    let trimmed = no_frag.trim_end_matches('/');
    if trimmed.is_empty() && no_frag.starts_with('/') { "/" } else { trimmed }
}

/// Matches a pasted URL against a stored series URL strictly (exact match or same source origin/path),
/// rejecting short suffix collisions such as `"https://other.site/title/123"` matching `"/123"`.
/// Compares scheme/host case-insensitively while preserving path/query case sensitivity.
fn matches_series_url(query: &str, stored_url: &str, source_base_url: &str) -> bool {
    let q = trim_url_slash_and_frag(query.trim());
    let s = trim_url_slash_and_frag(stored_url.trim());
    if q.is_empty() || s.is_empty() {
        return false;
    }
    let eq_url = |a: &str, b: &str| -> bool {
        fn split_origin(u: &str) -> (Option<&str>, &str) {
            if let Some(scheme_end) = u.find("://") {
                let after = scheme_end + 3;
                if let Some(rel) = u[after..].find(['/', '?', '#']) {
                    (Some(&u[..after + rel]), &u[after + rel..])
                } else {
                    (Some(u), "/")
                }
            } else {
                (None, u)
            }
        }
        let (oa, pa) = split_origin(a);
        let (ob, pb) = split_origin(b);
        match (oa, ob) {
            (Some(ha), Some(hb)) => ha.eq_ignore_ascii_case(hb) && pa == pb,
            (None, None) => a == b,
            _ => false,
        }
    };
    if eq_url(q, s) {
        return true;
    }
    let norm_rel = |u: &str| -> Option<String> {
        let raw = if is_http_candidate(u) {
            strip_source_base(u, source_base_url)?
        } else if u.starts_with('/') {
            u
        } else {
            return None;
        };
        Some(trim_url_slash_and_frag(raw).to_string())
    };
    if let (Some(qa), Some(sb)) = (norm_rel(q), norm_rel(s)) {
        return qa == sb;
    }
    false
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
    use super::{is_http_candidate, matches_series_url, merge_manga_fields, parse_ymd_year_month, resolve_manga_payload, strip_source_base};
    use serde_json::json;

    #[test]
    fn matches_series_url_rejects_short_suffix_collisions() {
        assert!(matches_series_url("/manga/1", "/manga/1", ""));
        assert!(matches_series_url("/manga/1/", "/manga/1", ""));
        assert!(matches_series_url("https://mangadex.org/title/abc/", "https://mangadex.org/title/abc", ""));
        assert!(matches_series_url("https://mangadex.org/title/abc#ch", "/title/abc/", "https://mangadex.org"));
        assert!(matches_series_url("HTTPS://MANGADEX.ORG/title/abc", "https://mangadex.org/title/abc", "https://mangadex.org"));
        assert!(!matches_series_url("https://mangadex.org/title/AbC", "/title/abc", "https://mangadex.org"));
        assert!(!matches_series_url("https://other.site/title/123", "/123", "https://mangadex.org"));
        assert!(!matches_series_url("volume 123", "/123", "https://mangadex.org"));
        assert!(!matches_series_url("https://mangadex.org.evil.com/title/abc", "/title/abc", "https://mangadex.org"));
        assert!(!is_http_candidate("http://"));
        assert!(!is_http_candidate("https://"));
        assert!(is_http_candidate("https://mangadex.org/x"));
        assert!(resolve_manga_payload(&json!({}), None, "/x").is_none());
        let existing = json!({"url": "/x", "title": "Saved", "thumbnailUrl": "https://img", "genre": ["Action"], "status": 2});
        let merged = merge_manga_fields(Some(&existing), &json!({"title": "", "genre": [], "status": 0}), "/x");
        assert_eq!(merged["title"], "Saved");
        assert_eq!(merged["thumbnailUrl"], "https://img");
        assert_eq!(merged["genre"], json!(["Action"]));
        assert_eq!(merged["status"], 2);
        let merged2 = merge_manga_fields(Some(&existing), &json!({"status": 1, "genre": ["Fantasy"]}), "/x");
        assert_eq!(merged2["status"], 1);
        assert_eq!(merged2["genre"], json!(["Fantasy"]));
    }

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

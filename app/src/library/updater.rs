//! Library update checker, per-source skip tracking, retry picker, and error drawer.

use super::*;

impl Library {
    pub(super) fn maybe_launch_check(&mut self, cx: &mut Context<Self>) {
        if self.locked || self.launch_checked || !self.registry.read(cx).ready {
            return;
        }
        self.launch_checked = true;
        if !self.store.read(cx).prefs().launch_check_off && crate::demo().is_none() {
            self.refresh_scheduled(cx);
        }
    }

    pub fn refresh_scheduled(&mut self, cx: &mut Context<Self>) {
        if self.last_auto_attempt.is_some_and(|t| t.elapsed() < Duration::from_secs(15 * 60)) {
            return;
        }
        self.last_auto_attempt = Some(Instant::now());
        self.run_check(None, true, cx);
    }

    pub fn checking(&self) -> Option<(usize, usize)> {
        self.checking
    }

    pub fn cancel_updates(&mut self, cx: &mut Context<Self>) {
        self.cancel_update.store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    pub(super) fn close_updates_popovers(&mut self) {
        self.skipped_open = false;
        self.update_menu_open = false;
        self.upd_filters_open = false;
    }

    pub(super) fn update_category(&mut self, cat_id: i64, cx: &mut Context<Self>) {
        self.close_updates_popovers();
        let keys: BTreeSet<SeriesKey> = self.series[..self.library_len]
            .iter()
            .filter(|s| s.categories.contains(&cat_id) && s.source != crate::local::SOURCE_ID && !self.is_hidden(s, cx))
            .map(|s| (s.source.clone(), s.url().to_string()))
            .collect();
        if !keys.is_empty() {
            self.run_check_inner(Some(keys), false, None, true, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn update_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.checking.is_some();
        let stopping = self.cancel_update.load(std::sync::atomic::Ordering::Relaxed);
        let open = self.update_menu_open;
        let (cats, total, paused_total) = {
            let store = self.store.read(cx);
            let cats: Vec<_> = self
                .shelves
                .iter()
                .map(|c| {
                    let mut n = 0usize;
                    let mut paused = 0usize;
                    for s in self.series[..self.library_len].iter().filter(|s| s.categories.contains(&c.id) && s.source != crate::local::SOURCE_ID && !self.is_hidden(s, cx)) {
                        n += 1;
                        if store.prefs().pauses(s) {
                            paused += 1;
                        }
                    }
                    (c.id, c.name.clone(), n, paused)
                })
                .collect();
            let mut total = 0usize;
            let mut paused_total = 0usize;
            for s in self.series[..self.library_len].iter().filter(|s| s.source != crate::local::SOURCE_ID && !self.is_hidden(s, cx)) {
                total += 1;
                if store.prefs().pauses(s) {
                    paused_total += 1;
                }
            }
            (cats, total, paused_total)
        };
        let menu = open.then(|| {
            let r_m = crate::design::resolved();
            crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("update-picker-menu")
                    .relative()
                    .occlude()
                    .w(u(260.))
                    .rounded(u(r_m.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_m,
            )
                .child(
                    div()
                        .id("update-picker-scroll")
                        .track_scroll(&self.upd_picker_scroll)
                        .max_h(u(320.))
                        .overflow_y_scroll()
                        .p(u(6.))
                        .pr(u(14.))
                        .flex()
                        .flex_col()
                        .gap(u(2.))
                .child(
                    div()
                        .id("upd-full")
                        .px(u(10.))
                        .py(u(8.))
                        .rounded(u(r_m.radii.btn))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .text_size(u(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child("Full library")
                        .child(div().flex_none().text_size(u(11.5)).text_color(rgb(theme::muted())).child(if paused_total > 0 {
                            format!("{total} ({paused_total} paused)")
                        } else {
                            total.to_string()
                        }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_menu_open = false;
                            this.check_for_updates(cx);
                        })),
                )
                .when(!cats.is_empty(), |d| d.child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule()))))
                .children(cats.into_iter().map(|(id, name, n, paused)| {
                    div()
                        .id(("upd-cat", id as usize))
                        .px(u(10.))
                        .py(u(7.))
                        .rounded(u(r_m.radii.btn))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .text_size(u(13.))
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(div().min_w_0().truncate().child(name))
                        .child(div().flex_none().text_size(u(11.5)).text_color(rgb(theme::muted())).child(if paused > 0 {
                            format!("{n} ({paused} paused)")
                        } else {
                            n.to_string()
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| this.update_category(id, cx)))
                })),
                )
                .child(crate::scrollbar("upd-picker-bar", self.upd_picker_scroll.clone()))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.update_menu_open = false;
                    this.update_menu_closed = Some(Instant::now());
                    cx.notify();
                }))
        });
        div()
            .relative()
            .flex()
            .items_center()
            .gap(u(6.))
            .when(busy, |d| {
                d.child(
                    crate::ui::action_button(
                        "upd-stop",
                        if stopping { "Stopping…" } else { "Stop" },
                        crate::ui::ButtonTone::Danger,
                    )
                        .when(stopping, |b| b.opacity(0.6).cursor_default())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.cancel_update.load(std::sync::atomic::Ordering::Relaxed) {
                                this.cancel_updates(cx);
                            }
                        })),
                )
            })
            .when(!busy, |d| {
                d.child(
                    crate::ui::action_button("upd-menu-btn", "Update", if open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                        .gap(u(4.))
                        .child(
                            gpui::svg()
                                .path("icons/chevron.svg")
                                .flex_none()
                                .size(u(11.))
                                .text_color(rgb(if open { theme::accent_text() } else { theme::muted() })),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let just_closed = this.update_menu_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                            let next = !this.update_menu_open && !just_closed;
                            this.close_updates_popovers();
                            this.update_menu_open = next;
                            cx.notify();
                        })),
                )
                .children(menu.map(|m| {
                    let panel = gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(m);
                    div().absolute().left_0().top(u(38.)).child(gpui::deferred(panel).with_priority(3))
                }))
            })
            .into_any_element()
    }

    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.check_targets(None, cx);
    }

    pub(super) fn check_targets(&mut self, only: Option<BTreeSet<(String, String)>>, cx: &mut Context<Self>) {
        self.run_check(only, false, cx);
    }

    pub(super) fn save_update_errors(&self) {
        let path = self.errors_path.clone();
        let rev = self.errors_save_rev.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let rev_arc = self.errors_save_rev.clone();
        let lock = self.errors_save_lock.clone();
        let entries: Vec<(String, String, String)> = self
            .errors
            .messages
            .iter()
            .map(|((s, u), m)| (s.clone(), u.clone(), m.clone()))
            .collect();
        crate::store::spawn_bg("save-update-errors", move || {
            let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if rev != rev_arc.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            if entries.is_empty() {
                let _ = std::fs::remove_file(&path);
            } else if let Ok(bytes) = serde_json::to_vec(&entries) {
                let _ = crate::fs_util::atomic_write(&path, &bytes);
            }
        });
    }

    fn run_check(&mut self, only: Option<BTreeSet<SeriesKey>>, automatic: bool, cx: &mut Context<Self>) {
        let respect_pauses = only.is_none();
        self.run_check_inner(only, automatic, None, respect_pauses, cx);
    }

    fn retry_skipped(&mut self, failing: Failing, cx: &mut Context<Self>) {
        let keys: BTreeSet<SeriesKey> = failing
            .left
            .iter()
            .chain(&failing.failed)
            .map(|u| (failing.id.clone(), u.clone()))
            .collect();
        self.run_check_inner(Some(keys), false, Some(failing), true, cx);
    }

    pub(super) fn run_check_inner(
        &mut self,
        only: Option<BTreeSet<SeriesKey>>,
        automatic: bool,
        retry: Option<Failing>,
        respect_pauses: bool,
        cx: &mut Context<Self>,
    ) {
        if self.checking.is_some() {
            return;
        }
        self.close_updates_popovers();
        let today = crate::time::local_day(now_ms());
        let full = only.is_none();
        let mut smart_skipped = 0usize;
        let mut targets: Vec<UpdateTarget> = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            let base: Vec<&Series> = match &only {
                Some(keys) => keys.iter().filter_map(|(src, url)| store.get(src, url)).collect(),
                None => store.all_series().iter().map(Arc::as_ref).collect(),
            };
            let mut out = Vec::new();
            for s in base {
                if !s.in_library || s.source == crate::local::SOURCE_ID {
                    continue;
                }
                if only.is_none()
                    && (!store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats)
                        || !store.should_update_series(s))
                {
                    continue;
                }
                if respect_pauses && store.prefs().pauses(s) {
                    continue;
                }
                if automatic
                    && store.prefs().smart_updates
                    && forecast::predict_local(
                        store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
                        &s.visible(),
                        today,
                    )
                    .is_some_and(|f| f.due > today)
                {
                    smart_skipped += 1;
                    continue;
                }
                let eff_status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                let details = !matches!(eff_status, Some(2 | 4 | 5)) && s.stats().caught_up;
                out.push((registry.source_or_saved(&s.source, &s.source_name), s.manga.clone(), s.chapters.clone(), details));
            }
            out
        };
        self.smart_skipped = if automatic { smart_skipped } else { 0 };
        if let Some(ref r) = retry {
            // Try the series that previously failed last so unreached healthy ones finish first.
            let failed_set: HashSet<&str> = r.failed.iter().map(String::as_str).collect();
            targets.sort_by_key(|(_, m, _, _)| failed_set.contains(m["url"].as_str().unwrap_or_default()));
        }
        if targets.is_empty() {
            if let Some(r) = retry {
                self.skipped.retain(|f| f.id != r.id);
            } else if !automatic {
                cx.emit(Notice("No eligible series to check — paused sources/categories are skipped.".into(), false));
            }
            cx.notify();
            return;
        }
        self.errors.begin(only.as_ref());
        self.save_update_errors();
        self.errors_dirty = true;
        let total = targets.len();
        self.cancel_update.store(false, std::sync::atomic::Ordering::Relaxed);
        let cancel_flag = self.cancel_update.clone();
        self.checking = Some((0, total));
        cx.notify();
        // Run up to 4 sources in parallel while keeping each individual source strictly sequential.
        let mut by_source: HashMap<String, Vec<UpdateTarget>> = std::collections::HashMap::new();
        for t in targets {
            by_source.entry(t.0.id.clone()).or_default().push(t);
        }
        // Start with the largest sources first (Mihon v0.21.3) so long queues finish sooner.
        let mut batches: Vec<Vec<UpdateTarget>> = by_source.into_values().collect();
        batches.sort_by_key(|b| std::cmp::Reverse(b.len()));
        let queues: Arc<std::sync::Mutex<std::collections::VecDeque<Vec<UpdateTarget>>>> =
            Arc::new(std::sync::Mutex::new(batches.into()));
        let done_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let reached_any = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let failing_all: Arc<std::sync::Mutex<Vec<Failing>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let last_notify = Arc::new(std::sync::Mutex::new(Instant::now()));
        let checked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let workers = queues.lock().unwrap_or_else(|e| e.into_inner()).len().clamp(1, 4);
        let is_retry = retry.is_some();
        cx.spawn(async move |this, cx| {
            let mut tasks = Vec::with_capacity(workers);
            for _ in 0..workers {
                let (this, queues, done_count, last_notify) = (this.clone(), queues.clone(), done_count.clone(), last_notify.clone());
                let (reached_any, failing_all, checked, cancel_flag) = (reached_any.clone(), failing_all.clone(), checked.clone(), cancel_flag.clone());
                let mut cx = cx.clone();
                tasks.push(async move {
                    loop {
                        if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                        let batch = queues.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(batch) = batch else { break };
                        for (idx_in_batch, (source, manga, existing_chapters, details)) in batch.into_iter().enumerate() {
                            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            let url = manga["url"].as_str().unwrap_or_default().to_string();
                            // Re-check pause state mid-run in case the user paused this source or category.
                            let still_wanted = this
                                .update(&mut cx, |this, cx| {
                                    let store = this.store.read(cx);
                                    store.get(&source.id, &url).is_some_and(|s| !respect_pauses || !store.prefs().pauses(s))
                                })
                                .unwrap_or(false);
                            if !still_wanted {
                                let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                let notify_now = {
                                    let mut prev = last_notify.lock().unwrap_or_else(|e| e.into_inner());
                                    if done == 1 || done == total || prev.elapsed() >= Duration::from_millis(250) {
                                        *prev = Instant::now();
                                        true
                                    } else {
                                        false
                                    }
                                };
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if notify_now {
                                        cx.notify();
                                    }
                                });
                                continue;
                            }
                            let skipped_now = if full || is_retry {
                                let mut f = failing_all.lock().unwrap_or_else(|e| e.into_inner());
                                Failing::skips(&mut f, &source.id, &url)
                            } else {
                                false
                            };
                            if skipped_now {
                                let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                let notify_now = {
                                    let mut prev = last_notify.lock().unwrap_or_else(|e| e.into_inner());
                                    if done == 1 || done == total || prev.elapsed() >= Duration::from_millis(250) {
                                        *prev = Instant::now();
                                        true
                                    } else {
                                        false
                                    }
                                };
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if notify_now {
                                        cx.notify();
                                    }
                                });
                                continue;
                            }
                            if idx_in_batch > 0 && source.id != crate::local::SOURCE_ID {
                                cx.background_executor().timer(Duration::from_millis(200)).await;
                            }
                            let existing_status = manga["status"].as_i64();
                            let result = if source.installed {
                                let mut attempt = 0u8;
                                loop {
                                    let call_res = source
                                        .call(
                                            &mut cx,
                                            "update",
                                            json!({
                                                "manga": manga,
                                                "chapters": existing_chapters.as_slice(),
                                                "needsDetails": details
                                            }),
                                        )
                                        .await
                                        .and_then(|mut v| {
                                            let site_url = v["siteUrl"].as_str().map(str::to_string);
                                            let status = v["manga"]["status"]
                                                .as_i64()
                                                .filter(|&st| details && st > 0 && Some(st) != existing_status);
                                            match v["chapters"].take() {
                                                Value::Array(chapters) => Ok((chapters, site_url, status)),
                                                _ => Err("Source returned no chapter list".into()),
                                            }
                                        });
                                    match call_res {
                                        Err(ref e) if attempt < 2 && is_transient_rate_error(e) => {
                                            let delay_ms = if attempt == 0 { 600 } else { 1500 };
                                            attempt += 1;
                                            let mut waited = 0u64;
                                            while waited < delay_ms {
                                                if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                                    break;
                                                }
                                                cx.background_executor().timer(Duration::from_millis(100)).await;
                                                waited += 100;
                                            }
                                            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                                break call_res;
                                            }
                                        }
                                        other => break other,
                                    }
                                }
                            } else {
                                Err("Source unavailable. Install its extension or migrate this series.".into())
                            };
                            let cancelled_now = cancel_flag.load(std::sync::atomic::Ordering::Relaxed);
                            if !cancelled_now && source.installed {
                                let mut f = failing_all.lock().unwrap_or_else(|e| e.into_inner());
                                Failing::note(&mut f, &source.id, &source.name, &url, result.as_ref().err().map(String::as_str));
                            }
                            let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                            let should_notify = {
                                let mut prev = last_notify.lock().unwrap_or_else(|e| e.into_inner());
                                if done == 1 || done == total || prev.elapsed() >= Duration::from_millis(250) {
                                    *prev = Instant::now();
                                    true
                                } else {
                                    false
                                }
                            };
                            if let Ok((chapters, site_url, new_status)) = result {
                                reached_any.store(true, std::sync::atomic::Ordering::Relaxed);
                                checked.lock().unwrap_or_else(|e| e.into_inner()).push(LibraryOptions::series_key(&source.id, &url));
                                let unchanged = new_status.is_none()
                                    && site_url.is_none()
                                    && (!details || manga.get("siteUrl").and_then(Value::as_str).is_none())
                                    && chapters.len() == existing_chapters.len()
                                    && chapters.iter().zip(existing_chapters.iter()).all(|(a, b)| {
                                        a["url"] == b["url"] && a["name"] == b["name"] && a["dateUpload"] == b["dateUpload"]
                                    });
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if should_notify {
                                        cx.notify();
                                    }
                                    if !unchanged {
                                        let new = this.store.update(cx, |store, cx| {
                                            if store.get(&source.id, &url).is_none() {
                                                return vec![];
                                            }
                                            let site_opt = if details {
                                                site_url.as_deref()
                                            } else {
                                                site_url.as_deref().or_else(|| manga["siteUrl"].as_str())
                                            };
                                            store.follow_rename(&source.id, &url, site_opt, &chapters, cx);
                                            let auto = store.get(&source.id, &url).is_some_and(|s| store.prefs().downloads(s));
                                            store.update(&source.id, &source.name, &manga, cx, |s| {
                                                if let Some(st) = new_status {
                                                    s.manga["status"] = json!(st);
                                                }
                                                let known: HashSet<String> = s
                                                    .chapters
                                                    .iter()
                                                    .filter(|c| {
                                                        c["_sourceId"]
                                                            .as_str()
                                                            .is_none_or(|x| x.is_empty() || x == source.id)
                                                    })
                                                    .filter_map(|c| c["url"].as_str().map(str::to_string))
                                                    .collect();
                                                let mut fresh: Vec<(usize, Value)> = if auto && s.in_library && !known.is_empty() {
                                                    chapters
                                                        .iter()
                                                        .enumerate()
                                                        .filter(|(_, c)| c["url"].as_str().is_some_and(|u| !known.contains(u)))
                                                        .map(|(ix, c)| (ix, c.clone()))
                                                        .collect()
                                                } else {
                                                    vec![]
                                                };
                                                let merged = crate::store::Store::merge_refreshed_chapters(&source.id, &s.chapters, chapters);
                                                s.chapters = Arc::new(merged);
                                                if fresh.is_empty() {
                                                    return vec![];
                                                }
                                                fresh.sort_by(|(ia, a), (ib, b)| {
                                                    let da = a["dateUpload"].as_i64().unwrap_or(0);
                                                    let db = b["dateUpload"].as_i64().unwrap_or(0);
                                                    let na = crate::migrate::chapter_number(a).unwrap_or(-1.);
                                                    let nb = crate::migrate::chapter_number(b).unwrap_or(-1.);
                                                    db.cmp(&da)
                                                        .then_with(|| nb.total_cmp(&na))
                                                        .then_with(|| ia.cmp(ib))
                                                });
                                                let visible = s.visible();
                                                let mut picked: Vec<Value> = fresh
                                                    .into_iter()
                                                    .map(|(_, c)| c)
                                                    .filter(|c: &Value| {
                                                        let c_scan = crate::store::scanlator(c);
                                                        visible.iter().any(|v| {
                                                            v["url"] == c["url"]
                                                                && crate::store::scanlator(v) == c_scan
                                                                && v["_sourceId"].as_str().filter(|x| !x.is_empty()).unwrap_or(&source.id) == source.id
                                                        })
                                                    })
                                                    .take(AUTO_DL_CAP)
                                                    .collect();
                                                picked.reverse();
                                                picked
                                            })
                                        });
                                        if !new.is_empty() {
                                            let title = manga["title"].as_str().unwrap_or_default().to_string();
                                            let reg = this.registry.read(cx);
                                            let jobs: Vec<_> = new
                                                .into_iter()
                                                .filter_map(|chapter| {
                                                    let ch_src = reg.source_for_chapter(&source, &chapter);
                                                    ch_src.installed.then(|| crate::downloads::Job {
                                                        source: ch_src,
                                                        title: title.clone(),
                                                        manga: manga.clone(),
                                                        chapter,
                                                    })
                                                })
                                                .collect();
                                            if !jobs.is_empty() {
                                                crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                            }
                                        }
                                    }
                                });
                            } else if let Err(message) = result {
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if !cancelled_now && this.store.read(cx).in_library(&source.id, &url) {
                                        this.errors.messages.insert((source.id, url), message.chars().take(512).collect());
                                        this.save_update_errors();
                                        this.errors_dirty = true;
                                    }
                                    if should_notify {
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    }
                });
            }
            futures::future::join_all(tasks).await;
            let _ = this.update(cx, |this, cx| {
                let keys = std::mem::take(&mut *checked.lock().unwrap_or_else(|e| e.into_inner()));
                let cancelled = cancel_flag.load(std::sync::atomic::Ordering::Relaxed);
                let reached = reached_any.load(std::sync::atomic::Ordering::Relaxed);
                let mut failing = std::mem::take(&mut *failing_all.lock().unwrap_or_else(|e| e.into_inner()));
                failing.retain(|f| f.run >= TRIES);
                match &retry {
                    Some(r) => {
                        if !cancelled && reached {
                            this.skipped.retain(|f| f.id != r.id);
                            this.skipped.extend(failing);
                        }
                    }
                    // If nothing was reached at all, the device is offline rather than every source being broken.
                    None if full && !cancelled => {
                        this.skipped = if reached { failing } else { vec![] };
                    }
                    None => {}
                }
                let now = now_ms();
                if !keys.is_empty() || (full && !cancelled && reached) {
                    this.store.update(cx, |store, cx| store.edit_prefs(cx, |p| {
                        if full && !cancelled && reached {
                            p.library_options.updated_at = now;
                            p.last_library_update = now;
                        }
                        for key in keys {
                            p.library_options.times.entry(key).or_default().checked = now;
                        }
                    }));
                }
                this.checking = None;
                this.cancel_update.store(false, std::sync::atomic::Ordering::Relaxed);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn skipped_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.checking.is_some() {
            return None;
        }
        let store = self.store.read(cx);
        let area = if self.updates_page { crate::store::Area::Updates } else { crate::store::Area::Library };
        let shown: Vec<Failing> = self
            .skipped
            .iter()
            .filter(|f| !store.prefs().paused_sources.contains(&f.id) && !store.hides(area, &f.id))
            .cloned()
            .collect();
        if shown.is_empty() {
            return None;
        }
        let open = self.skipped_open;
        let lbl = if shown.len() == 1 {
            "1 skipped".to_string()
        } else {
            format!("{} skipped", shown.len())
        };
        let rows: Vec<_> = shown
            .into_iter()
            .enumerate()
            .map(|(i, f)| {
                let (id, name, error, left) = (f.id.clone(), f.name.clone(), f.error.clone(), f.left.len());
                let f_retry = f.clone();
                let r_row = crate::design::resolved();
                div()
                    .px(u(14.))
                    .py(u(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(rgb(theme::rule())))
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(div().text_size(u(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(format!("{name} was skipped")))
                    .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(if left == 0 {
                        "Failed 3 times in a row. Stopped checking this source.".to_string()
                    } else {
                        format!("Failed 3 times in a row. {left} series weren't checked.")
                    }))
                    .child(
                        div()
                            .px(u(8.))
                            .py(u(6.))
                            .rounded(u(r_row.radii.btn))
                            .bg(rgb(theme::bg()))
                            .font_family(crate::fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::danger_text()))
                            .child(error),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(6.))
                            .child(
                                crate::ui::action_button_compact(("skip-retry", i), "Try again", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.skipped_open = false;
                                        this.retry_skipped(f_retry.clone(), cx);
                                    })),
                            )
                            .child(
                                crate::ui::action_button_compact(("skip-pause", i), format!("Pause {name}"), crate::ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.skipped_open = false;
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| crate::store::flip(&mut p.paused_sources, id.clone())));
                                        cx.notify();
                                    })),
                            ),
                    )
            })
            .collect();
        let panel = open.then(|| {
            let r_sk = crate::design::resolved();
            let box_el = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("skipped-menu")
                    .relative()
                    .w(u(320.))
                    .rounded(u(r_sk.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg()
                    .occlude(),
                &r_sk,
            )
            .child(
                div()
                    .id("skipped-menu-scroll")
                    .track_scroll(&self.skipped_scroll)
                    .max_h(u(380.))
                    .overflow_y_scroll()
                    .pr(u(12.))
                    .children(rows),
            )
            .child(crate::scrollbar("upd-skipped-bar", self.skipped_scroll.clone()))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.skipped_open = false;
                this.skipped_closed = Some(Instant::now());
                cx.notify();
            }));
            gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(box_el)).with_priority(3)
        });
        Some(
            div()
                .relative()
                .child(
                    crate::ui::action_button("skipped-btn", lbl, crate::ui::ButtonTone::Danger)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let just_closed = this.skipped_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                            let next = !this.skipped_open && !just_closed;
                            this.close_updates_popovers();
                            this.skipped_open = next;
                            cx.notify();
                        })),
                )
                .children(panel.map(|p| div().absolute().right_0().top(u(38.)).child(p)))
                .into_any_element(),
        )
    }


    fn error_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let key = self.key_of(i);
        let s = &self.series[i];
        let message = self.errors.messages.get(&key).cloned().unwrap_or_default();
        let retry_key = key.clone();
        let clear_key = key.clone();
        let busy = self.checking.is_some();
        let r = crate::design::resolved();
        crate::ui::apply_row_rail(
            div()
                .id(("err-row", i))
                .h(u(142.))
                .py(u(10.))
                .px(u(8.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .flex()
                .flex_col()
                .gap(u(4.)),
            crate::ui::RowRail::Failed,
            &r,
        )
            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string()))
            .child(div().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(s.source_name.clone()))
            .child(div().id(("failure", i)).text_size(u(13.)).line_height(u(17.)).line_clamp(2).text_ellipsis().text_color(rgb(theme::danger_text()))
                .child(message.clone()).tooltip({
                    let tip_msg = message.clone();
                    move |_, cx| cx.new(|_| crate::Tip(tip_msg.clone().into())).into()
                }))
            .child(div().mt_auto().flex().gap(u(6.))
                .child(crate::ui::action_button_compact(("retry-update", i), "Retry", crate::ui::ButtonTone::Primary).when(busy, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.checking.is_none() {
                            this.check_targets(Some([retry_key.clone()].into()), cx);
                        }
                    })))
                .child(crate::ui::action_button_compact(("move-update", i), "Migrate", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.open = false;
                    let show_hidden = this.show_hidden_cats;
                    let area = if this.updates_page {
                        crate::store::Area::Updates
                    } else {
                        crate::store::Area::Library
                    };
                    let series = {
                        let store = this.store.read(cx);
                        store
                            .get(&key.0, &key.1)
                            .filter(|s| s.in_library && store.is_visible(area, s, show_hidden))
                            .cloned()
                    };
                    if let Some(series) = series {
                        cx.emit(BulkMigrate(vec![series]));
                    }
                    cx.notify();
                })))
                .child(crate::ui::action_button_compact(("open-update", i), "Open", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.open = false;
                    this.open(i, cx);
                })))
                .child(crate::ui::action_button_compact(("copy-update", i), "Copy", crate::ui::ButtonTone::Secondary).on_click({
                    let label = format!("{} — {}: {}", self.store.read(cx).display_title(&s.source, s.url(), s.title()), s.source_name, message);
                    cx.listener(move |_, _, _, cx| {
                        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(label.clone()));
                    })
                }))
                .child(crate::ui::action_button_compact(("clear-update", i), "Clear", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.messages.remove(&clear_key);
                    this.save_update_errors();
                    this.errors_dirty = true;
                    cx.notify();
                }))))
            .into_any_element()
    }

    pub(super) fn error_drawer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.errors.open {
            return None;
        }
        let rows = self.error_rows.clone();
        let empty = rows.is_empty();
        let busy = self.checking.is_some();
        let title = if self.updates_page { "Update errors" } else { "Library update errors" };
        let drawer = crate::ui::drawer_shell("error-drawer", 460.)
            .py(u(24.)).pl(u(24.)).pr(u(4.)).gap(u(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().pr(u(20.)).child(crate::ui::modal_header(
                title,
                "close-errors",
                cx.listener(|this, _, _, cx| {
                    this.errors.open = false;
                    cx.notify();
                }),
            )))
            .when(!empty, |d| d.child(div().pr(u(20.)).flex().gap(u(8.))
                .child(crate::ui::action_button_compact("retry-errors", "Retry all", crate::ui::ButtonTone::Primary).when(busy, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.checking.is_none() {
                            let keys = this.error_rows.iter().map(|&i| this.key_of(i)).collect();
                            this.check_targets(Some(keys), cx);
                        }
                    })))
                .child(crate::ui::action_button_compact("copy-all-errors", "Copy all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    let store = this.store.read(cx);
                    let text: String = this.error_rows.iter().filter_map(|&i| {
                        let s = this.series.get(i)?;
                        let msg = this.errors.messages.get(&this.key_of(i))?;
                        Some(format!("{} — {}: {msg}", store.display_title(&s.source, s.url(), s.title()), s.source_name))
                    }).collect::<Vec<_>>().join("\n");
                    if !text.is_empty() {
                        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(text));
                    }
                })))
                .child(crate::ui::action_button_compact("clear-errors", "Clear all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    this.errors.messages.clear();
                    this.save_update_errors();
                    this.errors_dirty = true;
                    cx.notify();
                })))))
            .when(empty, |d| d.child(div().pr(u(20.)).text_size(u(13.)).text_color(rgb(theme::muted())).child(if busy { "Checking for updates…" } else { "No errors to show." })))
            .when(!empty, |d| {
                d.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.error_scroll.0.borrow().base_handle.max_offset().y))))
                        .child(
                            gpui::uniform_list(
                                "update-failures",
                                rows.len(),
                                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.map(|r| this.error_row(rows[r], cx)).collect::<Vec<_>>()),
                            )
                            .track_scroll(&self.error_scroll)
                            .size_full(),
                        )
                        .child(crate::scrollbar("upd-errors-bar", self.error_scroll.clone())),
                )
            });
        Some(div().id("errors-overlay").absolute().inset_0().occlude().bg(theme::scrim(0x66))
            .flex().justify_end().on_click(cx.listener(|this, _, _, cx| {
                this.errors.open = false;
                cx.notify();
            }))
            .child(drawer).into_any_element())
    }

    pub(super) fn refresh_button(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.checking.is_some();
        let icon = gpui::svg()
            .path("icons/refresh.svg")
            .size(u(15.))
            .text_color(rgb(theme::muted()))
            .group_hover(id, |s| s.text_color(rgb(theme::text())));
        let icon = if busy {
            icon.with_animation("lib-refresh-spin", Animation::new(Duration::from_millis(900)).repeat(), |s, t| {
                s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::TAU * t)))
            })
            .into_any_element()
        } else {
            icon.into_any_element()
        };
        let r_rb = crate::design::resolved();
        div()
            .id(id)
            .group(id)
            .flex_none()
            .size(u(34.))
            .rounded(u(crate::ui::button_radius(&r_rb, 34.)))
            .when(r_rb.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_rb))
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::surface())))
            .child(icon)
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(if busy { "Stop checking updates" } else { "Update library" }.into())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if busy {
                    this.cancel_updates(cx);
                } else {
                    this.check_for_updates(cx);
                }
            }))
            .into_any_element()
    }

}

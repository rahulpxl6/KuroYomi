//! Navigation, toast, NSFW sync, cookie clearing, manga/migrate/ext-settings, and reader actions.

use super::*;

impl Root {
    /// Remembers which sources the repos flag as 18+, or as mixing 18+ in, so they can be hidden.
    pub(super) fn sync_nsfw(&mut self, cx: &mut Context<Self>) {
        let (nsfw, mixed): (Vec<String>, Vec<String>) = {
            let Some(index) = self.registry.read(cx).index.clone() else { return };
            // Only sources in use: installed ones, and ones a saved series came from.
            let mut used: std::collections::HashSet<String> = self.store.read(cx).all_series().iter().map(|s| s.source.clone()).collect();
            used.extend(self.registry.read(cx).sources.iter().map(|s| s.id.clone()));
            let ids = |flag: fn(&extensions::Ext) -> bool| -> Vec<String> {
                index.iter().filter(|e| flag(e)).flat_map(|e| e.source_ids.iter()).filter(|id| used.contains(*id)).cloned().collect()
            };
            (ids(|e| e.nsfw), ids(|e| e.mixed))
        };
        let p = self.store.read(cx).prefs();
        if nsfw.iter().all(|id| p.nsfw_sources.contains(id)) && mixed.iter().all(|id| p.mixed_sources.contains(id)) {
            return;
        }
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                for (known, new) in [(&mut p.nsfw_sources, nsfw), (&mut p.mixed_sources, mixed)] {
                    for id in new {
                        if !known.contains(&id) {
                            known.push(id);
                        }
                    }
                }
            })
        });
    }

    pub(super) fn zoom_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        set_zoom(zoom() + delta);
        let z = zoom();
        self.store.update(cx, |s, cx| s.set_zoom(z, cx));
        cx.refresh_windows();
    }

    pub(crate) fn open_source_view(&mut self, id: &str, latest: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Tab::Browse, window, cx);
        self.browse_sub = BrowseSub::Sources;
        self.browse_in_source = true;
        self.browse_tabs.pick(0);
        self.sources_view.update(cx, |s, cx| {
            let _ = s.close_overlay(cx);
            s.set_migrate_mode(false, cx);
        });
        self.browse.update(cx, |b, cx| {
            if latest {
                b.select_latest(id, cx);
            } else {
                b.select(id, cx);
            }
        });
    }

    pub(super) fn open_source_search(&mut self, id: &str, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Tab::Browse, window, cx);
        self.browse_sub = BrowseSub::Sources;
        self.browse_in_source = true;
        self.browse_tabs.pick(0);
        self.sources_view.update(cx, |s, cx| {
            let _ = s.close_overlay(cx);
            s.set_migrate_mode(false, cx);
        });
        self.browse.update(cx, |b, cx| b.search_for(id, query, cx));
    }

    pub(crate) fn show(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.is_some() {
            self.close_reader(window, cx);
        }
        let effective = match tab {
            Tab::Extensions => {
                self.browse_sub = BrowseSub::Extensions;
                self.browse_in_source = false;
                self.browse_tabs.pick(1);
                Tab::Browse
            }
            Tab::Saved => {
                self.downloads_sub = DownloadsSub::Downloaded;
                self.downloads_tabs.pick(1);
                Tab::Downloads
            }
            Tab::Downloads => {
                self.downloads_sub = DownloadsSub::Queue;
                self.downloads_tabs.pick(0);
                Tab::Downloads
            }
            Tab::Browse => {
                self.browse_sub = BrowseSub::Sources;
                self.browse_in_source = false;
                self.browse_tabs.pick(0);
                self.sources_view.update(cx, |s, cx| s.set_migrate_mode(false, cx));
                Tab::Browse
            }
            other => other,
        };
        if self.tab == Tab::Settings && effective != Tab::Settings
            && let Some(settings) = self.settings.as_ref()
        {
            settings.update(cx, |s, cx| {
                s.flush_pending_inputs(cx);
                while s.close_overlay(cx) {}
            });
        }
        if effective != Tab::Browse || !self.browse_in_source {
            self.browse.update(cx, |b, cx| {
                let _ = b.close_overlay(cx);
            });
        }
        if effective != Tab::Browse || self.browse_in_source || self.browse_sub != BrowseSub::Sources {
            self.sources_view.update(cx, |s, cx| {
                let _ = s.close_overlay(cx);
            });
        }
        if effective != Tab::Search {
            self.global.update(cx, |g, cx| {
                let _ = g.close_overlay(cx);
            });
        }
        if let Some((es, _)) = self.ext_settings.take() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        if let Some((prev, _)) = self.migrate.take() {
            prev.update(cx, |m, cx| m.flush_settings(cx));
        }
        self.shortcuts_open = false;
        self.menu.update(cx, |m, cx| m.close(cx));
        self.pin_menu = None;
        self.tab = effective;
        self.library.update(cx, |l, cx| {
            l.close_all_overlays(cx);
            l.set_updates_page(effective == Tab::Updates);
            // Recount on coming back, in case files changed outside KuroYomi
            l.invalidate_downloads();
            cx.notify();
        });
        self.close_manga(cx);
        if tab == Tab::Search {
            self.global.update(cx, |g, cx| g.focus_input(window, cx));
        } else {
            // Keep Root focused when leaving views like Global Search whose inputs unmount,
            // otherwise GPUI drops window focus to None and shell shortcuts stop firing.
            self.focus.focus(window, cx);
        }
        match tab {
            Tab::Extensions if self.catalog.is_none() => {
                let registry = self.registry.clone();
                let (store, cache) = (self.store.clone(), self.cache.clone());
                let catalog = cx.new(|cx| Catalog::new(registry, store, cache, cx));
                self._subs.push(cx.subscribe_in(&catalog, window, |this, _, ev: &catalog::BrowseSource, window, cx| {
                    this.open_source_view(&ev.0, false, window, cx);
                }));
                self._subs.push(cx.observe(&catalog, |_, _, cx| cx.notify()));
                self.catalog = Some(catalog);
            }
            Tab::History if self.history.is_none() => {
                let (store, registry, cache) = (self.store.clone(), self.registry.clone(), self.cache.clone());
                let history = cx.new(|cx| History::new(store, registry, cache, cx));
                self._subs.push(cx.subscribe_in(&history, window, |this, _, ev: &Resume, window, cx| this.resume(ev, window, cx)));
                self._subs.push(cx.subscribe_in(&history, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)));
                self.history = Some(history);
            }
            Tab::Feed if self.feed.is_none() => {
                let (registry, store, cache) = (self.registry.clone(), self.store.clone(), self.cache.clone());
                let feed = cx.new(|cx| feed::Feed::new(registry, store, cache, cx));
                self._subs.push(cx.subscribe_in(&feed, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)));
                self._subs.push(cx.subscribe_in(&feed, window, |this, _, ev: &global::SeeAll, window, cx| {
                    this.open_source_view(&ev.source_id, true, window, cx);
                }));
                self.feed = Some(feed);
            }
            Tab::Stats if self.stats.is_none() => {
                let (store, registry) = (self.store.clone(), self.registry.clone());
                let view = cx.new(|cx| stats::StatsView::new(store, registry, cx));
                self._subs.push(cx.subscribe_in(&view, window, |this, _, ev: &stats::StatsEvent, window, cx| match ev {
                    stats::StatsEvent::HistoryDay(day) => {
                        this.show(Tab::History, window, cx);
                        if let Some(h) = &this.history {
                            let day = day.clone();
                            h.update(cx, |h, cx| h.set_day_filter(Some(day), cx));
                        }
                    }
                    stats::StatsEvent::Browse => this.show(Tab::Browse, window, cx),
                    stats::StatsEvent::LibraryFilter(filter) => {
                        let filter = filter.clone();
                        this.show(Tab::Library, window, cx);
                        this.library.update(cx, |lib, cx| lib.apply_stat_filter(filter, cx));
                    }
                }));
                self.stats = Some(view);
            }
            Tab::Saved => {
                if let Some(saved) = &self.saved {
                    saved.update(cx, |s, cx| s.rescan(cx));
                } else {
                    let (store, registry, cache) = (self.store.clone(), self.registry.clone(), self.cache.clone());
                    let saved = cx.new(|cx| saved::Saved::new(store, registry, cache, cx));
                    self._subs.push(cx.subscribe_in(&saved, window, |this, _, ev: &saved::OpenSaved, window, cx| this.open_saved(ev, window, cx)));
                    self.saved = Some(saved);
                }
            }
            Tab::Settings if self.settings.is_none() => {
                let store = self.store.clone();
                let settings = cx.new(|cx| settings::Settings::new(store, cx));
                self._subs.push(cx.subscribe_in(&settings, window, |this, _, ev: &settings::SettingsEvent, window, cx| match ev {
                    settings::SettingsEvent::ClearCovers => {
                        let evicted = this.cache.update(cx, |c, _| c.clear());
                        drop_images(cx, None, evicted);
                        cx.notify();
                    }
                    settings::SettingsEvent::ApplyNetwork => {
                        let p = this.store.read(cx).prefs().clone();
                        apply_network_prefs(&this.host_handle, &p, cx);
                    }
                    settings::SettingsEvent::OpenExtensions => this.show(Tab::Extensions, window, cx),
                    settings::SettingsEvent::OpenShortcuts => this.open_shortcuts(cx),
                    settings::SettingsEvent::ApplyAppIcon => app_icon::apply_to_window(window),
                    settings::SettingsEvent::LockApp => this.lock_if_configured(cx),
                    settings::SettingsEvent::ClearHostCookies => this.clear_host_cookies(cx),
                    settings::SettingsEvent::Toast { message, is_error } => {
                        this.show_toast(message.clone(), *is_error, cx);
                    }
                    settings::SettingsEvent::ResetBrowserOnly => {
                        let host = this.host_handle.clone();
                        let settings_ent = this.settings.clone();
                        cx.spawn(async move |this, cx| {
                            let res = host.reset_browser_only().await;
                            let (msg, is_err) = match res {
                                Ok(v) => {
                                    let n = v.as_i64().unwrap_or(0);
                                    diag::record(2, "network", &format!("Reset browser-only hosts ({n} cleared)"));
                                    (format!("Reset {n} browser-only host/session entry(ies)."), false)
                                }
                                Err(e) => {
                                    diag::record(1, "network", &format!("Reset browser-only hosts failed: {e}"));
                                    (format!("Couldn't reset browser-only hosts: {e}"), true)
                                }
                            };
                            let _ = this.update(cx, |this, cx| {
                                if let Some(s) = &settings_ent {
                                    s.update(cx, |s, cx| s.set_maint_note(msg.clone(), cx));
                                }
                                this.show_toast(msg, is_err, cx);
                            });
                        })
                        .detach();
                    }
                }));
                self.settings = Some(settings);
            }
            _ => {}
        }
        cx.notify();
    }


    pub(super) fn clear_host_cookies(&mut self, cx: &mut Context<Self>) {
        if self.locked {
            if let Some(s) = &self.settings {
                s.update(cx, |s, cx| s.set_cookie_note("Unlock the app before clearing cookies.".into(), false, cx));
            }
            return;
        }
        if self.clearing_cookies {
            return;
        }
        self.clearing_cookies = true;
        let host = self.host_handle.clone();
        let data_dir = self.data_dir.clone();
        let settings_ent = self.settings.clone();
        if let Some(s) = &settings_ent {
            s.update(cx, |s, cx| s.set_cookie_note("Clearing cookies & WebView data…".into(), true, cx));
        }
        // Suppress WebView->Host cookie sync while clearing, and clear WebView2 *before*
        // host.clear_cookies() destroys BrowserFetch views (prevents aborted clear & resurrection).
        let clear_guard = webviews::begin_cookie_clear();
        let wv_rx = webviews::clear_browsing_data(cx, &data_dir);
        cx.spawn(async move |this, cx| {
            let wv_res = wv_rx.await.unwrap_or_else(|_| Err("WebView clear task ended unexpectedly".into()));
            let host_res = host.clear_cookies().await;
            let (msg, is_err) = match (host_res, wv_res) {
                (Ok(_), Ok(wv_msg)) => (format!("Cleared host cookies; {wv_msg}"), false),
                (Ok(_), Err(we)) => (format!("Cleared host cookies; {we}"), true),
                (Err(he), Ok(wv_msg)) => (format!("Host cookie clear failed ({he}); {wv_msg}"), true),
                (Err(he), Err(we)) => (format!("Host cookie clear failed ({he}); {we}"), true),
            };
            diag::record(if is_err { 1 } else { 2 }, "privacy", &msg);
            let _ = this.update(cx, |this, cx| {
                webviews::clear_known_cookies(cx);
                drop(clear_guard);
                this.clearing_cookies = false;
                if let Some(s) = &settings_ent {
                    s.update(cx, |s, cx| s.set_cookie_note(msg.clone(), false, cx));
                }
                this.show_toast(msg, is_err, cx);
            });
        })
        .detach();
    }

    fn classify_toast_tone(msg: &str, is_error: bool) -> ui::ToastTone {
        if is_error {
            return ui::ToastTone::Error;
        }
        let low = msg.to_ascii_lowercase();
        if ["saved", "copied", "added", "restored", "cleared", "deleted", "removed", "migrated", "updated", "reset ", "done"]
            .iter()
            .any(|k| low.contains(k))
        {
            ui::ToastTone::Ok
        } else if ["paused", "warning", "skipped", "could not", "cannot", "offline", "limit"]
            .iter()
            .any(|k| low.contains(k))
        {
            ui::ToastTone::Warn
        } else {
            ui::ToastTone::Info
        }
    }

    pub(crate) fn show_toast(&mut self, msg: String, is_error: bool, cx: &mut Context<Self>) {
        let tone = Self::classify_toast_tone(&msg, is_error);
        self.show_toast_toned(msg, tone, cx);
    }

    pub(crate) fn show_toast_toned(&mut self, msg: String, tone: ui::ToastTone, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        push_toast_bounded(&mut self.toasts, ToastEntry { msg, tone, seq }, MAX_VISIBLE_TOASTS);
        let dur = if tone == ui::ToastTone::Error {
            std::time::Duration::from_secs(7)
        } else {
            std::time::Duration::from_secs(5)
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(dur).await;
            let _ = this.update(cx, |this, cx| {
                let before = this.toasts.len();
                this.toasts.retain(|t| t.seq != seq);
                if this.toasts.len() != before {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Single coordinator for all bottom-right transient overlays (`update::Banner`, `global-update-pill`,
    /// `ext-update-banner`, `library-undo`, `app-toast`).
    pub(super) fn bottom_overlay_layout(&self, cx: &App) -> BottomOverlays {
        let hide_for_drawer = self.any_right_drawer_open(cx);
        let checking_app = self.checking(cx);
        let on_extensions = self.tab == Tab::Browse && self.browse_sub == BrowseSub::Extensions && !self.browse_in_source;
        let bulk = self.bulk_dock_bottom_inset(cx);
        let prefs = self.store.read(cx).prefs();

        let show_app_banner = !self.locked && self.reader.is_none() && !hide_for_drawer && !checking_app && update::pending(self.store.read(cx)).is_some();
        let show_lib_pill = !self.locked
            && self.reader.is_none()
            && !hide_for_drawer
            && !matches!(self.tab, Tab::Library | Tab::Updates)
            && self.library.read(cx).checking().is_some();
        let show_undo = !self.locked && self.reader.is_none() && !hide_for_drawer && !self.store.read(cx).library_undo().is_empty();
        let show_ext_banner = !self.locked
            && self.reader.is_none()
            && !hide_for_drawer
            && !on_extensions
            && !prefs.ext_update_banner_off
            && !checking_app
            && {
                let (ext_updates, sig) = self.registry.read(cx).visible_update_summary(self.store.read(cx));
                ext_updates > 0 && !sig.is_empty() && sig != prefs.dismissed_ext_update
            };

        let mut y = 20. + bulk;
        let app_banner_bottom = y + 4.;
        if show_app_banner {
            y += 52.;
        }
        let lib_pill_bottom = y;
        if show_lib_pill {
            y += 60.;
        }
        let undo_bottom = y + 4.;
        if show_undo {
            y += 58.;
        }
        let ext_banner_bottom = y + 4.;
        if show_ext_banner {
            y += 48.;
        }
        let show_check_pill = !self.locked
            && self.check.as_ref().is_some_and(|c| c.read(cx).pill_visible());
        let check_pill_bottom = y + 4.;
        if show_check_pill {
            y += 52.;
        }
        let toast_bottom = y;
        BottomOverlays {
            hide_for_drawer,
            show_app_banner,
            app_banner_bottom,
            show_lib_pill,
            lib_pill_bottom,
            show_undo,
            undo_bottom,
            show_ext_banner,
            ext_banner_bottom,
            show_check_pill,
            check_pill_bottom,
            toast_bottom,
        }
    }

    pub(super) fn any_right_drawer_open(&self, cx: &App) -> bool {
        if self.manga.is_some() || self.migrate.is_some() || self.ext_settings.is_some() {
            return true;
        }
        match self.tab {
            Tab::Library | Tab::Updates => self.library.read(cx).has_open_drawer(),
            Tab::Browse if self.browse_in_source => self.browse.read(cx).has_open_drawer(),
            Tab::Browse if matches!(self.browse_sub, BrowseSub::Sources | BrowseSub::Migrate) => self.sources_view.read(cx).has_open_drawer(),
            Tab::Browse if self.browse_sub == BrowseSub::Extensions => self.catalog.as_ref().is_some_and(|c| c.read(cx).has_open_drawer()),
            _ => false,
        }
    }

    pub(super) fn bulk_dock_bottom_inset(&self, cx: &App) -> f32 {
        if !self.locked
            && self.reader.is_none()
            && matches!(self.tab, Tab::Library | Tab::Updates)
            && self.library.read(cx).bulk_dock_active()
            && !ui::is_bulk_dock_top_strip(&design::resolved())
        {
            74.
        } else {
            0.
        }
    }

    pub(super) fn render_toast(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.locked || self.toasts.is_empty() {
            return None;
        }
        let layout = self.bottom_overlay_layout(cx);
        let bottom_px = layout.toast_bottom;
        let items: Vec<gpui::Stateful<gpui::Div>> = self
            .toasts
            .iter()
            .map(|entry| {
                let seq = entry.seq;
                let dur = if entry.tone == ui::ToastTone::Error {
                    std::time::Duration::from_secs(7)
                } else {
                    std::time::Duration::from_secs(5)
                };
                let dismiss = ui::action_button_compact(
                    SharedString::from(format!("app-toast-dismiss-{seq}")),
                    "Dismiss",
                    ui::ButtonTone::Secondary,
                )
                .h(u(24.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toasts.retain(|t| t.seq != seq);
                    cx.notify();
                }))
                .into_any_element();
                ui::toast(
                    SharedString::from(format!("app-toast-{seq}")),
                    entry.msg.clone(),
                    entry.tone,
                    Some((SharedString::from(format!("toast-cd-{seq}")), dur)),
                    None,
                    Some(dismiss),
                )
            })
            .collect();
        Some(
            div()
                .absolute()
                .right(u(20.))
                .bottom(u(bottom_px))
                .flex()
                .flex_col()
                .items_end()
                .gap(u(8.))
                .children(items),
        )
    }

    pub(crate) fn open_manga(&mut self, ev: &OpenManga, window: &mut Window, cx: &mut Context<Self>) {
        let (source, cache, store, registry, manga) = (ev.source.clone(), self.cache.clone(), self.store.clone(), self.registry.clone(), ev.manga.clone());
        let view = cx.new(|cx| MangaView::new(source, cache, store, registry, manga, cx));
        self.attach_manga(view, window, cx);
    }

    pub(crate) fn open_manga_chapters(&mut self, ev: &OpenManga, window: &mut Window, cx: &mut Context<Self>) {
        let (source, cache, store, registry, manga) = (ev.source.clone(), self.cache.clone(), self.store.clone(), self.registry.clone(), ev.manga.clone());
        let view = cx.new(|cx| {
            let mut m = MangaView::new(source, cache, store, registry, manga, cx);
            m.pending_scroll_chapters = true;
            m
        });
        self.attach_manga(view, window, cx);
    }

    pub(super) fn open_saved(&mut self, ev: &saved::OpenSaved, window: &mut Window, cx: &mut Context<Self>) {
        let (source, cache, store, registry, manga, chapters) = (ev.source.clone(), self.cache.clone(), self.store.clone(), self.registry.clone(), ev.manga.clone(), ev.chapters.clone());
        let view = cx.new(|cx| MangaView::local(source, cache, store, registry, manga, chapters, cx));
        self.attach_manga(view, window, cx);
    }

    fn attach_manga(&mut self, view: Entity<MangaView>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(&view, window, |this, view, ev: &MangaEvent, window, cx| match ev {
            MangaEvent::Back => this.close_manga(cx),
            MangaEvent::ToggleExpand => {
                if !design::resolved().series_panel_supports_expand {
                    return;
                }
                this.panel_expanded = !this.panel_expanded;
                let exp = this.panel_expanded;
                view.update(cx, |m, cx| {
                    m.expanded = exp;
                    cx.notify();
                });
                this.panel_moves += 1;
                this.panel_anim_start = Some((std::time::Instant::now(), this.panel_last_w));
                cx.notify();
            }
            MangaEvent::Read { chapters, index, page } => {
                let (source, manga) = { let v = view.read(cx); (v.source.clone(), v.manga.clone()) };
                this.open_reader(source, manga, chapters.clone(), *index, *page, window, cx);
            }
            MangaEvent::Migrate => {
                let saved = { let v = view.read(cx); this.store.read(cx).get(&v.source.id, v.manga["url"].as_str().unwrap_or_default()).cloned() };
                if let Some(series) = saved {
                    this.open_migrate(series, window, cx);
                }
            }
            MangaEvent::SearchQuery(query) => {
                let query = query.clone();
                this.show(Tab::Search, window, cx);
                this.global.update(cx, |g, cx| g.search(query, cx));
            }
            MangaEvent::SourceSettings(source_id) => {
                this.open_ext_settings(source_id, cx);
            }
            MangaEvent::OpenTrackingSettings => {
                this.show(Tab::Settings, window, cx);
                if let Some(settings) = this.settings.as_ref() {
                    settings.update(cx, |s, cx| s.open_tracking_page(cx));
                }
            }
        });
        if self.manga.is_none() {
            self.panel_moves += 1;
            self.panel_anim_start = Some((std::time::Instant::now(), self.panel_last_w));
        }
        view.update(cx, |m, _| m.expanded = self.panel_expanded);
        self.closing = None;
        self.manga = Some((view, sub));
        cx.notify();
    }

    pub(super) fn close_manga(&mut self, cx: &mut Context<Self>) {
        let Some((view, _)) = self.manga.take() else { return };
        if let Some(saved) = &self.saved {
            saved.update(cx, |s, cx| s.rescan(cx));
        }
        view.update(cx, |m, _| m.expanded = false);
        self.closing = Some(view);
        self.panel_drag = None;
        self.panel_moves += 1;
        self.panel_anim_start = Some((std::time::Instant::now(), self.panel_last_w));
        let moves = self.panel_moves;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL_SLIDE).await;
            let _ = this.update(cx, |this, cx| {
                if this.panel_moves == moves {
                    this.closing = None;
                    this.panel_expanded = false;
                    this.panel_anim_start = None;
                    this.panel_last_w = 0.;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_ext_settings(&mut self, source_id: &str, cx: &mut Context<Self>) {
        let site_arg = {
            let reg = self.registry.read(cx);
            let Some(info) = reg.sources.iter().find(|s| s.id == source_id) else {
                return;
            };
            let names: Vec<_> = reg
                .sources
                .iter()
                .filter(|s| s.pkg == info.pkg)
                .map(|s| (s.lang.clone(), s.name.clone()))
                .collect();
            let site = extensions::site_of(&info.name);
            let pkg = info.pkg.clone();
            let split = !extensions::split_sites(&names).is_empty();
            (pkg, split.then_some(site))
        };
        let Some(view) = ext_settings::ExtSettings::open(
            &self.registry,
            &self.store,
            &site_arg.0,
            site_arg.1.as_deref(),
            Some(source_id),
            cx,
        ) else {
            return;
        };
        if let Some((prev, _)) = self.ext_settings.take() {
            prev.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        let sub = cx.subscribe(&view, |this, _, _: &ext_settings::Close, cx| {
            this.ext_settings = None;
            cx.notify();
        });
        self.ext_settings = Some((view, sub));
        cx.notify();
    }

    fn open_migrate(&mut self, series: store::Series, window: &mut Window, cx: &mut Context<Self>) {
        self.open_mass_migrate(vec![series], window, cx);
    }

    pub(super) fn open_mass_migrate(&mut self, queue: Vec<store::Series>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = queue.first().cloned() else { return };
        if let Some((es, _)) = self.ext_settings.take() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        if let Some((prev, _)) = self.migrate.take() {
            prev.update(cx, |m, cx| m.flush_settings(cx));
        }
        self.shortcuts_open = false;
        self.menu.update(cx, |m, cx| m.close(cx));
        self.pin_menu = None;
        let rest: Vec<store::Series> = queue.into_iter().skip(1).collect();
        let (registry, store, cache) = (self.registry.clone(), self.store.clone(), self.cache.clone());
        let view = cx.new(|cx| migrate::Migrate::mass(first, rest, &registry, store, cache, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, ev: &migrate::MigrateEvent, window, cx| {
            this.migrate = None;
            if let migrate::MigrateEvent::Done { source, manga, migrated_count } = ev {
                if *migrated_count > 1 {
                    this.show_toast(format!("Migrated {migrated_count} series."), false, cx);
                }
                this.open_manga(&OpenManga { source: source.clone(), manga: manga.clone() }, window, cx);
            }
            cx.notify();
        });
        self.migrate = Some((view, sub));
        cx.notify();
    }

    pub(super) fn resume(&mut self, ev: &Resume, window: &mut Window, cx: &mut Context<Self>) {
        self.open_reader(ev.source.clone(), ev.manga.clone(), ev.chapters.clone(), ev.index, ev.page, window, cx);
    }

    pub(super) fn checking(&self, cx: &App) -> bool {
        self.check.iter().chain(self.ext_check.iter().map(|c| &c.1)).any(|c| c.read(cx).is_open())
    }

    pub(super) fn close_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((reader, _)) = self.reader.take() else { return };
        reader.update(cx, |r, cx| {
            r.flush_session(cx);
            r.release_all(Some(window), cx);
            r.release_previews(Some(window), cx);
            r.leave_fullscreen(window);
        });
        sync::run(self.store.clone(), cx);
        self.focus.focus(window, cx);
        cx.notify();
    }


    #[allow(clippy::too_many_arguments)]
    fn open_reader(
        &mut self,
        source: Source,
        manga: Value,
        chapters: Arc<Vec<Value>>,
        index: usize,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (cache, store) = (self.cache.clone(), self.store.clone());
        let reader = cx.new(|cx| Reader::new(source, cache, store, manga, chapters, index, page, window, cx));
        let sub = cx.subscribe_in(&reader, window, |this, _, _: &ReaderEvent, window, cx| {
            this.close_reader(window, cx);
        });
        self.reader = Some((reader, sub));
        cx.notify();
    }

}


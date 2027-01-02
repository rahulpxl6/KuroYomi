//! Data-directory resolution, extension-host launch, keybindings, window creation, and `Root::new`.

use super::*;

impl Root {
    fn new(host: Arc<Host>, data_dir: PathBuf, store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        note_activity();
        let cache = cx.new(|_| ImageCache::default_pools());
        let store = cx.new(|_| store);
        sync::run(store.clone(), cx);
        set_zoom(store.read(cx).zoom());
        downloads::apply(&store.read(cx).prefs().download_dir, store.read(cx).prefs().download_format);
        downloads::set_concurrency(store.read(cx).prefs().download_concurrency);
        downloads::set_page_concurrency(store.read(cx).prefs().download_page_concurrency);
        downloads::set_sources_limit(store.read(cx).prefs().download_sources_limit);
        downloads::set_page_delay_ms(store.read(cx).prefs().download_delay_ms);
        downloads::set_skip_queue_retry(store.read(cx).prefs().download_skip_queue_retry);
        let group_by_src = store.read(cx).prefs().download_group_by_source;
        let dl_store = store.clone();
        downloads::get(cx).update(cx, |d, cx| {
            d.set_store(dl_store);
            d.set_group_by_source(group_by_src, cx);
        });
        page_cache::set_cap_mb(store.read(cx).page_cache_mb());
        solver::set_url(store.read(cx).solver_url());
        let init_d = design::resolved();
        set_sidebar_width(if store.read(cx).prefs().sidebar_collapsed {
            init_d.sidebar_width_rail
        } else {
            init_d.sidebar_width_wide
        });
        let host_handle = host.clone();
        let prefs_net = store.read(cx).prefs().clone();
        apply_network_prefs(&host_handle, &prefs_net, cx);
        let (md_rt, md_access, md_exp) = {
            let p = store.read(cx).prefs();
            (p.mangadex_refresh_token.clone(), p.mangadex_access_token.clone(), p.mangadex_token_expires_at)
        };
        let md_now = store::now_ms();
        let md_needs_start_renew = !md_rt.trim().is_empty()
            && (md_access.is_empty()
                || md_exp == 0
                || md_now.saturating_add(120_000) >= md_exp
                || md_exp.saturating_sub(md_now) > 31 * 86_400_000);
        if md_needs_start_renew && let Some(_md_guard) = track::try_begin_mangadex_renew(md_now, false) {
            let store_md = store.clone();
            let host_md = host_handle.clone();
            let md_rt_sent = md_rt.clone();
            cx.spawn(async move |_, cx| {
                let _guard = _md_guard;
                let res = cx.background_executor().spawn(async move { track::refresh_mangadex_auth(&md_rt) }).await;
                match res {
                    Ok((access, new_rt, expires_at)) => {
                        let applied = cx.update(|cx| {
                            if store_md.read(cx).prefs().mangadex_refresh_token != md_rt_sent {
                                return false;
                            }
                            store_md.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    p.mangadex_refresh_token = new_rt;
                                    p.mangadex_access_token = access.clone();
                                    p.mangadex_token_expires_at = expires_at;
                                })
                            });
                            true
                        });
                        if applied {
                            diag::record(2, "mangadex", "Renewed MangaDex OAuth token");
                            let _ = host_md.set_mangadex_auth(&access, expires_at).await;
                        }
                    }
                    Err(e) => diag::record(1, "mangadex", &e),
                }
            })
            .detach();
        }
        let registry = cx.new(|cx| Registry::new(host, data_dir.clone(), cx));
        let repos = store.read(cx).repos().to_vec();
        registry.update(cx, |r, cx| r.load_cached_index(repos, cx));
        let library = cx.new(|cx| Library::new(store.clone(), registry.clone(), cache.clone(), cx));
        let browse = cx.new(|cx| Browse::new(registry.clone(), store.clone(), cache.clone(), cx));
        let sources_view = cx.new(|cx| sources::SourcesView::new(registry.clone(), store.clone(), cache.clone(), cx));
        let global = cx.new(|cx| global::GlobalSearch::new(registry.clone(), store.clone(), cache.clone(), cx));
        let menu = menu::init(store.clone(), registry.clone(), cx);
        let subs = vec![
            cx.subscribe_in(&menu, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)),
            cx.subscribe_in(&menu, window, |this, _, ev: &saved::OpenSaved, window, cx| this.open_saved(ev, window, cx)),
            cx.subscribe_in(&menu, window, |this, _, ev: &library::BulkMigrate, window, cx| {
                this.open_mass_migrate(ev.0.clone(), window, cx);
            }),
            cx.subscribe_in(&menu, window, |this, _, ev: &Resume, window, cx| this.resume(ev, window, cx)),
            cx.subscribe(&menu, |this, _, ev: &menu::Select, cx| {
                this.library.update(cx, |l, cx| l.pick_first((ev.0.clone(), ev.1.clone()), cx));
            }),
            cx.observe(&registry, |this, _, cx| {
                this.sync_nsfw(cx);
                cx.notify();
            }),
            cx.observe(&store, |this, _, cx| this.sync_lock_timer(cx)),
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.observe(&browse, |_, _, cx| cx.notify()),
            cx.observe(&sources_view, |_, _, cx| cx.notify()),
            cx.subscribe_in(&browse, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)),
            cx.subscribe(&browse, |this, _, ev: &browse::OpenSourceSettings, cx| {
                this.open_ext_settings(&ev.0, cx);
            }),
            cx.subscribe(&browse, |this, _, _: &browse::BackToSources, cx| {
                this.browse.update(cx, |b, cx| {
                    let _ = b.close_overlay(cx);
                });
                this.browse_in_source = false;
                cx.notify();
            }),
            cx.subscribe_in(&sources_view, window, |this, _, ev: &sources::SelectSource, window, cx| {
                this.open_source_view(&ev.id, ev.latest, window, cx);
            }),
            cx.subscribe(&sources_view, |this, _, ev: &sources::OpenSourceSettings, cx| {
                this.open_ext_settings(&ev.0, cx);
            }),
            cx.subscribe_in(&sources_view, window, |this, _, ev: &sources::MigrateSource, window, cx| {
                this.open_mass_migrate(ev.0.clone(), window, cx);
            }),
            cx.subscribe_in(&global, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)),
            cx.subscribe_in(&global, window, |this, _, ev: &global::SeeAll, window, cx| {
                this.open_source_search(&ev.source_id, ev.query.clone(), window, cx);
            }),
            cx.subscribe_in(&library, window, |this, _, ev: &OpenManga, window, cx| this.open_manga(ev, window, cx)),
            cx.subscribe_in(&library, window, |this, _, ev: &library::OpenMangaChapters, window, cx| this.open_manga_chapters(&ev.0, window, cx)),
            cx.subscribe_in(&library, window, |this, _, ev: &Resume, window, cx| this.resume(ev, window, cx)),
            cx.subscribe_in(&library, window, |this, _, _: &GoBrowse, window, cx| this.show(Tab::Browse, window, cx)),
            cx.subscribe_in(&library, window, |this, _, _: &library::GoLibrarySettings, window, cx| {
                this.show(Tab::Settings, window, cx);
                if let Some(settings) = this.settings.as_ref() {
                    settings.update(cx, |s, cx| s.open_page(settings::SettingsPage::Library, cx));
                }
            }),
            cx.subscribe_in(&library, window, |this, _, ev: &library::BulkMigrate, window, cx| {
                this.open_mass_migrate(ev.0.clone(), window, cx);
            }),
            cx.subscribe_in(&library, window, |this, _, ev: &library::Notice, _, cx| {
                this.show_toast(ev.0.clone(), ev.1, cx);
            }),
        ];
        let tab = match store.read(cx).prefs().start_on.as_str() {
            _ if demo().is_some() => Tab::Browse,
            "updates" => Tab::Updates,
            "history" => Tab::History,
            _ => Tab::Library,
        };
        // NANO_TAB=library|browse|extensions|history|settings|search starts on that tab (debug builds only).
        let tab = if cfg!(debug_assertions) {
            match std::env::var("NANO_TAB").as_deref() {
                Ok("library") => Tab::Library,
                Ok("browse") => Tab::Browse,
                Ok("extensions") => Tab::Extensions,
                Ok("history") => Tab::History,
                Ok("feed") => Tab::Feed,
                Ok("stats") => Tab::Stats,
                Ok("settings") => Tab::Settings,
                Ok("search") => Tab::Search,
                _ => tab,
            }
        } else {
            tab
        };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let banner = cx.new(|cx| update::Banner::new(store.clone(), cx));
        cx.spawn({
            let store = store.clone();
            let registry = registry.clone();
            async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                let (repos, skip_refresh) = cx.update(|cx| {
                    let (repos, due_tracks) = {
                        let s = store.read(cx);
                        (s.repos().to_vec(), s.has_due_track_mutations(store::now_ms()))
                    };
                    let has_catalog = this.read_with(cx, |r, _| r.catalog.is_some()).unwrap_or(false);
                    update::check(store.clone(), false, cx);
                    if due_tracks {
                        store.update(cx, |s, cx| s.flush_track_queue(cx));
                    }
                    (repos, has_catalog)
                });
                if !repos.is_empty() && !skip_refresh {
                    cx.update(|cx| registry.update(cx, |r, cx| r.refresh_index(repos, cx)));
                }
            }
        })
        .detach();
        // Periodically check scheduled auto-backups and library refreshes.
        // Stored on Root so dropping Root cancels the loop immediately (and skips ticks while locked/minimized).
        let scheduler_task = cx.spawn({
            let store = store.clone();
            let library = library.clone();
            let host_md_sched = host_handle.clone();
            async move |this, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
                    let keep = this.update(cx, |root, cx| {
                        if root.locked || is_window_minimized(root.root_hwnd) {
                            return;
                        }
                        let now = store::now_ms();
                        let (bk_h, bk_last, up_h, up_last, wd_auto, wd_url, wd_user, wd_pass, wd_last, wd_etag, md_rt, md_access, md_exp) = {
                            let p = store.read(cx).prefs();
                            (
                                p.auto_backup_hours,
                                p.last_auto_backup,
                                p.auto_update_hours,
                                p.last_library_update,
                                p.webdav_auto_sync,
                                p.webdav_url.clone(),
                                p.webdav_user.clone(),
                                p.webdav_pass.clone(),
                                p.webdav_last_sync,
                                p.webdav_last_etag.clone(),
                                p.mangadex_refresh_token.clone(),
                                p.mangadex_access_token.clone(),
                                p.mangadex_token_expires_at,
                            )
                        };
                        let md_due = !md_rt.trim().is_empty()
                            && (md_access.is_empty()
                                || md_exp == 0
                                || now.saturating_add(120_000) >= md_exp
                                || md_exp.saturating_sub(now) > 31 * 86_400_000);
                        if md_due && let Some(_md_guard) = track::try_begin_mangadex_renew(now, true) {
                            let store_md = store.clone();
                            let host_md = host_md_sched.clone();
                            let md_rt_sent = md_rt.clone();
                            cx.spawn(async move |_, cx| {
                                let _guard = _md_guard;
                                let res = cx.background_executor().spawn(async move { track::refresh_mangadex_auth(&md_rt) }).await;
                                match res {
                                    Ok((access, new_rt, expires_at)) => {
                                        let applied = cx.update(|cx| {
                                            if store_md.read(cx).prefs().mangadex_refresh_token != md_rt_sent {
                                                return false;
                                            }
                                            store_md.update(cx, |s, cx| {
                                                s.edit_prefs(cx, |p| {
                                                    p.mangadex_refresh_token = new_rt;
                                                    p.mangadex_access_token = access.clone();
                                                    p.mangadex_token_expires_at = expires_at;
                                                })
                                            });
                                            true
                                        });
                                        if applied {
                                            diag::record(2, "mangadex", "Renewed MangaDex OAuth token");
                                            let _ = host_md.set_mangadex_auth(&access, expires_at).await;
                                        }
                                    }
                                    Err(e) => diag::record(1, "mangadex", &e),
                                }
                            }).detach();
                        }
                        // Heal future timestamps after backward NTP/DST clock jumps so jobs never stall.
                        let bk_elapsed = elapsed_since_ms(now, bk_last);
                        if bk_elapsed.is_none() {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.last_auto_backup = now));
                        }
                        let up_elapsed = elapsed_since_ms(now, up_last);
                        if up_elapsed.is_none() {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.last_library_update = now));
                        }
                        let wd_elapsed = elapsed_since_ms(now, wd_last);
                        if wd_elapsed.is_none() {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_last_sync = now));
                        }
                        if bk_h > 0
                            && bk_elapsed.is_some_and(|d| d >= (bk_h as i64) * 3_600_000)
                        {
                            let (snap, dir, keep) = store.read(cx).prepare_auto_backup_snapshot();
                            let store_bg = store.clone();
                            cx.spawn(async move |_, cx| {
                                let res = cx.background_executor().spawn(async move {
                                    let (bytes, _) = snap.build_tachibk()?;
                                    store::Store::write_auto_backup(bytes, dir, keep)
                                }).await;
                                if res.is_ok() {
                                    cx.update(|cx| {
                                        store_bg.update(cx, |s, cx| s.edit_prefs(cx, |p| p.last_auto_backup = now));
                                    });
                                }
                            }).detach();
                        }
                        if up_h > 0 && up_elapsed.is_some_and(|d| d >= (up_h as i64) * 3_600_000) {
                            library.update(cx, |l, cx| l.refresh_scheduled(cx));
                        }
                        if store.read(cx).has_due_track_mutations(now) {
                            store.update(cx, |s, cx| s.flush_track_queue(cx));
                        }
                        if wd_auto
                            && !wd_url.trim().is_empty()
                            && wd_elapsed.is_some_and(|d| d >= 15 * 60_000)
                            && let Some(wd_guard) = webdav::try_acquire_sync()
                        {
                            let store_wd = store.clone();
                            cx.spawn(async move |_, cx| {
                                let _wd_guard = wd_guard;
                                let url_probe = wd_url.clone();
                                let user_probe = wd_user.clone();
                                let pass_probe = wd_pass.clone();
                                let probe = cx
                                    .background_executor()
                                    .spawn(async move { webdav::probe_for_sync(&url_probe, &user_probe, &pass_probe, &wd_etag) })
                                    .await;
                                let cond = match probe {
                                    Err(e) => {
                                        diag::record(1, "webdav", &e);
                                        return;
                                    }
                                    Ok(webdav::SyncProbe::ReadyToUpload(cond)) => cond,
                                    Ok(webdav::SyncProbe::PullRemote(dl)) => {
                                        let merged = cx.update(|cx| {
                                            if store_wd.read(cx).prefs().webdav_url != wd_url {
                                                return Err("WebDAV URL changed mid-sync".to_string());
                                            }
                                            store_wd.update(cx, |s, cx| s.restore(dl.bytes, cx))
                                        });
                                        match merged {
                                            Ok(n) => diag::record(2, "webdav", &format!("Merged remote WebDAV backup ({n} series)")),
                                            Err(e) => {
                                                diag::record(1, "webdav", &e);
                                                return;
                                            }
                                        }
                                        dl.version.upload_condition()
                                    }
                                };
                                let is_json = webdav::is_json_target(&wd_url);
                                let built = cx.update(|cx| {
                                    if store_wd.read(cx).prefs().webdav_url != wd_url {
                                        return None;
                                    }
                                    let s = store_wd.read(cx);
                                    Some(if is_json {
                                        (Some(s.backup_json_snapshot()), None)
                                    } else {
                                        (None, Some(s.backup_snapshot()))
                                    })
                                });
                                let Some((json_snap, tb_snap)) = built else {
                                    return;
                                };
                                let url_up = wd_url.clone();
                                let user_up = wd_user.clone();
                                let pass_up = wd_pass.clone();
                                let res = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let bytes = if let Some(js) = json_snap {
                                            js.build_json()?.0
                                        } else {
                                            tb_snap.unwrap().build_tachibk()?.0
                                        };
                                        webdav::upload_with_meta(&url_up, &user_up, &pass_up, bytes, cond)
                                    })
                                    .await;
                                match res {
                                    Ok(webdav::UploadOutcome::Uploaded { message, version }) => {
                                        diag::record(2, "webdav", &message);
                                        let tok = version.and_then(|v| v.token().map(str::to_owned)).unwrap_or_default();
                                        cx.update(|cx| {
                                            store_wd.update(cx, |s, cx| {
                                                if s.prefs().webdav_url == wd_url {
                                                    s.edit_prefs(cx, |p| {
                                                        p.webdav_last_sync = now;
                                                        p.webdav_last_etag = tok;
                                                    });
                                                }
                                            });
                                        });
                                    }
                                    Ok(webdav::UploadOutcome::PreconditionFailed) => {
                                        // Concurrent remote update: pull & merge once without overwriting.
                                        let url_dl = wd_url.clone();
                                        let user_dl = wd_user.clone();
                                        let pass_dl = wd_pass.clone();
                                        let dl_res = cx
                                            .background_executor()
                                            .spawn(async move { webdav::download_with_meta(&url_dl, &user_dl, &pass_dl) })
                                            .await;
                                        if let Ok(Some(dl)) = dl_res {
                                            let tok = dl.version.token().unwrap_or_default().to_owned();
                                            let merged = cx.update(|cx| {
                                                if store_wd.read(cx).prefs().webdav_url != wd_url {
                                                    return Err("WebDAV URL changed mid-sync".to_string());
                                                }
                                                let n = store_wd.update(cx, |s, cx| s.restore(dl.bytes, cx))?;
                                                store_wd.update(cx, |s, cx| {
                                                    s.edit_prefs(cx, |p| {
                                                        p.webdav_last_sync = now;
                                                        p.webdav_last_etag = tok;
                                                    });
                                                });
                                                Ok(n)
                                            });
                                            match merged {
                                                Ok(n) => diag::record(2, "webdav", &format!("Remote changed during upload; merged {n} series")),
                                                Err(e) => diag::record(1, "webdav", &e),
                                            }
                                        } else {
                                            diag::record(1, "webdav", "Remote changed during upload (HTTP 412); skipped overwrite");
                                        }
                                    }
                                    Err(e) => diag::record(1, "webdav", &e),
                                }
                            }).detach();
                        }
                    });
                    if keep.is_err() {
                        break;
                    }
                }
            }
        });
        let lock_pin = cx.new(|cx| {
            let mut i = input::TextInput::new("Enter App Lock PIN", cx);
            i.set_secret(true);
            i.set_sensitive(true);
            i.icon = false;
            i
        });
        cx.subscribe(&lock_pin, |this: &mut Root, _, ev: &input::InputEvent, cx| {
            if matches!(ev, input::InputEvent::Submit) {
                this.unlock_with_pin(cx);
            }
        }).detach();
        let (start_locked, saved_lock_failures, saved_lock_retry_at) = {
            let s = store.read(cx);
            let p = s.prefs();
            let locked = p.app_lock_enabled && can_lock_app(&p.privacy_pin_hash, p.app_lock_hello);
            let (failures, retry_at_ms) = s.lock_state();
            let retry_at = if retry_at_ms > 0 {
                let now = store::now_ms();
                let rem_ms = retry_at_ms.saturating_sub(now).clamp(0, 300_000) as u64;
                (rem_ms > 0).then(|| std::time::Instant::now() + std::time::Duration::from_millis(rem_ms))
            } else {
                None
            };
            (locked, failures, retry_at)
        };
        if start_locked {
            discord::clear();
            if !design::resolved().lock_show_brand {
                window.set_window_title("Locked");
                app_icon::apply_neutral_to_window(window);
            } else {
                app_icon::apply_to_window(window);
            }
        } else {
            app_icon::apply_to_window(window);
        }
        library.update(cx, |l, cx| l.set_locked(start_locked, cx));
        let hello_auto = start_locked && store.read(cx).prefs().app_lock_hello;
        let saved_panel_width = store.read(cx).prefs().panel_width;
        let initial_lock_err = if start_locked
            && let Some(until) = saved_lock_retry_at
            && let Some(rem) = until.checked_duration_since(std::time::Instant::now())
        {
            let secs = rem.as_secs().max(1);
            format!("Too many wrong attempts. Try again in {secs}s.")
        } else {
            String::new()
        };
        let mut root = Root {
            cache,
            store,
            registry,
            tab,
            browse_sub: BrowseSub::Sources,
            browse_in_source: false,
            downloads_sub: DownloadsSub::Queue,
            browse_tabs: segmented::Segmented::new(&["Sources", "Extensions", "Migrate"], 0),
            downloads_tabs: segmented::Segmented::new(&["Queue", "Offline"], 0),
            library,
            browse,
            sources_view,
            global,
            catalog: None,
            history: None,
            feed: None,
            stats: None,
            saved: None,
            settings: None,
            manga: None,
            migrate: None,
            reader: None,
            menu,
            palette: None,
            shortcuts_open: false,
            shortcuts_scroll: gpui::ScrollHandle::new(),
            check: None,
            check_sub: None,
            ext_check: None,
            ext_settings: None,
            banner,
            closing: None,
            panel_moves: 0,
            panel_expanded: false,
            panel_width: saved_panel_width,
            panel_drag: None,
            panel_last_w: 0.,
            panel_anim_start: None,
            sidebar_moves: 0,
            pin_menu: None,
            side_moves: Default::default(),
            side_scroll: Default::default(),
            side_short: false,
            icons: Default::default(),
            palette_covers: Default::default(),
            locked: start_locked,
            last_activity: std::time::Instant::now(),
            lock_pin,
            lock_scroll: gpui::ScrollHandle::new(),
            lock_err: initial_lock_err,
            lock_busy: false,
            lock_hello_waiting: false,
            lock_show_pin_a: false,
            lock_failures: saved_lock_failures,
            lock_retry_at: saved_lock_retry_at,
            lock_backoff_task: None,
            pending_lock_focus: start_locked,
            stealth_chrome_applied: Some(start_locked && !design::resolved().lock_show_brand),
            legacy_data_notice: LEGACY_FALLBACK_NOTE.get().cloned(),
            toasts: std::collections::VecDeque::new(),
            toast_seq: 0,
            clearing_cookies: false,
            host_handle,
            data_dir,
            root_hwnd: security::window_hwnd(window),
            _scheduler_task: scheduler_task,
            lock_timer_task: None,
            lock_timer_on: false,
            focus,
            _subs: subs,
        };
        root.sync_lock_timer(cx);
        if start_locked && saved_lock_retry_at.is_some() {
            root.start_lock_backoff_ticker(cx);
        }
        if hello_auto {
            let launch_hwnd = security::window_hwnd(window);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.locked {
                        this.unlock_with_hello(launch_hwnd, cx);
                    }
                });
            })
            .detach();
        }
        // Start the same way tabs switch, so each screen's events are heard
        root.show(tab, window, cx);
        root
    }

}


static LEGACY_FALLBACK_NOTE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(super) fn resolve_data_dir(new_dir: PathBuf, legacy_dir: PathBuf) -> PathBuf {
    if !new_dir.exists() && legacy_dir.exists() {
        match crate::fs_util::rename_retry(&legacy_dir, &new_dir) {
            Ok(()) => return new_dir,
            Err(e) => {
                let msg = format!(
                    "Could not migrate {} to {} ({e}); using legacy folder for now.",
                    legacy_dir.display(),
                    new_dir.display()
                );
                diag::record(1, "data", &msg);
                let _ = LEGACY_FALLBACK_NOTE.set(msg);
                return legacy_dir;
            }
        }
    }
    new_dir
}

#[cfg(windows)]
fn windows_roaming_appdata() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.as_ptr().cast()));
        path.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

fn data_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("KUROYOMI_DATA").or_else(|| std::env::var_os("NANO_DATA")) {
        return Ok(dir.into());
    }
    if let Some(dir) = portable::data() {
        return Ok(dir);
    }
    // Separate from upstream NanoYomi so running both never shares or modifies the other's library.
    let (new_dir, legacy_dir) = if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or("HOME environment variable is not set.")?;
        (home.join("Library/Application Support/KuroYomi"), home.join("Library/Application Support/NanoYomiPlus"))
    } else if cfg!(windows) {
        #[cfg(windows)]
        let appdata = windows_roaming_appdata().or_else(|| std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(PathBuf::from));
        #[cfg(not(windows))]
        let appdata: Option<PathBuf> = None;
        let appdata = appdata.ok_or("Could not locate the Windows Roaming AppData folder.")?;
        (appdata.join("KuroYomi"), appdata.join("NanoYomiPlus"))
    } else {
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or("HOME environment variable is not set.")?;
        (home.join(".local/share/kuroyomi"), home.join(".local/share/nanoyomi-plus"))
    };
    Ok(resolve_data_dir(new_dir, legacy_dir))
}

#[cfg(target_os = "linux")]
fn webkit_flags() {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var("GDK_BACKEND").map_or(true, |b| !b.starts_with("x11"));
    if !wayland {
        return;
    }
    for key in ["WEBKIT_DISABLE_COMPOSITING_MODE", "WEBKIT_DISABLE_DMABUF_RENDERER"] {
        if std::env::var_os(key).is_none() {
            unsafe { std::env::set_var(key, "1") };
        }
    }
}

fn ask_to_update() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        load_fonts(cx);
        cx.bind_keys([gpui::KeyBinding::new(if cfg!(target_os = "macos") { "cmd-q" } else { "ctrl-q" }, Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let (titlebar, decorations) = titlebar::options();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(520.), px(300.)), cx))),
                titlebar: Some(titlebar),
                window_decorations: decorations,
                app_id: Some("io.github.rahulpxl6.kuroyomi".into()),
                ..Default::default()
            },
            |_, cx| cx.new(|_| update::TooOld),
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                tracing::error!(target: "app", "open window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

pub(crate) fn run() {
    diag::install_panic_hook();
    #[cfg(target_os = "linux")]
    webkit_flags();
    portable::check();
    let data_dir = match data_dir() {
        Ok(d) => d,
        Err(msg) => {
            diag::show_error_dialog("KuroYomi startup failed", &msg);
            return;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        diag::show_error_dialog("KuroYomi startup failed", &format!("Could not create data directory {}:\n{e}", data_dir.display()));
        return;
    }
    diag::init_logging(&data_dir.join("logs"));
    // Before anything here is opened or written.
    if Store::too_new(&data_dir.join("library.json")) {
        return ask_to_update();
    }
    cache_db::open(&data_dir.join("cache.db"));
    // Register JPEG XL decoder hook before cover compaction spawns so legacy JXL covers decode cleanly.
    jxl_oxide::integration::register_image_decoding_hook();
    covers::set_cache_dir(data_dir.join("covers"));
    covers::spawn_legacy_compaction();
    page_cache::set_dir(data_dir.join("pages"));
    downloads::set_dir(data_dir.join("downloads"));
    fonts::set_dir(data_dir.join("fonts"));
    let first = Store::load(data_dir.join("library.json"));
    if let Err(e) = theme::set_custom_themes(&first.prefs().custom_themes_json) {
        tracing::warn!(target: "theme", "{e}");
    }
    theme::set_pure_black(first.prefs().pure_black);
    theme::apply(&first.prefs().theme, &first.prefs().accent);
    fonts::choose(&first.prefs().fonts);
    let heap_mb = first
        .prefs()
        .host_heap_mb
        .unwrap_or_else(host::auto_heap_mb)
        .max(host::MIN_HEAP_MB);
    let _ = host::LAUNCH_HEAP_MB.set(heap_mb);
    let host = match Host::spawn(&host::host_bin(), &data_dir.join("host"), heap_mb) {
        Ok(h) => h,
        Err(e) => {
            let msg = format!("Could not start extension host {}:\n{e}", host::host_bin().display());
            tracing::error!(target: "host", "{msg}");
            diag::show_error_dialog("KuroYomi startup failed", &msg);
            return;
        }
    };

    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        load_fonts(cx);
        fonts::load(cx);
        downloads::init(cx);
        webviews::set_data_dir(data_dir.join("webview"));
        webviews::start(cx, host.clone());
        #[cfg(target_os = "macos")]
        macro_rules! shortcut {
            ($k:literal) => {
                concat!("cmd-", $k)
            };
        }
        #[cfg(not(target_os = "macos"))]
        macro_rules! shortcut {
            ($k:literal) => {
                concat!("ctrl-", $k)
            };
        }
        cx.bind_keys([
            gpui::KeyBinding::new(shortcut!("1"), ShowLibrary, None),
            gpui::KeyBinding::new(shortcut!("2"), ShowUpdates, None),
            gpui::KeyBinding::new(shortcut!("3"), ShowHistory, None),
            gpui::KeyBinding::new(shortcut!("4"), ShowSaved, None),
            gpui::KeyBinding::new(shortcut!("5"), ShowBrowse, None),
            gpui::KeyBinding::new(shortcut!("6"), ShowDownloads, None),
            gpui::KeyBinding::new(shortcut!("7"), ShowExtensions, None),
            gpui::KeyBinding::new(shortcut!("8"), ShowStats, None),
            gpui::KeyBinding::new(shortcut!("9"), ShowFeed, None),
            gpui::KeyBinding::new(shortcut!("shift-f"), ShowGlobalSearch, None),
            gpui::KeyBinding::new(shortcut!("/"), ShowShortcuts, None),
            gpui::KeyBinding::new(shortcut!(","), ShowSettings, None),
            gpui::KeyBinding::new(shortcut!("k"), Search, None),
            gpui::KeyBinding::new(shortcut!("\\"), ToggleSidebar, None),
            gpui::KeyBinding::new(shortcut!("="), ZoomIn, None),
            gpui::KeyBinding::new(shortcut!("+"), ZoomIn, None),
            gpui::KeyBinding::new(shortcut!("-"), ZoomOut, None),
            gpui::KeyBinding::new(shortcut!("0"), ZoomReset, None),
            gpui::KeyBinding::new(shortcut!("alt-l"), LockApp, None),
            gpui::KeyBinding::new(shortcut!("q"), Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        let quit_host = host.clone();
        cx.on_app_quit(move |cx| {
            static SHUTDOWN_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SHUTDOWN_DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let roots: Vec<_> = cx.windows().into_iter().filter_map(|w| w.downcast::<Root>()).collect();
                for root in roots {
                    let _ = root.update(cx, |this, _, cx| this.flush_on_quit(cx));
                }
                webviews::shutdown(cx);
                // In case Root wasn't open yet, still drain any background threads.
                covers::shutdown();
                local::release_cached_archives(None);
                store::drain_bg();
                page_cache::flush();
                cache_db::checkpoint_and_close();
                page_cache::clear_incognito();
                discord::clear();
                discord::flush();
                quit_host.shutdown();
            }
            async {}
        })
        .detach();
        cx.set_menus(vec![gpui::Menu { name: ui::APP_NAME.into(), items: vec![gpui::MenuItem::action(format!("Quit {}", ui::APP_NAME), Quit)], disabled: false }]);
        cx.on_window_closed(|cx, _| {
            // The hidden WebView window shouldn't keep the app open.
            if cx.windows().iter().all(|w| webviews::is_webview_window(cx, w.window_id())) {
                cx.quit();
            }
        })
        .detach();

        // NANO_CHALLENGE_TEST=<url> opens the challenge window for a manual check (debug builds only).
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("NANO_CHALLENGE_TEST") {
            let host = host.clone();
            cx.spawn(async move |cx| {
                let ua = challenge::browser_user_agent(String::new());
                let solved = cx.update(|cx| challenge::solve(cx, host, url, ua)).await;
                tracing::info!(target: "challenge", "challenge solved: {solved:?}");
            })
            .detach();
        }

        let bounds = Bounds::centered(None, size(px(1280.), px(860.)), cx);
        let (titlebar, decorations) = titlebar::options();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(titlebar),
                window_decorations: decorations,
                // Linux finds KuroYomi's name and icon by this.
                app_id: Some("io.github.rahulpxl6.kuroyomi".into()),
                ..Default::default()
            },
            |window, cx| {
                let root = cx.new(|cx| Root::new(host, data_dir, first, window, cx));
                let weak_root = root.downgrade();
                window.on_window_should_close(cx, move |_window, cx| {
                    // Flush reader session + store before GPUI removes Root from cx.windows().
                    let _ = weak_root.update(cx, |this, cx| this.flush_on_quit(cx));
                    true
                });
                root
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                tracing::error!(target: "app", "open window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

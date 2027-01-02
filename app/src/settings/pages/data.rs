use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 8: Data & storage
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_data(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let usage = self.disk_usage.clone();
        let data_dir = self.store.read(cx).dir();
        let size_note = |bytes: Option<u64>| match bytes {
            Some(b) => format!(" Currently using {}.", crate::downloads::format_bytes(b).replace(' ', "\u{00A0}")),
            None if self.disk_loading => " Calculating size…".into(),
            None => String::new(),
        };
        let total_used = usage.as_ref().map(storage::StorageSnapshot::total_bytes).unwrap_or(0);
        let usage_bar = {
            // 7 genuinely distinct hues across both dark & light themes (`D5 #13 Var A`).
            let (c_dl, c_cov, c_pg, c_lib, c_cache, c_wv, c_aot) = if theme::is_light() {
                (0x7C3AED, 0x0284C7, 0x059669, 0xD97706, 0xE11D48, 0x4F46E5, 0x64748B)
            } else {
                (0x8B5CF6, 0x38BDF8, 0x10B981, 0xF59E0B, 0xF43F5E, 0x6366F1, 0x94A3B8)
            };
            let segments: [(storage::StorageBucket, u32, &'static str); 7] = [
                (storage::StorageBucket::Downloads, c_dl, "downloads/"),
                (storage::StorageBucket::Covers, c_cov, "covers/"),
                (storage::StorageBucket::Pages, c_pg, "pages/"),
                (storage::StorageBucket::LibraryDb, c_lib, "library.db"),
                (storage::StorageBucket::CacheDb, c_cache, "cache.db"),
                (storage::StorageBucket::WebView, c_wv, "webview/"),
                (storage::StorageBucket::HostAot, c_aot, "host/host-cache/*.aot"),
            ];
            let r_ds = crate::design::resolved();
            let bar = if total_used == 0 {
                div().w_full().h(u(8.)).rounded(u(r_ds.radii.badge)).bg(rgb(theme::hover()))
            } else {
                let raw_bytes: Vec<u64> = segments
                    .iter()
                    .map(|&(bucket, _, _)| usage.as_ref().map(|s| s.bucket_bytes(bucket)).unwrap_or(0))
                    .collect();
                let fracs = storage::segment_fractions(&raw_bytes, 0.015);
                div()
                    .w_full()
                    .h(u(8.))
                    .rounded(u(r_ds.radii.badge))
                    .bg(rgb(theme::hover()))
                    .overflow_hidden()
                    .flex()
                    .gap(u(2.))
                    .children(
                        segments
                            .into_iter()
                            .zip(fracs)
                            .filter(|&(_, frac)| frac > 0.0)
                            .map(|((_, color, _), frac)| div().h_full().w(gpui::relative(frac)).bg(rgb(color))),
                    )
            };
            let armed_bucket = self.confirm_bucket;
            let bucket_row = |id_prefix: &'static str,
                              color: u32,
                              name: &'static str,
                              detail: String,
                              bytes: Option<u64>,
                              open_dir: Option<std::path::PathBuf>,
                              action: gpui::AnyElement| {
                let sz_txt = bytes
                    .map(crate::downloads::format_bytes)
                    .unwrap_or_else(|| if self.disk_loading { "…".into() } else { "—".into() });
                div()
                    .w_full()
                    .py(u(8.))
                    .px(u(10.))
                    .rounded(u(r_ds.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(200.))
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_none().size(u(8.)).rounded(u(r_ds.radii.badge.min(2.))).bg(rgb(color)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(u(1.))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("{id_prefix}-name")))
                                            .font_family(fonts::mono())
                                            .text_size(u(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(theme::text()))
                                            .truncate()
                                            .tooltip({
                                                let name_tip: SharedString = name.into();
                                                move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into()
                                            })
                                            .child(name),
                                    )
                                    .child({
                                        let detail_tip: SharedString = detail.clone().into();
                                        div()
                                            .id(SharedString::from(format!("{id_prefix}-detail")))
                                            .text_size(u(11.5))
                                            .text_color(rgb(theme::muted()))
                                            .truncate()
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(detail_tip.clone())).into())
                                            .child(detail)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                div()
                                    .font_family(fonts::mono())
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::body()))
                                    .child(sz_txt),
                            )
                            .when_some(open_dir, |d, path| {
                                let tip: SharedString = format!("Open {}", path.display()).into();
                                d.child(
                                    ui::action_button_compact(
                                        SharedString::from(format!("{id_prefix}-open")),
                                        "Open",
                                        ButtonTone::Secondary,
                                    )
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                    .on_click(move |_, _, _| crate::open_folder(&path)),
                                )
                            })
                            .child(action),
                    )
            };

            let clear_busy = self.storage_clear_task.is_some() || self.clearing_cookies;
            let covers_clearing = self.clearing_bucket == Some(storage::StorageBucket::Covers);
            let covers_btn = ui::action_button_compact(
                "diag-covers-clear",
                if covers_clearing {
                    "Clearing…"
                } else if self.covers_cleared {
                    "Cleared"
                } else {
                    "Clear"
                },
                ButtonTone::Secondary,
            )
            .when(clear_busy, |b| b.opacity(0.55))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    return;
                }
                this.clear_covers(Some("Cleared cached covers."), cx);
            }))
            .into_any_element();

            let pages_clearing = self.clearing_bucket == Some(storage::StorageBucket::Pages);
            let pages_btn = ui::action_button_compact(
                "diag-pages-clear",
                if pages_clearing {
                    "Clearing…"
                } else if self.pages_cleared {
                    "Cleared"
                } else {
                    "Clear"
                },
                ButtonTone::Secondary,
            )
            .when(clear_busy, |b| b.opacity(0.55))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    return;
                }
                this.clear_pages(Some("Cleared cached reader pages."), cx);
            }))
            .into_any_element();

            let dl_armed = armed_bucket == Some(storage::StorageBucket::Downloads);
            let dl_clearing = self.clearing_bucket == Some(storage::StorageBucket::Downloads);
            let downloads_btn = ui::action_button_compact(
                "diag-downloads-clear",
                if dl_clearing {
                    "Clearing…"
                } else if dl_armed {
                    "Confirm clear?"
                } else {
                    "Clear all"
                },
                if dl_armed && !dl_clearing { ButtonTone::DangerSolid } else { ButtonTone::Danger },
            )
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Remove downloaded chapter folders/CBZs inside downloads folder (2-click confirm)".into())).into())
            .on_click(cx.listener(|this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    this.disk_note = "Wait for the active storage cleanup to finish.".into();
                    return cx.notify();
                }
                let (active_dl, _) = crate::downloads::get(cx).read(cx).counts();
                if active_dl > 0 {
                    this.confirm_bucket = None;
                    this.confirm_task = None;
                    this.disk_note = format!("Cancel or finish {active_dl} active/queued download(s) before clearing downloads/.");
                    return cx.notify();
                }
                if this.confirm_bucket != Some(storage::StorageBucket::Downloads) {
                    this.clear_confirms();
                    this.confirm_bucket = Some(storage::StorageBucket::Downloads);
                    this.arm_confirm_timer(cx);
                    this.disk_note = "Confirm clear downloads? Deletes all downloaded series folders inside your downloads directory.".into();
                    return cx.notify();
                }
                this.confirm_bucket = None;
                this.confirm_task = None;
                this.clearing_bucket = Some(storage::StorageBucket::Downloads);
                this.disk_note = "Removing downloaded chapters…".into();
                this.invalidate_storage();
                this.storage_clear_task = Some(cx.spawn(async move |this, cx| {
                    let (removed, failed) = cx
                        .background_executor()
                        .spawn(async move { crate::downloads::clear_all() })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.storage_clear_task = None;
                        this.clearing_bucket = None;
                        this.disk_note = if failed > 0 {
                            format!("Removed {removed} downloaded series; {failed} could not be removed (in use).")
                        } else {
                            format!("Removed {removed} downloaded series and unpacked scratch files.")
                        };
                        this.invalidate_storage();
                        cx.notify();
                    });
                }));
                cx.notify();
            }))
            .into_any_element();

            let cache_armed = armed_bucket == Some(storage::StorageBucket::CacheDb);
            let cache_clearing = self.clearing_bucket == Some(storage::StorageBucket::CacheDb);
            let cache_btn = ui::action_button_compact(
                "diag-cachedb-clear",
                if cache_clearing {
                    "Clearing…"
                } else if cache_armed {
                    "Confirm clear?"
                } else {
                    "Clear index"
                },
                if cache_armed && !cache_clearing { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
            )
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Clears cached extension repo indexes & recommendations and compacts cache.db; cover/page disk tracking stays intact.".into())).into())
            .on_click(cx.listener(|this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    this.disk_note = "Wait for the active storage cleanup to finish.".into();
                    return cx.notify();
                }
                if this.confirm_bucket != Some(storage::StorageBucket::CacheDb) {
                    this.clear_confirms();
                    this.confirm_bucket = Some(storage::StorageBucket::CacheDb);
                    this.arm_confirm_timer(cx);
                    this.disk_note = "Confirm clear index? Clears cached repo indexes and AniList recommendations from cache.db.".into();
                    return cx.notify();
                }
                this.confirm_bucket = None;
                this.confirm_task = None;
                this.clearing_bucket = Some(storage::StorageBucket::CacheDb);
                this.disk_note = "Clearing cache.db indexes…".into();
                this.invalidate_storage();
                this.storage_clear_task = Some(cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { crate::cache_db::clear_index_caches() })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.storage_clear_task = None;
                        this.clearing_bucket = None;
                        this.disk_note = match res {
                            Ok((repos, recs)) => format!("Cleared {repos} repo index row(s) and {recs} recommendation row(s); compacted cache.db."),
                            Err(e) => e,
                        };
                        this.invalidate_storage();
                        cx.notify();
                    });
                }));
                cx.notify();
            }))
            .into_any_element();

            let wv_armed = armed_bucket == Some(storage::StorageBucket::WebView);
            let clearing_cookies = self.clearing_cookies;
            let webview_btn = ui::action_button_compact(
                "diag-webview-clear",
                if clearing_cookies {
                    "Clearing…"
                } else if wv_armed {
                    "Confirm clear?"
                } else {
                    "Clear"
                },
                if wv_armed && !clearing_cookies { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
            )
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Clears WebView2 profile data and host cookies (2-click confirm)".into())).into())
            .on_click(cx.listener(|this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    this.disk_note = "Wait for the active storage cleanup to finish.".into();
                    return cx.notify();
                }
                if this.confirm_bucket != Some(storage::StorageBucket::WebView) {
                    this.clear_confirms();
                    this.confirm_bucket = Some(storage::StorageBucket::WebView);
                    this.arm_confirm_timer(cx);
                    this.disk_note = "Confirm clear WebView2 data? Removes browsing data and host cookies.".into();
                    return cx.notify();
                }
                this.confirm_bucket = None;
                this.confirm_task = None;
                this.clearing_cookies = true;
                this.disk_note = "Clearing WebView2 data & host cookies…".into();
                this.cookie_note = "Clearing cookies & WebView data…".into();
                this.invalidate_storage();
                cx.emit(SettingsEvent::ClearHostCookies);
                cx.notify();
            }))
            .into_any_element();

            let aot_armed = armed_bucket == Some(storage::StorageBucket::HostAot);
            let aot_clearing = self.clearing_bucket == Some(storage::StorageBucket::HostAot);
            let aot_data_dir = data_dir.clone();
            let aot_btn = ui::action_button_compact(
                "diag-aot-clear",
                if aot_clearing {
                    "Clearing…"
                } else if aot_armed {
                    "Confirm clear?"
                } else {
                    "Clear"
                },
                if aot_armed && !aot_clearing { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
            )
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Removes cached startup files (rebuilt automatically on next launch)".into())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.storage_clear_task.is_some() || this.clearing_cookies {
                    this.disk_note = "Wait for the active storage cleanup to finish.".into();
                    return cx.notify();
                }
                if this.confirm_bucket != Some(storage::StorageBucket::HostAot) {
                    this.clear_confirms();
                    this.confirm_bucket = Some(storage::StorageBucket::HostAot);
                    this.arm_confirm_timer(cx);
                    this.disk_note = "Confirm clear startup cache? Rebuilt automatically next launch.".into();
                    return cx.notify();
                }
                this.confirm_bucket = None;
                this.confirm_task = None;
                this.clearing_bucket = Some(storage::StorageBucket::HostAot);
                let dir_bg = aot_data_dir.clone();
                this.disk_note = "Removing startup cache files…".into();
                this.invalidate_storage();
                this.storage_clear_task = Some(cx.spawn(async move |this, cx| {
                    let (removed, locked) = cx
                        .background_executor()
                        .spawn(async move { storage::clear_host_aot(&dir_bg) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.storage_clear_task = None;
                        this.clearing_bucket = None;
                        this.disk_note = if locked > 0 {
                            format!("Removed {removed} startup cache {}; {locked} in use by the active extension host — restart to finish clearing.", if removed == 1 { "file" } else { "files" })
                        } else {
                            format!("Removed {removed} startup cache {}.", if removed == 1 { "file" } else { "files" })
                        };
                        this.invalidate_storage();
                        cx.notify();
                    });
                }));
                cx.notify();
            }))
            .into_any_element();

            let lib_note = usage
                .as_ref()
                .map(|u| format!("Primary library DB · {} · read-only", storage::format_db_note(u.library_db)))
                .unwrap_or_else(|| "Primary library DB · read-only".into());
            let cache_note = usage
                .as_ref()
                .map(|u| format!("Rebuildable download and image indexes · {}", storage::format_db_note(u.cache_db)))
                .unwrap_or_else(|| "Rebuildable download and image indexes".into());
            let aot_note = usage
                .as_ref()
                .map(|u| format!("{} startup cache {} (rebuilt automatically)", u.host_aot.archives, if u.host_aot.archives == 1 { "file" } else { "files" }))
                .unwrap_or_else(|| "Extension host startup caches".into());

            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .child(label(
                            "Storage diagnostics",
                            if usage.is_some() {
                                format!("Total across 7 buckets: {}", crate::downloads::format_bytes(total_used))
                            } else {
                                "Calculating sizes across all 7 buckets…".into()
                            },
                        ))
                        .child(ui::action_button_compact("disk-refresh", if self.storage_clear_task.is_some() || self.clearing_cookies { "Busy…" } else if self.disk_loading { "Scanning…" } else { "Refresh" }, ButtonTone::Secondary)
                            .when(self.storage_clear_task.is_some() || self.clearing_cookies || self.disk_loading, |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.storage_clear_task.is_some() || this.clearing_cookies || this.disk_loading {
                                    return;
                                }
                                let d = crate::downloads::dir().map(|p| p.display().to_string()).unwrap_or_default();
                                this.refresh_disk_usage(d, cx);
                            }))),
                )
                .child(bar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(bucket_row("diag-covers", c_cov, "covers/", "Thumbnail & full cover artwork cache".into(), usage.as_ref().map(|u| u.covers_bytes), crate::covers::cache_dir().map(std::path::Path::to_path_buf), covers_btn))
                        .child(bucket_row("diag-pages", c_pg, "pages/", "Cached reader pages (capped below)".into(), usage.as_ref().map(|u| u.pages_bytes), crate::page_cache::dir().map(std::path::Path::to_path_buf), pages_btn))
                        .child(bucket_row("diag-dl", c_dl, "downloads/", "Offline downloaded chapters & CBZs".into(), usage.as_ref().map(|u| u.downloads_bytes), crate::downloads::dir(), downloads_btn))
                        .child(bucket_row("diag-libdb", c_lib, "library.db", lib_note, usage.as_ref().map(|u| u.library_db.total()), Some(data_dir.clone()), div().id("diag-libdb-prot").tooltip(|_, cx| cx.new(|_| crate::Tip("Read-only in Storage Diagnostics to protect your library database.".into())).into()).child(ui::status_pill("Protected", ui::StatusTone::Info)).into_any_element()))
                        .child(bucket_row("diag-cachedb", c_cache, "cache.db", cache_note, usage.as_ref().map(|u| u.cache_db.total()), Some(data_dir.clone()), cache_btn))
                        .child({
                            let wv = data_dir.join("webview");
                            let eb = data_dir.join("EBWebView");
                            let (wv_label, wv_dir) = if wv.exists() && eb.exists() {
                                ("webview/ (and EBWebView/)", Some(wv))
                            } else if wv.exists() {
                                ("webview/", Some(wv))
                            } else if eb.exists() {
                                ("EBWebView/", Some(eb))
                            } else {
                                ("webview/", None)
                            };
                            bucket_row("diag-wv", c_wv, wv_label, "WebView2 profile cache & cookies".into(), usage.as_ref().map(|u| u.webview_bytes), wv_dir, webview_btn)
                        })
                        .child(bucket_row("diag-aot", c_aot, "host/host-cache/*.aot", aot_note, usage.as_ref().map(|u| u.host_aot.bytes), Some(storage::host_aot_dir(&data_dir)).filter(|p| p.exists()), aot_btn)),
                )
                .when(!self.disk_note.is_empty(), |d| d.child(note_line(&self.disk_note)))
        };
        let storage = row(
            "Cover cache",
            format!("Covers are kept for a week to avoid re-fetching.{}", size_note(usage.as_ref().map(|u| u.covers_bytes))),
            div().child(
                ui::action_button_compact("cover-cache-diag", "Diagnostics ↑", ButtonTone::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pending_scroll.set(Some((schema::ids::DATA_STORAGE_DIAG, 0)));
                        cx.notify();
                    })),
            ),
        );
        let cap = self.store.read(cx).page_cache_mb();
        let pages = row(
            "Page cache",
            format!("Read pages stay on disk up to the limit.{}", size_note(usage.as_ref().map(|u| u.pages_bytes))),
            choice_group(
                crate::page_cache::CAPS_MB
                    .into_iter()
                    .map(|mb| {
                        let lbl = if mb >= 1024 { format!("{} GB", mb / 1024) } else { format!("{mb} MB") };
                        let store = self.store.clone();
                        choice_item(("page-cap", mb as usize), lbl, mb == cap)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.set_page_cache_mb(mb, cx)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );

        let backup_busy = self.backup_task.is_some()
            || self.restore_undo_task.is_some()
            || self.webdav_task.is_some()
            || self.gdrive_task.is_some();
        let backup = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(12.))
            .when(show_settings_row_tiles(&crate::design::resolved()), |d| d.child(tile("icons/archive.svg", 16.)))
            .child(
                label("Manual backup", "Mihon .tachibk or versioned KuroYomi JSON (excludes secrets). Import auto-detects both and saves a safety copy first.")
                    .when(!self.backup_note.is_empty(), |d| d.child(note_line(&self.backup_note))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .child(
                        ui::action_button_compact("backup-export", if self.backup_task.is_some() { "Busy…" } else { "Export .tachibk" }, ButtonTone::Secondary)
                            .when(self.backup_task.is_some() || self.restore_undo_task.is_some(), |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| this.export_backup(cx))),
                    )
                    .child(
                        ui::action_button_compact("backup-export-json", if self.backup_task.is_some() { "Busy…" } else { "Export JSON" }, ButtonTone::Secondary)
                            .when(self.backup_task.is_some() || self.restore_undo_task.is_some(), |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| this.export_backup_json(cx))),
                    )
                    .child(
                        ui::action_button_compact("backup-import", if backup_busy { "Busy…" } else { "Import" }, ButtonTone::Primary)
                            .when(backup_busy, |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| this.import_backup(cx))),
                    )
                    .when(self.pre_restore_backup.as_ref().is_some_and(|(_, origin)| *origin == RestoreOrigin::Local), |d| {
                        d.child(
                            ui::action_button_compact("backup-restore-undo", if backup_busy { "Busy…" } else { "Undo restore" }, ButtonTone::Secondary)
                                .when(backup_busy, |b| b.opacity(0.55))
                                .on_click(cx.listener(|this, _, _, cx| this.undo_last_restore(cx))),
                        )
                    }),
            );

        let (bk_h, bk_keep, bk_last, bk_custom) = (
            prefs.auto_backup_hours,
            if prefs.auto_backup_count == 0 { 5 } else { prefs.auto_backup_count },
            prefs.last_auto_backup,
            !prefs.auto_backup_dir.is_empty(),
        );
        let bk_dir = self.store.read(cx).backup_dir();
        let auto_backup_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(row(
                "Automatic backups",
                if bk_last > 0 { format!("Last automatic backup: {}.", crate::store::ago(bk_last, crate::store::now_ms())) } else { format!("Save timestamped .tachibk backups automatically while {} runs.", ui::APP_NAME) },
                choice_group(
                    [(0u32, "Off"), (24, "Daily"), (168, "Weekly")]
                        .into_iter()
                        .map(|(h, lbl)| {
                            let store = self.store.clone();
                            choice_item(("abk-h", h as usize), lbl, bk_h == h)
                                .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_hours = h)))
                                .into_any_element()
                        })
                        .collect(),
                ),
            ))
            .child(row(
                "Backups to keep",
                "Oldest automatic backups are pruned automatically.",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(choice_group(
                        [3u32, 5, 10]
                            .into_iter()
                            .map(|n| {
                                let store = self.store.clone();
                                choice_item(("abk-k", n as usize), n.to_string(), bk_keep == n)
                                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_count = n)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .child({
                        let abk_busy = self.abk_task.is_some();
                        ui::action_button_compact("abk-now", if abk_busy { "Saving…" } else { "Backup now" }, ButtonTone::Primary)
                            .when(abk_busy, |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.abk_task.is_some() {
                                    return;
                                }
                                let (snap, dir, keep) = this.store.read(cx).prepare_auto_backup_snapshot();
                                this.auto_backup_note = "Saving backup…".into();
                                cx.notify();
                                this.abk_task = Some(cx.spawn(async move |this, cx| {
                                    let res = cx.background_executor().spawn(async move {
                                        let (bytes, _) = snap.build_tachibk()?;
                                        crate::store::Store::write_auto_backup(bytes, dir, keep)
                                    }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.abk_task = None;
                                        match res {
                                            Ok(p) => {
                                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |pr| pr.last_auto_backup = crate::store::now_ms()));
                                                this.auto_backup_note = format!("Saved {}", p.display());
                                            }
                                            Err(e) => this.auto_backup_note = e,
                                        }
                                        cx.notify();
                                    });
                                }));
                            }))
                    }),
            ))
            .child(row(
                "Backup folder",
                bk_dir.display().to_string(),
                div()
                    .flex()
                    .gap(u(6.))
                    .child(
                        ui::action_button_compact("abk-open", "Open", ButtonTone::Secondary)
                            .tooltip({
                                let tip: SharedString = format!("Open {}", bk_dir.display()).into();
                                move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                            })
                            .on_click(move |_, _, _| crate::open_folder(&bk_dir)),
                    )
                    .child(ui::action_button_compact("abk-dir", "Change", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.pick_backup_dir(cx))))
                    .children(bk_custom.then(|| {
                        let store = self.store.clone();
                        ui::action_button_compact("abk-reset", "Default", ButtonTone::Secondary).on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_dir.clear())))
                    })),
            ))
            .when(!self.auto_backup_note.is_empty(), |d| d.child(note_line(&self.auto_backup_note)));

        let webdav_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("WebDAV backup", "Upload or restore your .tachibk or .json backup to Nextcloud, OwnCloud, or any WebDAV folder."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(8.))
                    .child(div().w(u(300.)).max_w_full().child(self.webdav_url.clone()))
                    .child(div().w(u(175.)).max_w_full().child(self.webdav_user.clone()))
                    .child(div().w(u(175.)).max_w_full().child(self.webdav_pass.clone()))
                    .child({
                        let wd_hidden = self.webdav_pass.read(cx).secret;
                        ui::icon_button(
                            "wd-pass-eye",
                            if wd_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                            ButtonTone::Secondary,
                            ui::ControlState::Normal,
                        )
                        .size(u(ui::CTRL_H))
                        .tooltip(move |_, cx| {
                            cx.new(|_| crate::Tip(if wd_hidden { "Show password" } else { "Hide password" }.into())).into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.webdav_pass.update(cx, |i, cx| {
                                i.set_secret(!i.secret);
                                cx.notify();
                            });
                            cx.notify();
                        }))
                    }),
            )
            .when(insecure_http_url(&self.webdav_url.read(cx).text), |d| {
                d.child(self.insecure_http_banner(
                    "wd-allow-http",
                    "Warning: plain http:// sends Basic Auth credentials unencrypted outside localhost (blocked until opted in).",
                    prefs.allow_insecure_http,
                    cx,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(ui::action_button_compact("wd-upload", if backup_busy { "Busy…" } else { "Upload backup" }, ButtonTone::Primary).when(backup_busy, |b| b.opacity(0.55)).on_click(cx.listener(|this, _, _, cx| {
                        if this.backup_task.is_some() || this.webdav_task.is_some() || this.gdrive_task.is_some() || this.restore_undo_task.is_some() {
                            return;
                        }
                        this.flush_pending_inputs(cx);
                        let Some(wd_guard) = crate::webdav::try_acquire_sync() else {
                            this.webdav_note = "WebDAV sync already in progress.".into();
                            cx.notify();
                            return;
                        };
                        let p = this.store.read(cx).prefs().clone();
                        let is_json = crate::webdav::is_json_target(&p.webdav_url);
                        let (json_snap, tb_snap) = if is_json {
                            (Some(this.store.read(cx).backup_json_snapshot()), None)
                        } else {
                            (None, Some(this.store.read(cx).backup_snapshot()))
                        };
                        let url_sent = p.webdav_url.clone();
                        this.webdav_note = "Uploading…".into();
                        cx.notify();
                        this.webdav_task = Some(cx.spawn(async move |this, cx| {
                            let _wd_guard = wd_guard;
                            let res = cx.background_executor().spawn(async move {
                                let bytes = if let Some(js) = json_snap {
                                    js.build_json()?.0
                                } else {
                                    tb_snap.unwrap().build_tachibk()?.0
                                };
                                crate::webdav::upload_with_meta(
                                    &p.webdav_url,
                                    &p.webdav_user,
                                    &p.webdav_pass,
                                    bytes,
                                    crate::webdav::UploadCondition::Unconditional,
                                )
                            }).await;
                            let _ = this.update(cx, |this, cx| {
                                this.webdav_task = None;
                                match res {
                                    Ok(crate::webdav::UploadOutcome::Uploaded { message, version }) => {
                                        let now = crate::store::now_ms();
                                        let tok = version.and_then(|v| v.token().map(str::to_owned)).unwrap_or_default();
                                        this.store.update(cx, |s, cx| {
                                            if s.prefs().webdav_url == url_sent {
                                                s.edit_prefs(cx, |p| {
                                                    p.webdav_last_sync = now;
                                                    p.webdav_last_etag = tok;
                                                });
                                            }
                                        });
                                        this.webdav_note = message;
                                    }
                                    Ok(crate::webdav::UploadOutcome::PreconditionFailed) => {
                                        this.webdav_note = "Remote backup changed during upload (HTTP 412).".into();
                                    }
                                    Err(e) => this.webdav_note = e,
                                }
                                cx.notify();
                            });
                        }));
                    })))
                    .child({
                        let armed = self.confirm_maint == Some("wd-restore");
                        let busy = backup_busy;
                        ui::action_button_compact(
                            "wd-restore",
                            if busy {
                                "Busy…"
                            } else if armed {
                                "Confirm restore?"
                            } else {
                                "Restore backup"
                            },
                            if armed && !busy { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .when(busy, |b| b.opacity(0.55))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.backup_task.is_some() || this.webdav_task.is_some() || this.gdrive_task.is_some() || this.restore_undo_task.is_some() {
                                return;
                            }
                            if this.confirm_maint != Some("wd-restore") {
                                this.clear_confirms();
                                this.confirm_maint = Some("wd-restore");
                                this.arm_confirm_timer(cx);
                                this.webdav_note = "Confirm restore from WebDAV? A local safety backup will be saved first.".into();
                                return cx.notify();
                            }
                            this.confirm_maint = None;
                            this.confirm_task = None;
                            this.flush_pending_inputs(cx);
                            let Some(wd_guard) = crate::webdav::try_acquire_sync() else {
                                this.webdav_note = "WebDAV sync already in progress.".into();
                                cx.notify();
                                return;
                            };
                            let p = this.store.read(cx).prefs().clone();
                            let url_sent = p.webdav_url.clone();
                            let (pre_snap, pre_dir, _) = this.store.read(cx).prepare_auto_backup_snapshot();
                            this.webdav_note = "Downloading backup (safety copy saved before restore)…".into();
                            cx.notify();
                            this.webdav_task = Some(cx.spawn(async move |this, cx| {
                                let _wd_guard = wd_guard;
                                let res = cx.background_executor().spawn(async move {
                                    let Some(dl) = crate::webdav::download_with_meta(&p.webdav_url, &p.webdav_user, &p.webdav_pass)? else {
                                        return Ok::<_, String>(None);
                                    };
                                    let (pre_bytes, _) = pre_snap.build_tachibk()?;
                                    let saved_path = crate::store::Store::write_pre_restore_backup(pre_bytes, pre_dir)?;
                                    Ok(Some((saved_path, dl)))
                                }).await;
                                let _ = this.update(cx, |this, cx| {
                                    this.webdav_task = None;
                                    let ok = match res {
                                        Ok(Some((saved_path, dl))) => {
                                            let tok = dl.version.token().unwrap_or_default().to_owned();
                                            let fmt = if dl.is_json { "JSON" } else { "tachibk" };
                                            let fname = saved_path
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("safety backup")
                                                .to_string();
                                            match this.store.update(cx, |s, cx| s.restore(dl.bytes, cx)) {
                                                Ok(n) => {
                                                    let now = crate::store::now_ms();
                                                    this.store.update(cx, |s, cx| {
                                                        if s.prefs().webdav_url == url_sent {
                                                            s.edit_prefs(cx, |p| {
                                                                p.webdav_last_sync = now;
                                                                p.webdav_last_etag = tok;
                                                            });
                                                        }
                                                    });
                                                    this.pre_restore_backup = Some((saved_path, RestoreOrigin::WebDav));
                                                    this.webdav_note = format!("Restored {n} series ({fmt}) from WebDAV. Safety backup saved: {fname}.");
                                                    true
                                                }
                                                Err(e) => {
                                                    this.webdav_note = e;
                                                    false
                                                }
                                            }
                                        }
                                        Ok(None) => {
                                            this.webdav_note = "No backup file found on WebDAV (HTTP 404).".into();
                                            false
                                        }
                                        Err(e) => {
                                            this.webdav_note = e;
                                            false
                                        }
                                    };
                                    if ok {
                                        crate::sync::run(this.store.clone(), cx);
                                    }
                                    cx.notify();
                                });
                            }));
                        }))
                    })
                    .when(self.pre_restore_backup.as_ref().is_some_and(|(_, origin)| *origin == RestoreOrigin::WebDav), |d| {
                        d.child(
                            ui::action_button_compact("wd-restore-undo", if backup_busy { "Busy…" } else { "Undo restore" }, ButtonTone::Secondary)
                                .when(backup_busy, |b| b.opacity(0.55))
                                .on_click(cx.listener(|this, _, _, cx| this.undo_last_restore(cx))),
                        )
                    })
                    .child(ui::toggle_switch("wd-auto-sync", prefs.webdav_auto_sync, Some("Continuous sync (15m)".into())).on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_auto_sync = !p.webdav_auto_sync));
                    }))),
            )
            .when(!self.webdav_note.is_empty(), |d| d.child(note_line(&self.webdav_note)));

        let gdrive_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Google Drive backup", "Stores backups in your private Google Drive app folder using your personal access token (saved encrypted on this PC)."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(div().flex_1().min_w(u(240.)).max_w_full().child(self.gdrive_token_input.clone()))
                    .child({
                        let gd_hidden = self.gdrive_token_input.read(cx).secret;
                        ui::icon_button(
                            "gd-tok-eye",
                            if gd_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                            ButtonTone::Secondary,
                            ui::ControlState::Normal,
                        )
                        .size(u(ui::CTRL_H))
                        .tooltip(move |_, cx| {
                            cx.new(|_| crate::Tip(if gd_hidden { "Show token" } else { "Hide token" }.into())).into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.gdrive_token_input.update(cx, |i, cx| {
                                i.set_secret(!i.secret);
                                cx.notify();
                            });
                            cx.notify();
                        }))
                    })
                    .child(ui::action_button_compact("gd-oauth-help", "Get token", ButtonTone::Secondary).on_click(|_, _, cx| cx.open_url(crate::gdrive::OAUTH_HELP_URL)))
                    .child(ui::action_button_compact("gd-upload", if backup_busy { "Busy…" } else { "Upload" }, ButtonTone::Primary).when(backup_busy, |b| b.opacity(0.55)).on_click(cx.listener(|this, _, _, cx| {
                        if this.backup_task.is_some() || this.gdrive_task.is_some() || this.webdav_task.is_some() || this.restore_undo_task.is_some() {
                            return;
                        }
                        this.flush_pending_inputs(cx);
                        let tok = this.store.read(cx).prefs().gdrive_token.clone();
                        let snap = this.store.read(cx).backup_snapshot();
                        this.gdrive_note = "Uploading…".into();
                        cx.notify();
                        this.gdrive_task = Some(cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move {
                                let (bytes, _) = snap.build_tachibk()?;
                                crate::gdrive::upload(&tok, bytes)
                            }).await;
                            let _ = this.update(cx, |this, cx| {
                                this.gdrive_task = None;
                                this.gdrive_note = res.unwrap_or_else(|e| e);
                                cx.notify();
                            });
                        }));
                    })))
                    .child({
                        let armed = self.confirm_maint == Some("gd-restore");
                        let busy = backup_busy;
                        ui::action_button_compact(
                            "gd-restore",
                            if busy {
                                "Busy…"
                            } else if armed {
                                "Confirm restore?"
                            } else {
                                "Restore"
                            },
                            if armed && !busy { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .when(busy, |b| b.opacity(0.55))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.backup_task.is_some() || this.gdrive_task.is_some() || this.webdav_task.is_some() || this.restore_undo_task.is_some() {
                                return;
                            }
                            if this.confirm_maint != Some("gd-restore") {
                                this.clear_confirms();
                                this.confirm_maint = Some("gd-restore");
                                this.arm_confirm_timer(cx);
                                this.gdrive_note = "Confirm restore from Google Drive? A local safety backup will be saved first.".into();
                                return cx.notify();
                            }
                            this.confirm_maint = None;
                            this.confirm_task = None;
                            this.flush_pending_inputs(cx);
                            let tok = this.store.read(cx).prefs().gdrive_token.clone();
                            let (pre_snap, pre_dir, _) = this.store.read(cx).prepare_auto_backup_snapshot();
                            this.gdrive_note = "Downloading backup (safety copy saved before restore)…".into();
                            cx.notify();
                            this.gdrive_task = Some(cx.spawn(async move |this, cx| {
                                let res = cx.background_executor().spawn(async move {
                                    let dl = crate::gdrive::download(&tok)?;
                                    let (pre_bytes, _) = pre_snap.build_tachibk()?;
                                    let saved_path = crate::store::Store::write_pre_restore_backup(pre_bytes, pre_dir)?;
                                    Ok::<_, String>((saved_path, dl))
                                }).await;
                                let _ = this.update(cx, |this, cx| {
                                    this.gdrive_task = None;
                                    let ok = match res {
                                        Ok((saved_path, b)) => {
                                            let fname = saved_path
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("safety backup")
                                                .to_string();
                                            match this.store.update(cx, |s, cx| s.restore(b, cx)) {
                                                Ok(n) => {
                                                    this.pre_restore_backup = Some((saved_path, RestoreOrigin::GoogleDrive));
                                                    this.gdrive_note = format!("Restored {n} series from Google Drive. Safety backup saved: {fname}.");
                                                    true
                                                }
                                                Err(e) => {
                                                    this.gdrive_note = e;
                                                    false
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            this.gdrive_note = e;
                                            false
                                        }
                                    };
                                    if ok {
                                        crate::sync::run(this.store.clone(), cx);
                                    }
                                    cx.notify();
                                });
                            }));
                        }))
                    })
                    .when(self.pre_restore_backup.as_ref().is_some_and(|(_, origin)| *origin == RestoreOrigin::GoogleDrive), |d| {
                        d.child(
                            ui::action_button_compact("gd-restore-undo", if backup_busy { "Busy…" } else { "Undo restore" }, ButtonTone::Secondary)
                                .when(backup_busy, |b| b.opacity(0.55))
                                .on_click(cx.listener(|this, _, _, cx| this.undo_last_restore(cx))),
                        )
                    }),
            )
            .when(!self.gdrive_note.is_empty(), |d| d.child(note_line(&self.gdrive_note)));

        let export_list_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .child(label("Export library list", "Save a readable CSV spreadsheet or Markdown checklist of your library."))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .child(
                                ui::action_button_compact("maint-export-csv", if self.export_task.is_some() { "Exporting…" } else { "Export CSV" }, ButtonTone::Secondary)
                                    .when(self.export_task.is_some(), |b| b.opacity(0.55))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.export_library_list(false, cx);
                                    })),
                            )
                            .child(
                                ui::action_button_compact("maint-export-md", if self.export_task.is_some() { "Exporting…" } else { "Export Markdown" }, ButtonTone::Secondary)
                                    .when(self.export_task.is_some(), |b| b.opacity(0.55))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.export_library_list(true, cx);
                                    })),
                            ),
                    ),
            )
            .when(!self.export_note.is_empty(), |d| d.child(note_line(&self.export_note)));

        let json_keys = self.store.read(cx).corrupt_json_keys();
        let mut sections = vec![
            section("Storage usage", "", many(vec![
                self.tracked_row(schema::ids::DATA_STORAGE_DIAG, usage_bar),
                self.tracked_row(schema::ids::DATA_COVERS, storage),
                self.tracked_row(schema::ids::DATA_PAGES, pages),
            ])),
            section("Backups", "", many(vec![
                self.tracked_row(schema::ids::DATA_MANUAL_BACKUP, backup),
                self.tracked_row(schema::ids::DATA_AUTO_BACKUP, auto_backup_card),
            ])),
            section("Cloud backups", "", many(vec![
                self.tracked_row(schema::ids::DATA_WEBDAV, webdav_card),
                self.tracked_row(schema::ids::DATA_GDRIVE, gdrive_card),
            ])),
            section("Exports", "", one(self.tracked_row(schema::ids::DATA_EXPORT_LIST, export_list_row))),
        ];
        if !json_keys.is_empty() {
            let confirm_all = self.confirm_secret.as_deref() == Some("json-all");
            let json_card = div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(u(10.))
                        .child(label(
                            "Corrupt JSON settings preserved",
                            "These settings failed to parse on load. Their raw DB values are preserved until you replace or reset them.",
                        ))
                        .child(
                            ui::action_button_compact(
                                "json-clear-all",
                                if confirm_all { "Confirm reset all?" } else { "Reset all" },
                                if confirm_all { ButtonTone::DangerSolid } else { ButtonTone::Danger },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_secret.as_deref() != Some("json-all") {
                                    this.clear_confirms();
                                    this.confirm_secret = Some("json-all".into());
                                    this.arm_confirm_timer(cx);
                                    return cx.notify();
                                }
                                this.confirm_secret = None;
                                this.confirm_task = None;
                                this.json_note = match this.store.update(cx, |s, cx| {
                                    s.clear_all_preserved(crate::store::PreservedKind::CorruptJson, cx)
                                }) {
                                    Ok(()) => "Reset all corrupt JSON settings to defaults.".into(),
                                    Err(e) => format!("Failed to reset corrupt JSON settings: {e}"),
                                };
                                cx.notify();
                            })),
                        ),
                )
                .children(json_keys.into_iter().map(|key| {
                    let confirm_key = format!("json:{key}");
                    let armed = self.confirm_secret.as_deref() == Some(confirm_key.as_str());
                    let lbl = crate::store::preserved_label(&key);
                    div()
                        .w_full()
                        .py(u(6.))
                        .px(u(10.))
                        .rounded(u(crate::design::resolved().radii.ctrl))
                        .bg(rgb(theme::warning_wash()))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .child({
                            let tip: SharedString = lbl.clone().into();
                            let lbl_id = SharedString::from(format!("json-lbl-{key}"));
                            div()
                                .id(lbl_id)
                                .min_w_0()
                                .truncate()
                                .text_size(u(12.5))
                                .text_color(rgb(theme::warning()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                .child(lbl.clone())
                        })
                        .child(
                            ui::action_button_compact(
                                SharedString::from(format!("json-clear-one-{key}")),
                                if armed { "Confirm reset?" } else { "Reset to default" },
                                if armed { ButtonTone::DangerSolid } else { ButtonTone::Danger },
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.confirm_secret.as_deref() != Some(confirm_key.as_str()) {
                                    this.clear_confirms();
                                    this.confirm_secret = Some(confirm_key.clone());
                                    this.arm_confirm_timer(cx);
                                    return cx.notify();
                                }
                                this.confirm_secret = None;
                                this.confirm_task = None;
                                this.json_note = match this.store.update(cx, |s, cx| s.clear_preserved_secret(&key, cx)) {
                                    Ok(()) => format!("Reset {} to default.", crate::store::preserved_label(&key)),
                                    Err(e) => format!("Failed to reset setting: {e}"),
                                };
                                cx.notify();
                            })),
                        )
                }))
                .when(!self.json_note.is_empty(), |d| d.child(note_line(&self.json_note)));
            sections.insert(0, section("Attention required", "", one(json_card)));
        } else if !self.json_note.is_empty() {
            sections.insert(0, section("Attention required", "", one(div().py(u(10.)).child(note_line(&self.json_note)))));
        }
        sections
    }

}

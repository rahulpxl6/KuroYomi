use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 4: Downloads
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_downloads(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let folder = crate::downloads::dir().map(|d| d.display().to_string()).unwrap_or_default();
        let custom = !prefs.download_dir.is_empty();
        let format = prefs.download_format;
        let dl_conc = if prefs.download_concurrency == 0 { 2 } else { prefs.download_concurrency };
        let dl_page_conc = if prefs.download_page_concurrency == 0 { 2 } else { prefs.download_page_concurrency };

        let now_mode = (prefs.auto_download, prefs.auto_download && prefs.auto_by_category);
        let mode_btn = |id: &'static str, lbl: &'static str, val: (bool, bool)| {
            let store = self.store.clone();
            choice_item(id, lbl, now_mode == val)
                .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| (p.auto_download, p.auto_by_category) = val)))
                .into_any_element()
        };
        let downloads = row(
            "Download new chapters",
            "Automatically save newly detected library chapters. Set Always or Never per series from its download button.",
            choice_group(vec![
                mode_btn("auto-off", "Off", (false, false)),
                mode_btn("auto-all", "All series", (true, false)),
                mode_btn("auto-category", "By category", (true, true)),
            ]),
        );
        let auto_cats_row = {
            let store_r = self.store.read(cx);
            let library: Vec<_> = store_r
                .library()
                .into_iter()
                .filter(|s| s.source != crate::local::SOURCE_ID)
                .collect();
            let chosen_n = library.iter().filter(|s| prefs.downloads(s)).count();
            let always_n = library.iter().filter(|s| s.auto_download == Some(true)).count();
            let never_n = library.iter().filter(|s| s.auto_download == Some(false)).count();
            let paused_n = library.iter().filter(|s| prefs.downloads(s) && prefs.pauses(s)).count();
            let summary = if library.is_empty() {
                "No series in library yet.".to_string()
            } else {
                let mut msg = if chosen_n == library.len() {
                    format!("All {} series download new chapters.", library.len())
                } else {
                    format!("{chosen_n} of {} series download new chapters.", library.len())
                };
                match (always_n, never_n) {
                    (0, 0) => {}
                    (a, 0) => msg += &format!(" {a} set to Always."),
                    (0, n) => msg += &format!(" {n} set to Never."),
                    (a, n) => msg += &format!(" {a} Always, {n} Never."),
                }
                if paused_n > 0 {
                    msg += &format!(" {paused_n} paused.");
                }
                msg
            };
            let cats = store_r.categories();
            let selected_cats = prefs.auto_categories.clone();
            let chips = cats
                .into_iter()
                .map(|c| (c.id, c.name))
                .chain([(crate::store::NO_CATEGORY, "No category".into())])
                .map(|(id, name)| {
                    let on = selected_cats.contains(&id);
                    let count = library
                        .iter()
                        .filter(|s| if id == crate::store::NO_CATEGORY { s.categories.is_empty() } else { s.categories.contains(&id) })
                        .count();
                    let store = self.store.clone();
                    let tip: SharedString = format!("{name} ({count} series)").into();
                    ui::filter_chip_compact(SharedString::from(format!("auto-cat-{id}")), format!("{name} · {count}"), on)
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| crate::store::flip(&mut p.auto_categories, id))))
                });
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(label("Categories to auto-download", summary))
                .when(now_mode.1, |d| d.child(div().flex().flex_wrap().gap(u(6.)).children(chips)))
        };
        let ahead = row(
            "Auto download while reading",
            "Keep upcoming chapters cached offline as you read. Disabled in Incognito.",
            choice_group(
                [0u32, 1, 3, 5]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        let lbl = if n == 0 { "Off".to_owned() } else { n.to_string() };
                        choice_item(("ahead", n as usize), lbl, prefs.download_ahead == n)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_ahead = n)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let location = div()
            .w_full()
            .flex()
            .flex_col()
            .child(row(
                "Downloads folder",
                format!("{folder}. Chapters already downloaded stay where they are."),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .child(
                        ui::action_button_compact("folder-open", "Open folder", ButtonTone::Secondary)
                            .tooltip({
                                let tip: SharedString = format!("Open {folder}").into();
                                move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                            })
                            .on_click(|_, _, _| {
                                if let Some(d) = crate::downloads::dir() {
                                    crate::open_folder(&d);
                                }
                            }),
                    )
                    .child(ui::action_button_compact("folder-change", "Change", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.pick_downloads(cx))))
                    .child(
                        ui::action_button_compact("dl-reindex", "Reindex", ButtonTone::Secondary)
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Rescan downloaded folders and archives on disk".into())).into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dl_note = "Reindexing downloads…".into();
                                cx.notify();
                                cx.spawn(async move |this, cx| {
                                    let count = cx.background_executor().spawn(async { crate::downloads::reindex() }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        crate::downloads::get(cx).update(cx, |_, cx| cx.notify());
                                        this.dl_note = format!("Reindexed downloads: {count} {} found on disk.", if count == 1 { "chapter" } else { "chapters" });
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .children(custom.then(|| {
                        let store = self.store.clone();
                        ui::action_button_compact("folder-reset", "Default", ButtonTone::Secondary).on_click(move |_, _, cx| set_downloads(&store, cx, |p| p.download_dir.clear()))
                    })),
            ))
            .when(!self.dl_note.is_empty(), |d| d.child(div().pb(u(10.)).child(note_line(&self.dl_note))));
        let kind = row(
            "Download format",
            "Pages saves a folder of images per chapter. CBZ packs one archive per chapter.",
            choice_group(vec![
                choice_item("format-pages", "Pages", format == crate::downloads::Format::Pages)
                    .on_click({ let s = self.store.clone(); move |_, _, cx| set_downloads(&s, cx, |p| p.download_format = crate::downloads::Format::Pages) })
                    .into_any_element(),
                choice_item("format-cbz", "CBZ", format == crate::downloads::Format::Cbz)
                    .on_click({ let s = self.store.clone(); move |_, _, cx| set_downloads(&s, cx, |p| p.download_format = crate::downloads::Format::Cbz) })
                    .into_any_element(),
            ]),
        );
        let remembered_pw_n = prefs.cbz_archive_passwords.len();
        let cbz_pw_set = !prefs.cbz_password.is_empty();
        let cbz_pw_row = row(
            "CBZ archive password",
            "Optional AES-256 password for newly downloaded and opened CBZ files (saved encrypted on this PC).",
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(8.))
                .child(div().w(u(300.)).max_w_full().child(self.cbz_pw_input.clone()))
                .child({
                    let cbz_hidden = self.cbz_pw_input.read(cx).secret;
                    ui::icon_button(
                        "cbz-pw-eye",
                        if cbz_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                        ButtonTone::Secondary,
                        ui::ControlState::Normal,
                    )
                    .size(u(ui::CTRL_H))
                    .tooltip(move |_, cx| {
                        cx.new(|_| crate::Tip(if cbz_hidden { "Show password" } else { "Hide password" }.into())).into()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cbz_pw_input.update(cx, |i, cx| {
                            i.set_secret(!i.secret);
                            cx.notify();
                        });
                        cx.notify();
                    }))
                })
                .child(status(
                    "cbz-pw-status",
                    if cbz_pw_set { "Saved" } else { "Off" },
                    if cbz_pw_set { theme::success() } else { theme::faint() },
                ))
                .when(remembered_pw_n > 0, |d| {
                    let store = self.store.clone();
                    let lbl = format!("Clear saved ({remembered_pw_n})");
                    d.child(
                        ui::action_button_compact("cbz-pw-clear-saved", lbl, ButtonTone::Secondary).on_click(
                            move |_, _, cx| {
                                crate::downloads::set_archive_passwords(&Default::default());
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.cbz_archive_passwords.clear()));
                            },
                        ),
                    )
                }),
        );

        let concurrency_row = row(
            "Parallel chapter downloads",
            "How many chapters download simultaneously.",
            choice_group(
                [1u32, 2, 3, 4]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        choice_item(("dl-conc", n as usize), n.to_string(), dl_conc == n)
                            .on_click(move |_, _, cx| {
                                crate::downloads::set_concurrency(n);
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_concurrency = n));
                                crate::downloads::get(cx).update(cx, |d, cx| d.wake(cx));
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let src_limit = prefs.download_sources_limit;
        let sources_limit_row = row(
            "Sources downloading at once",
            "Limit how many distinct sources download simultaneously. Choose No limit to use the full parallel chapter cap.",
            choice_group(
                [0u32, 1, 2, 3, 5]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        let lbl = if n == 0 { "No limit".to_owned() } else { n.to_string() };
                        choice_item(("dl-src-lim", n as usize), lbl, src_limit == n)
                            .on_click(move |_, _, cx| {
                                crate::downloads::set_sources_limit(n);
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_sources_limit = n));
                                crate::downloads::get(cx).update(cx, |d, cx| d.wake(cx));
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let page_delay = prefs.download_delay_ms;
        let page_delay_row = row(
            "Delay between pages",
            "Lower download speed if a source starts refusing requests or rate-limiting.",
            choice_group(
                [(0u32, "Off"), (150, "150 ms"), (300, "300 ms"), (600, "600 ms"), (1000, "1 s")]
                    .into_iter()
                    .map(|(ms, lbl)| {
                        let store = self.store.clone();
                        choice_item(("dl-delay", ms as usize), lbl, page_delay == ms)
                            .on_click(move |_, _, cx| {
                                crate::downloads::set_page_delay_ms(ms);
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_delay_ms = ms));
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let page_conc_row = row(
            "Parallel page downloads",
            "How many pages inside each chapter download at once.",
            choice_group(
                [1u32, 2, 3]
                    .into_iter()
                    .map(|n| {
                        let store = self.store.clone();
                        choice_item(("dl-pconc", n as usize), n.to_string(), dl_page_conc == n)
                            .on_click(move |_, _, cx| {
                                crate::downloads::set_page_concurrency(n);
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_page_concurrency = n));
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let skip_retry_row = row(
            "Skip queue on retry",
            "Move retried failed downloads straight to the front of the waiting queue.",
            div().child(ui::toggle_switch("dl-skip-retry-sw", prefs.download_skip_queue_retry, None).on_click({
                let store = self.store.clone();
                let next = !prefs.download_skip_queue_retry;
                move |_, _, cx| {
                    crate::downloads::set_skip_queue_retry(next);
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_skip_queue_retry = next));
                }
            })),
        );
        let group_src_row = row(
            "Group queue by source",
            "Group download queue entries under source headings.",
            div().child(ui::toggle_switch("dl-group-src-sw", prefs.download_group_by_source, None).on_click({
                let store = self.store.clone();
                let next = !prefs.download_group_by_source;
                move |_, _, cx| {
                    crate::downloads::get(cx).update(cx, |d, cx| d.set_group_by_source(next, cx));
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_group_by_source = next));
                }
            })),
        );

        let auto_delete_row = self.toggle_row("adel-sw", "Auto-delete read chapters", "Remove downloaded files automatically after you finish reading them.", prefs.auto_delete_read, |p, v| p.auto_delete_read = v);
        let del_manual_row = self.toggle_row("adel-man-sw", "Delete after manual mark read", "Remove downloaded chapters when you mark them read from a list.", prefs.auto_delete_on_manual_mark, |p, v| p.auto_delete_on_manual_mark = v);
        let auto_delete_keep_row = self.toggle_row("adel-keep-sw", "Keep bookmarked chapters", "Skip auto-deletion when a chapter is bookmarked.", prefs.auto_delete_keep_bookmarked, |p, v| p.auto_delete_keep_bookmarked = v);
        let auto_del_remove_row = self.toggle_row("adel-rm-sw", "Auto-delete on library removal", "Delete downloads after you remove a series from your library and Undo expires.", prefs.auto_delete_on_remove, |p, v| p.auto_delete_on_remove = v);
        let all_cats = self.store.read(cx).categories();
        let excl_cats = prefs.auto_delete_excluded_cats.clone();
        let excluded_cats_row = Some(row(
            "Exclude categories from auto-delete",
            "Downloads in these categories are kept even after chapters are marked read.",
            if all_cats.is_empty() {
                div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No categories yet.")
            } else {
                div().flex().flex_wrap().gap(u(6.)).children(all_cats.into_iter().map(|c| {
                    let on = excl_cats.contains(&c.id);
                    let id = c.id;
                    let tip: SharedString = c.name.clone().into();
                    let store = self.store.clone();
                    ui::filter_chip_compact(SharedString::from(format!("adel-cat-{id}")), c.name, on)
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                        .on_click(move |_, _, cx| {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                                if let Some(pos) = p.auto_delete_excluded_cats.iter().position(|x| *x == id) {
                                    p.auto_delete_excluded_cats.remove(pos);
                                } else {
                                    p.auto_delete_excluded_cats.push(id);
                                }
                            }));
                        })
                }))
            },
        ));
        let badge = self.toggle_row("badge-sw", "Download badge", "Show how many chapters are downloaded on each Library cover.", prefs.download_badge, |p, v| p.download_badge = v);

        let mut cleanup_rows = vec![
            self.tracked_row(schema::ids::DL_ADEL_READ, auto_delete_row),
        ];
        if prefs.auto_delete_read {
            cleanup_rows.push(self.tracked_row(schema::ids::DL_ADEL_MANUAL, del_manual_row));
            cleanup_rows.push(self.tracked_row(schema::ids::DL_ADEL_BOOKMARK, auto_delete_keep_row));
            if let Some(ex) = excluded_cats_row {
                cleanup_rows.push(self.tracked_row(schema::ids::DL_ADEL_EXCL_CATS, ex));
            }
        }
        cleanup_rows.push(self.tracked_row(schema::ids::DL_ADEL_REMOVE, auto_del_remove_row));
        cleanup_rows.push(self.tracked_row(schema::ids::DL_BADGE, badge));

        let mut auto_dl_rows = vec![self.tracked_row(schema::ids::DL_AUTO_NEW, downloads)];
        if prefs.auto_download {
            auto_dl_rows.push(self.tracked_row(schema::ids::DL_AUTO_CATS, auto_cats_row));
        }
        auto_dl_rows.push(self.tracked_row(schema::ids::DL_AUTO_READING, ahead));

        vec![
            section("Automatic downloads", "", many(auto_dl_rows)),
            section("Location & format", "", many(vec![
                self.tracked_row(schema::ids::DL_FOLDER, location),
                self.tracked_row(schema::ids::DL_FORMAT, kind),
                self.tracked_row(schema::ids::DL_CBZ_PW, cbz_pw_row),
            ])),
            section("Queue & concurrency", "", many(vec![
                self.tracked_row(schema::ids::DL_CONC_CH, concurrency_row),
                self.tracked_row(schema::ids::DL_CONC_SRC, sources_limit_row),
                self.tracked_row(schema::ids::DL_CONC_PG, page_conc_row),
                self.tracked_row(schema::ids::DL_PAGE_DELAY, page_delay_row),
                self.tracked_row(schema::ids::DL_SKIP_QUEUE, skip_retry_row),
                self.tracked_row(schema::ids::DL_GROUP_SOURCE, group_src_row),
            ])),
            section("Auto-delete & badges", "", many(cleanup_rows)),
        ]
    }

}

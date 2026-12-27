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

        let downloads = self.toggle_row(
            "auto-download-sw",
            "Download new chapters",
            "Automatically save newly detected library chapters for offline reading.",
            prefs.auto_download,
            |p, v| p.auto_download = v,
        );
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
        let location = row(
            "Downloads folder",
            format!("{folder}. Chapters already downloaded stay where they are."),
            div()
                .flex()
                .gap(u(6.))
                .child(
                    ui::action_button_compact("folder-open", "Open", ButtonTone::Secondary)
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
                .children(custom.then(|| {
                    let store = self.store.clone();
                    ui::action_button_compact("folder-reset", "Default", ButtonTone::Secondary).on_click(move |_, _, cx| set_downloads(&store, cx, |p| p.download_dir.clear()))
                })),
        );
        let kind = row(
            "Download format",
            "Pages keeps a folder of images (Mihon layout). CBZ packs one archive per chapter.",
            choice_group(vec![
                choice_item("format-pages", "Pages", format == crate::downloads::Format::Pages)
                    .on_click({ let s = self.store.clone(); move |_, _, cx| set_downloads(&s, cx, |p| p.download_format = crate::downloads::Format::Pages) })
                    .into_any_element(),
                choice_item("format-cbz", "CBZ", format == crate::downloads::Format::Cbz)
                    .on_click({ let s = self.store.clone(); move |_, _, cx| set_downloads(&s, cx, |p| p.download_format = crate::downloads::Format::Cbz) })
                    .into_any_element(),
            ]),
        );
        let cbz_pw_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(label("CBZ archive password", "Optional AES-256 password for newly downloaded and opened CBZ files (stored encrypted with DPAPI)."))
            .child(div().flex_none().w(u(260.)).max_w_full().child(self.cbz_pw_input.clone()));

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
                            })
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let page_conc_row = row(
            "Concurrent page downloads",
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
            "Show download queue entries grouped under uppercase source headers.",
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
        let auto_del_remove_row = self.toggle_row("adel-rm-sw", "Auto-delete on library removal", "Delete downloads after a library removal commits past Undo.", prefs.auto_delete_on_remove, |p, v| p.auto_delete_on_remove = v);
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
            self.tracked_row(schema::ids::DL_ADEL_MANUAL, del_manual_row),
            self.tracked_row(schema::ids::DL_ADEL_BOOKMARK, auto_delete_keep_row),
            self.tracked_row(schema::ids::DL_ADEL_REMOVE, auto_del_remove_row),
        ];
        if let Some(ex) = excluded_cats_row {
            cleanup_rows.push(self.tracked_row(schema::ids::DL_ADEL_EXCL_CATS, ex));
        }
        cleanup_rows.push(self.tracked_row(schema::ids::DL_BADGE, badge));

        vec![
            section("Automatic downloads", "", many(vec![
                self.tracked_row(schema::ids::DL_AUTO_NEW, downloads),
                self.tracked_row(schema::ids::DL_AUTO_READING, ahead),
            ])),
            section("Location & format", "", many(vec![
                self.tracked_row(schema::ids::DL_FOLDER, location),
                self.tracked_row(schema::ids::DL_FORMAT, kind),
                self.tracked_row(schema::ids::DL_CBZ_PW, cbz_pw_row),
            ])),
            section("Queue & concurrency", "", many(vec![
                self.tracked_row(schema::ids::DL_CONC_CH, concurrency_row),
                self.tracked_row(schema::ids::DL_CONC_PG, page_conc_row),
                self.tracked_row(schema::ids::DL_SKIP_QUEUE, skip_retry_row),
                self.tracked_row(schema::ids::DL_GROUP_SOURCE, group_src_row),
            ])),
            section("Auto-delete & badges", "", many(cleanup_rows)),
        ]
    }

}

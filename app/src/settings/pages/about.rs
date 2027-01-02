use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 11: About
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_about(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let s = self.store.read(cx);
        let prefs = s.prefs();
        let updates_off = prefs.updates_off;
        let found = s.update.clone();
        let update_note = s.update_note;
        let release_build = crate::update::current();
        let data_dir = s.dir();
        let lib_count = s.library().into_iter().filter(|x| s.is_visible(crate::store::Area::Library, x, false)).count();

        let hero = div()
            .w_full()
            .py(u(18.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(u(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(14.))
                    .child(
                        gpui::img(crate::app_icon::active_image(crate::app_icon::phys_px(60., window)))
                            .flex_none()
                            .size(u(60.)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(u(8.))
                                    .child(div().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(24.)).child(ui::APP_NAME_UPPER))
                                    .child(div().font_family(fonts::mono()).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(version_subtitle())),
                            )
                            .child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("Desktop manga & manhwa reader • {lib_count} series • MPL-2.0 • Forked from NanoYomi"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(u(8.))
                    .child(ui::action_button("about-github", "GitHub", ButtonTone::Secondary).on_click(|_, _, cx| cx.open_url("https://github.com/rahulpxl6/KuroYomi"))),
            );

        let show_tiles = show_settings_row_tiles(&crate::design::resolved());
        let with_tile = |icon: &'static str, inner: gpui::Div| {
            if show_tiles {
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(u(12.))
                    .child(tile(icon, 16.).mt(u(14.)))
                    .child(div().flex_1().min_w_0().child(inner))
            } else {
                inner
            }
        };
        let update_body = if release_build.is_some() {
            let have = release_build.map(|v| v.to_string()).unwrap_or_default();
            let status_txt = match &found {
                Some(u) => format!("{} {} is available", ui::APP_NAME, u.version),
                None if update_note.is_empty() => format!("You have {} {have}", ui::APP_NAME),
                None => update_note.to_string(),
            };
            let store = self.store.clone();
            many(vec![
                with_tile(
                    "icons/refresh.svg",
                    self.toggle_row(
                        "updates-sw",
                        "Check for updates",
                        format!("Look for a new {} release at startup (at most once a day).", ui::APP_NAME),
                        !updates_off,
                        |p, v| p.updates_off = !v,
                    ),
                ),
                with_tile(
                    "icons/download.svg",
                    div()
                        .w_full()
                        .py(u(14.))
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(u(10.))
                                .child(div().font_family(fonts::mono()).text_size(u(13.)).child(status_txt))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(u(6.))
                                        .children(found.clone().map(|upd_info| {
                                            let u_install = upd_info.clone();
                                            let u_url = upd_info.url.clone();
                                            div()
                                                .flex()
                                                .gap(u(6.))
                                                .when(u_install.asset_url.is_some(), |d| {
                                                    d.child(
                                                        ui::action_button_compact(
                                                            "update-install",
                                                            if self.update_installing { "Downloading…" } else { "Install update" },
                                                            ButtonTone::Primary,
                                                        )
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            if this.update_installing {
                                                                return;
                                                            }
                                                            this.update_installing = true;
                                                            this.update_install_note = "Downloading and verifying release…".into();
                                                            cx.notify();
                                                            let upd = u_install.clone();
                                                            this.update_task = Some(cx.spawn(async move |this, cx| {
                                                                let res = cx.background_executor().spawn(async move {
                                                                    crate::update::install_update(&upd)
                                                                }).await;
                                                                let _ = this.update(cx, |this, cx| {
                                                                    this.update_task = None;
                                                                    this.update_installing = false;
                                                                    match res {
                                                                        Ok(crate::update::InstallOutcome::StagedRestart(msg)) => {
                                                                            crate::diag::record(2, "update", &msg);
                                                                            this.update_install_note = msg;
                                                                            cx.notify();
                                                                            this.quit_task = Some(cx.spawn(async move |this, cx| {
                                                                                cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
                                                                                let _ = this.update(cx, |this, cx| {
                                                                                    this.quit_task = None;
                                                                                    cx.quit();
                                                                                });
                                                                            }));
                                                                        }
                                                                        Ok(crate::update::InstallOutcome::DownloadedOnly(msg)) => {
                                                                            crate::diag::record(2, "update", &msg);
                                                                            this.update_install_note = msg;
                                                                            cx.notify();
                                                                        }
                                                                        Err(e) => {
                                                                            crate::diag::record(0, "update", &e);
                                                                            this.update_install_note = e;
                                                                            cx.notify();
                                                                        }
                                                                    }
                                                                });
                                                            }));
                                                        })),
                                                    )
                                                })
                                                .child(ui::action_button_compact("update-download", "Release page", ButtonTone::Secondary).on_click(move |_, _, cx| cx.open_url(&u_url)))
                                        }))
                                        .child({
                                            let installing = self.update_installing;
                                            let store_chk = store.clone();
                                            ui::action_button_compact("update-check", "Check now", ButtonTone::Secondary)
                                                .when(installing, |b| b.opacity(0.55))
                                                .on_click(move |_, _, cx| {
                                                    if !installing {
                                                        crate::update::check(store_chk.clone(), true, cx);
                                                    }
                                                })
                                        }),
                                ),
                        )
                        .when(!self.update_install_note.is_empty() || self.quit_task.is_some(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(8.))
                                    .when(!self.update_install_note.is_empty(), |r| r.child(note_line(&self.update_install_note)))
                                    .when(self.quit_task.is_some(), |r| {
                                        r.child(
                                            ui::action_button_compact("update-quit-cancel", "Cancel restart", ButtonTone::Secondary)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quit_task = None;
                                                    this.update_install_note = "Restart canceled. Restart whenever you're ready to finish updating.".into();
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                        }),
                ),
            ])
        } else {
            one(with_tile(
                "icons/refresh.svg",
                row(
                    "Development build",
                    format!("Running v{} — automatic release checks and in-app installer activate in tagged release builds.", env!("CARGO_PKG_VERSION")),
                    div().child(ui::action_button_compact("about-releases", "Releases", ButtonTone::Secondary).on_click(|_, _, cx| cx.open_url("https://github.com/rahulpxl6/KuroYomi/releases"))),
                ),
            ))
        };

        let data_path = data_dir.display().to_string();
        let data_path_copy = data_path.clone();
        let data_dir_open = data_dir.clone();
        let shortcuts_row = div()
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
                    .child(label("Keyboard shortcuts & data", "App settings, database, and caches live in your data folder."))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(ui::action_button_compact("about-shortcuts", "View shortcuts", ButtonTone::Secondary).on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenShortcuts))))
                            .child(ui::action_button_compact("about-data-copy", "Copy path", ButtonTone::Secondary).on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(data_path_copy.clone()));
                                cx.emit(SettingsEvent::Toast {
                                    message: "Data folder path copied.".into(),
                                    is_error: false,
                                });
                            })))
                            .child(
                                ui::action_button_compact("about-data", "Open data folder", ButtonTone::Secondary)
                                    .tooltip({
                                        let tip: SharedString = format!("Open {data_path}").into();
                                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                    })
                                    .on_click(move |_, _, _| crate::open_folder(&data_dir_open)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("about-data-path")
                    .w_full()
                    .min_w_0()
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .bg(rgb(theme::bg()))
                    .font_family(fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .truncate()
                    .tooltip({
                        let tip: SharedString = data_path.clone().into();
                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                    })
                    .child(data_path),
            );

        vec![
            one(self.tracked_row(schema::ids::ABOUT_HERO, hero)),
            section("Updates", "", self.tracked_row(schema::ids::ABOUT_UPDATES, update_body)),
            section("Shortcuts & data", "", one(self.tracked_row(schema::ids::ABOUT_SHORTCUTS, shortcuts_row))),
        ]
    }
}

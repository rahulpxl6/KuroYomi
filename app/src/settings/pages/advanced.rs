use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 10: Advanced
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_advanced(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let solver = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(label("Cloudflare solver", "Optional FlareSolverr or Byparr address, tried first."))
            .child(div().flex_none().w(u(340.)).max_w_full().child(self.solver.clone()));
        let ua_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(label("Custom User-Agent", "Optional User-Agent header override for site requests and challenges."))
            .child(div().flex_none().w(u(340.)).max_w_full().child(self.ua_input.clone()));
        let doh_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(row(
                "DNS-over-HTTPS (DoH)",
                "Resolve extension domains over encrypted HTTPS DNS queries.",
                choice_group(
                    [("", "Off"), ("cloudflare", "Cloudflare"), ("google", "Google"), ("quad9", "Quad9"), ("adguard", "AdGuard"), ("custom", "Custom")]
                        .into_iter()
                        .map(|(k, lbl)| {
                            choice_item(SharedString::from(format!("doh-{k}")), lbl, prefs.doh_provider == k)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.doh_provider = k.into()));
                                    this.apply_doh_network(cx);
                                }))
                                .into_any_element()
                        })
                        .collect(),
                ),
            ))
            .when(prefs.doh_provider == "custom", |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().min_w(u(260.)).max_w(u(420.)).child(self.doh_url_input.clone()))
                        .child(ui::action_button_compact("doh-apply-btn", "Apply", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.apply_doh_network(cx)))),
                )
                .when(insecure_http_url(&self.doh_url_input.read(cx).text), |d| {
                    d.child(warn_line("Warning: custom DoH requires https://. Plain http:// URLs are ignored and fall back to the OS resolver."))
                })
            })
            .when(!self.doh_note.is_empty(), |d| d.child(note_line(&self.doh_note)));

        let cur_q = if prefs.data_saver_quality == 0 { 65 } else { prefs.data_saver_quality };
        let data_saver_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(row(
                "Data Saver compression",
                "Re-compress large downloaded pages (>180 KB) and optionally route images through a WebP proxy.",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(ui::toggle_switch("ds-toggle", prefs.data_saver, None).on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.data_saver = !p.data_saver));
                        this.apply_ds_network(cx);
                    })))
                    .child(choice_group(
                        [(50u32, "50%"), (65, "65%"), (80, "80%")]
                            .into_iter()
                            .map(|(q, lbl)| {
                                choice_item(SharedString::from(format!("ds-q-{q}")), lbl, cur_q == q)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.data_saver_quality = q));
                                        this.apply_ds_network(cx);
                                    }))
                                    .into_any_element()
                            })
                            .collect(),
                    )),
            ))
            .when(prefs.data_saver, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().min_w(u(260.)).max_w(u(420.)).child(self.ds_proxy_input.clone()))
                        .child(ui::action_button_compact("ds-apply-btn", "Apply", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.apply_ds_network(cx)))),
                )
                .when(insecure_http_url(&self.ds_proxy_input.read(cx).text), |d| {
                    d.child(self.insecure_http_banner(
                        "ds-allow-http",
                        "Warning: plain http:// image proxy sends requested image URLs unencrypted (blocked until opted in).",
                        prefs.allow_insecure_http,
                        cx,
                    ))
                })
            })
            .when(!self.ds_note.is_empty(), |d| d.child(note_line(&self.ds_note)));

        let proxy_hidden = self.proxy_input.read(cx).secret;
        let proxy_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(label("HTTP / SOCKS5 proxy", "Route Rust network requests (sync, trackers, WebDAV, Drive, extensions, updates, fonts) through a proxy."))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(div().w(u(320.)).max_w_full().child(self.proxy_input.clone()))
                            .child(
                                ui::icon_button(
                                    "proxy-eye",
                                    if proxy_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                    ButtonTone::Secondary,
                                    ui::ControlState::Normal,
                                )
                                .size(u(ui::CTRL_H))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| crate::Tip(if proxy_hidden { "Show proxy URL" } else { "Hide proxy URL" }.into())).into()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.proxy_input.update(cx, |i, cx| {
                                        i.set_secret(!i.secret);
                                        cx.notify();
                                    });
                                    cx.notify();
                                })),
                            )
                            .child(ui::action_button_compact("proxy-apply-btn", "Apply", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.apply_proxy_network(cx)))),
                    ),
            )
            .when(insecure_http_url(&self.proxy_input.read(cx).text), |d| {
                d.child(self.insecure_http_banner(
                    "proxy-allow-http",
                    "Warning: plain http:// remote proxy credentials are blocked until opted in.",
                    prefs.allow_insecure_http,
                    cx,
                ))
            })
            .when_some(crate::net::proxy_error(), |d, err| d.child(warn_line(&err)))
            .when(!self.proxy_note.is_empty() && crate::net::proxy_error().is_none(), |d| d.child(note_line(&self.proxy_note)));

        let native_certs_row = row(
            "Trust OS root certificates",
            "Use system certificate store (for antivirus TLS inspection or corporate root CAs).",
            div().child(ui::toggle_switch("native-certs-toggle", prefs.use_native_certs, None).on_click(
                cx.listener(|this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.use_native_certs = !p.use_native_certs));
                    this.apply_proxy_network(cx);
                }),
            )),
        );

        let allow_http_row = row(
            "Allow plain http:// for remote servers",
            "Opt in to send credentials or proxy traffic over unencrypted http:// outside localhost (not recommended).",
            div().child(ui::toggle_switch("allow-http-toggle", prefs.allow_insecure_http, None).on_click(
                cx.listener(|this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.allow_insecure_http = !p.allow_insecure_http));
                    this.apply_proxy_network(cx);
                }),
            )),
        );

        let cur_lvl = if prefs.log_level.is_empty() { "info" } else { prefs.log_level.as_str() };
        let log_diag_row = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(row(
                "Log level & diagnostics",
                "Control session log verbosity and export a redacted diagnostic .zip bundle.",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(choice_group(
                        crate::diag::LEVELS
                            .into_iter()
                            .map(|(k, lbl)| {
                                let store = self.store.clone();
                                choice_item(SharedString::from(format!("loglvl-{k}")), lbl, cur_lvl == k)
                                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.log_level = k.into())))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .child({
                        let diag_busy = self.diag_task.is_some();
                        ui::action_button_compact("diag-export-btn", if diag_busy { "Exporting…" } else { "Export bundle" }, ButtonTone::Primary)
                            .when(diag_busy, |b| b.opacity(0.55))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.diag_task.is_some() {
                                    return;
                                }
                                let rx = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some("kuroyomi-diagnostics.zip"));
                                let sys = serde_json::json!({
                                    "os": std::env::consts::OS,
                                    "arch": std::env::consts::ARCH,
                                    "version": env!("CARGO_PKG_VERSION"),
                                    "library_count": this.store.read(cx).library().into_iter().filter(|s| this.store.read(cx).is_visible(crate::store::Area::Library, s, false)).count(),
                                    "theme": this.store.read(cx).prefs().theme,
                                    "host_heap_mb": this.store.read(cx).prefs().host_heap_mb,
                                })
                                .to_string();
                                let p = this.store.read(cx).prefs().redacted_for_diag();
                                let p_json = serde_json::to_string_pretty(&p).unwrap_or_default();
                                this.diag_note = "Preparing diagnostic bundle…".into();
                                cx.notify();
                                this.diag_task = Some(cx.spawn(async move |this, cx| {
                                    let Ok(Ok(Some(path))) = rx.await else {
                                        let _ = this.update(cx, |this, cx| {
                                            this.diag_task = None;
                                            this.diag_note.clear();
                                            cx.notify();
                                        });
                                        return;
                                    };
                                    let path_bg = path.clone();
                                    let note = cx
                                        .background_executor()
                                        .spawn(async move {
                                            match crate::diag::export_bundle(&path_bg, &sys, &p_json) {
                                                Ok(()) => format!("Saved diagnostics to {}", path_bg.display()),
                                                Err(e) => format!("Couldn't export diagnostics: {e}"),
                                            }
                                        })
                                        .await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.diag_task = None;
                                        this.diag_note = note;
                                        cx.notify();
                                    });
                                }));
                            }))
                    }),
            ))
            .when(!self.diag_note.is_empty(), |d| d.child(div().pb(u(10.)).child(note_line(&self.diag_note))));

        let confirm_key = self.confirm_maint;
        let maint_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Maintenance & repair", "Reindex downloaded chapters or repair cached data. Destructive actions ask for a second click."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(8.))
                    .child(ui::action_button_compact("maint-reindex", "Reindex downloads", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_maint = None;
                        this.maint_note = "Reindexing downloads…".into();
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            let count = cx.background_executor().spawn(async { crate::downloads::reindex() }).await;
                            let _ = this.update(cx, |this, cx| {
                                crate::downloads::get(cx).update(cx, |_, cx| cx.notify());
                                this.maint_note = format!("Reindexed downloads: {count} chapter(s) found on disk.");
                                cx.notify();
                            });
                        })
                        .detach();
                    })))
                    .child(
                        ui::action_button_compact(
                            "maint-clear-db",
                            if confirm_key == Some("clear-db") { "Confirm clear DB?" } else { "Clear non-library DB" },
                            if confirm_key == Some("clear-db") { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.confirm_maint != Some("clear-db") {
                                this.clear_confirms();
                                this.confirm_maint = Some("clear-db");
                                this.arm_confirm_timer(cx);
                                this.maint_note = "Confirm clear non-library DB? Removes cached non-library series from the database.".into();
                            } else {
                                this.confirm_maint = None;
                                this.confirm_task = None;
                                let removed = this.store.update(cx, |s, cx| s.clear_non_library(cx));
                                this.maint_note = format!("Removed {removed} cached non-library series.");
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        ui::action_button_compact(
                            "maint-reset-reader",
                            if confirm_key == Some("reset-reader") { "Confirm reset overrides?" } else { "Reset reader overrides" },
                            if confirm_key == Some("reset-reader") { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.confirm_maint != Some("reset-reader") {
                                this.clear_confirms();
                                this.confirm_maint = Some("reset-reader");
                                this.arm_confirm_timer(cx);
                                this.maint_note = "Confirm reset overrides? Resets per-series reader settings across your library.".into();
                            } else {
                                this.confirm_maint = None;
                                this.confirm_task = None;
                                let count = this.store.update(cx, |s, cx| s.reset_reader_overrides(cx));
                                this.maint_note = format!("Reset per-series reader settings on {count} series.");
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        ui::action_button_compact(
                            "maint-reset-browser-only",
                            if confirm_key == Some("reset-browser-only") { "Confirm reset?" } else { "Reset browser-only hosts" },
                            if confirm_key == Some("reset-browser-only") { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.confirm_maint != Some("reset-browser-only") {
                                this.clear_confirms();
                                this.confirm_maint = Some("reset-browser-only");
                                this.arm_confirm_timer(cx);
                                this.maint_note = "Confirm reset browser-only hosts? Resets host overrides and session entries.".into();
                            } else {
                                this.confirm_maint = None;
                                this.confirm_task = None;
                                this.maint_note = "Resetting browser-only hosts…".into();
                                cx.emit(SettingsEvent::ResetBrowserOnly);
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        ui::action_button_compact(
                            "maint-refresh-covers",
                            if confirm_key == Some("refresh-covers") { "Confirm clear covers?" } else { "Refresh covers" },
                            if confirm_key == Some("refresh-covers") { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.confirm_maint != Some("refresh-covers") {
                                this.clear_confirms();
                                this.confirm_maint = Some("refresh-covers");
                                this.arm_confirm_timer(cx);
                                this.maint_note = "Confirm clear covers? Clears cached covers and refetches artwork.".into();
                            } else {
                                this.confirm_maint = None;
                                this.confirm_task = None;
                                this.clear_covers(None, cx);
                                this.maint_note = "Cleared cached covers and in-memory images.".into();
                            }
                            cx.notify();
                        })),
                    ),
            )
            .when(!self.maint_note.is_empty(), |d| d.child(note_line(&self.maint_note)));

        let data_dir = self.store.read(cx).dir();
        let local_open_dir = self.store.read(cx).local_dir();
        let adv_tools = div()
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
                    .gap(u(12.))
                    .child(label("App folders", "Quickly open data, downloads, local source or fonts folders.").min_w(u(220.)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(6.))
                            .child(
                                ui::action_button_compact("adv-data-copy", "Copy path", ButtonTone::Secondary)
                                    .on_click(cx.listener({
                                        let copied = data_dir.display().to_string();
                                        move |_, _, _, cx| {
                                            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(copied.clone()));
                                            cx.emit(SettingsEvent::Toast {
                                                message: "Data folder path copied.".into(),
                                                is_error: false,
                                            });
                                        }
                                    })),
                            )
                            .child(
                                ui::action_button_compact("adv-data", "Data", ButtonTone::Secondary)
                                    .tooltip({
                                        let tip: SharedString = format!("Open {}", data_dir.display()).into();
                                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                    })
                                    .on_click({ let d = data_dir.clone(); move |_, _, _| crate::open_folder(&d) }),
                            )
                            .child(
                                ui::action_button_compact("adv-dl", "Downloads", ButtonTone::Secondary)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Open downloads folder".into())).into())
                                    .on_click(|_, _, _| {
                                        if let Some(d) = crate::downloads::dir() {
                                            crate::open_folder(&d);
                                        }
                                    }),
                            )
                            .child(
                                ui::action_button_compact("adv-local", "Local", ButtonTone::Secondary)
                                    .tooltip({
                                        let tip: SharedString = format!("Open {}", local_open_dir.display()).into();
                                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                    })
                                    .on_click(move |_, _, _| crate::open_folder(&local_open_dir)),
                            )
                            .child(
                                ui::action_button_compact("adv-fonts", "Fonts", ButtonTone::Secondary)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Open fonts folder".into())).into())
                                    .on_click(|_, _, _| crate::open_folder(&fonts::dir())),
                            ),
                    ),
            )
            .child(
                div()
                    .id("adv-data-path")
                    .w_full()
                    .min_w_0()
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .bg(rgb(theme::bg()))
                    .font_family(fonts::mono())
                    .text_size(u(11.5))
                    .text_color(rgb(theme::muted()))
                    .truncate()
                    .tooltip({
                        let tip: SharedString = data_dir.display().to_string().into();
                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                    })
                    .child(data_dir.display().to_string()),
            );

        vec![
            section("Network", "", many(vec![
                self.tracked_row(schema::ids::ADV_SOLVER, solver),
                self.tracked_row(schema::ids::ADV_UA, ua_row),
                self.tracked_row(schema::ids::ADV_DOH, doh_row),
                self.tracked_row(schema::ids::ADV_PROXY, proxy_row),
                self.tracked_row(schema::ids::ADV_NATIVE_CERTS, native_certs_row),
                self.tracked_row(schema::ids::ADV_ALLOW_HTTP, allow_http_row),
                self.tracked_row(schema::ids::ADV_DATA_SAVER, data_saver_row),
            ])),
            section("Diagnostics & repair", "", many(vec![
                self.tracked_row(schema::ids::ADV_LOG_DIAG, log_diag_row),
                self.tracked_row(schema::ids::ADV_MAINT, maint_row),
                self.tracked_row(schema::ids::ADV_FOLDERS, adv_tools),
            ])),
        ]
    }

}

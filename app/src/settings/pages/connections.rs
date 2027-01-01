use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 6: Connections
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_connections(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let discord_row = self.toggle_row(
            "discord-rpc-sw",
            "Discord Rich Presence",
            "Show what you're reading via local Discord IPC (no user token required).",
            prefs.discord_rpc,
            |p, v| {
                p.discord_rpc = v;
                if !v {
                    crate::discord::clear();
                }
            },
        );
        let discord_id_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(label("Discord Application ID", "Optional Discord developer app ID used for local Rich Presence handshakes."))
            .child(div().flex_none().w(u(320.)).max_w_full().child(self.discord_id_input.clone()));

        let data = self.store.read(cx);
        let (sync_label, sync_dot) = match &data.sync_status {
            SyncStatus::Idle if data.sync_config().key.is_empty() => ("Not set up".to_string(), theme::faint()),
            SyncStatus::Idle => ("Not synced yet".into(), theme::faint()),
            SyncStatus::Syncing => ("Syncing…".into(), theme::warning()),
            SyncStatus::Done(at) => (format!("Synced {}", crate::store::ago(*at, crate::store::now_ms())), theme::success()),
            SyncStatus::Failed(e) => (e.clone(), theme::danger()),
        };
        let hidden = self.sync_key.read(cx).secret;
        let eye = ui::icon_button(
            "sync-key-eye",
            if hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
            ButtonTone::Secondary,
            ui::ControlState::Normal,
        )
        .size(u(ui::CTRL_H))
        .tooltip(move |_, cx| {
            cx.new(|_| crate::Tip(if hidden { "Show API key" } else { "Hide API key" }.into())).into()
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.sync_key.update(cx, |i, cx| {
                i.set_secret(!i.secret);
                cx.notify();
            });
            cx.notify();
        }));
        let named = |name: &'static str| div().flex_1().min_w(u(180.)).flex().flex_col().gap(u(6.)).child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child(name));
        let sync = div()
            .w_full()
            .py(u(16.))
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(12.))
                    .when(show_settings_row_tiles(&crate::design::resolved()), |d| d.child(tile("icons/refresh.svg", 16.)))
                    .child(label("SyncYomi", "Syncs library, categories and reading progress across devices."))
                    .child(status("sync-status", sync_label, sync_dot)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(u(10.))
                    .child(named("Server URL").child(self.sync_host.clone()))
                    .child(named("API key").child(div().flex().items_center().gap(u(6.)).child(div().flex_1().min_w_0().child(self.sync_key.clone())).child(eye)))
                    .child(ui::action_button("sync-now", "Sync now", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.sync_now(cx))))
                    .child(
                        ui::action_button(
                            "sync-qr-btn",
                            if self.qr_open { "Hide QR" } else { "QR pair" },
                            if self.qr_open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.flush_pending_inputs(cx);
                            this.qr_open = !this.qr_open;
                            if this.qr_open {
                                let host = this.sync_host.read(cx).text.trim().to_owned();
                                let key = this.sync_key.read(cx).text.trim().to_owned();
                                if !host.is_empty() && !key.is_empty() {
                                    this.store.update(cx, |s, cx| {
                                        if s.ensure_sync_device_id(cx).is_empty() {
                                            this.qr_note = "Couldn't initialize a device ID.".into();
                                        }
                                    });
                                }
                            } else {
                                this.qr_copied = None;
                            }
                            cx.notify();
                        })),
                    ),
            )
            .when(self.qr_open, |d| {
                let host_raw = self.sync_host.read(cx).text.trim().to_owned();
                let key_raw = self.sync_key.read(cx).text.trim().to_owned();
                let qr_body = if host_raw.is_empty() || key_raw.is_empty() {
                    div()
                        .text_size(u(12.5))
                        .text_color(rgb(theme::muted()))
                        .child("Enter both a SyncYomi server URL and API key above to generate a pairing QR code, or paste a pairing payload below to import.")
                        .into_any_element()
                } else {
                let pair_cfg = crate::qr::PairingConfig {
                    host: host_raw,
                    key: key_raw,
                    device_id: self.store.read(cx).sync_config().device_id.clone(),
                };
                let encoded = crate::qr::format_pairing_uri(&pair_cfg)
                    .and_then(|uri| Ok((uri, crate::qr::format_pairing_json(&pair_cfg)?)));
                match encoded {
                    Ok((uri, json_payload)) => {
                        let copy_uri = uri.clone();
                        let qr_view = match crate::qr::encode(&uri) {
                            Ok(mat) => {
                                let cell_px = (f32::from(u(4.0)).round() as usize).max(3);
                                let cache_key = format!("{cell_px}:{uri}");
                                let img_arc = if let Some((k, cached)) = self.qr_cache.as_ref()
                                    && k == &cache_key
                                {
                                    cached.clone()
                                } else {
                                    let (w_px, h_px, buf) = mat.to_rgba(4, cell_px);
                                    let rgba = image::RgbaImage::from_raw(w_px, h_px, buf)
                                        .expect("QR RGBA buffer length matches width * height * 4");
                                    let rendered = std::sync::Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)]));
                                    self.qr_cache = Some((cache_key, rendered.clone()));
                                    rendered
                                };
                                let side_px = ((mat.size + 8) * cell_px) as f32;
                                div()
                                    .rounded(u(crate::design::resolved().radii.ctrl))
                                    .bg(rgb(0xFFFFFF))
                                    .overflow_hidden()
                                    .size(gpui::px(side_px))
                                    .flex_none()
                                    .child(gpui::img(img_arc).size(gpui::px(side_px)))
                                    .into_any_element()
                            }
                            Err(e) => error_line(&e).into_any_element(),
                        };
                        let json_lbl = if self.qr_copied == Some("json") { "Copied JSON!" } else { "Copy pairing JSON" };
                        let uri_lbl = if self.qr_copied == Some("uri") { "Copied URI!" } else { "Copy URI" };
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(14.))
                            .child(qr_view)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(u(200.))
                                    .flex()
                                    .flex_col()
                                    .gap(u(8.))
                                    .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child("Pair another device"))
                                    .child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .gap(u(8.))
                                            .px(u(10.))
                                            .py(u(8.))
                                            .rounded(u(crate::design::resolved().radii.ctrl))
                                            .bg(rgb(theme::warning_wash()))
                                            .border_1()
                                            .border_color(theme::with_alpha(theme::warning(), 0x55))
                                            .child(
                                                gpui::svg()
                                                    .path("icons/warning.svg")
                                                    .flex_none()
                                                    .mt(u(1.))
                                                    .size(u(14.))
                                                    .text_color(rgb(theme::warning())),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(u(12.))
                                                    .text_color(rgb(theme::warning()))
                                                    .child("QR codes and copied payloads contain your API key in plaintext. Share only with your own device."),
                                            ),
                                    )
                                    .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Scan this syncyomi:// QR code or copy the pairing payload into your other device."))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(u(6.))
                                            .child(
                                                ui::action_button_compact("sync-qr-copy", json_lbl, ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.copy_qr_pairing(json_payload.clone(), "json", "Copied pairing JSON.", cx);
                                                    })),
                                            )
                                            .child(
                                                ui::action_button_compact("sync-qr-copy-uri", uri_lbl, ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.copy_qr_pairing(copy_uri.clone(), "uri", "Copied syncyomi:// pairing URI.", cx);
                                                    })),
                                            ),
                                    ),
                            )
                            .into_any_element()
                    }
                    Err(e) => warn_line(&e).into_any_element(),
                }
                };
                let r_qr = crate::design::resolved();
                d.child(
                    ui::apply_surface_rim(
                        div()
                            .p(u(12.))
                            .rounded(u(r_qr.radii.ctrl))
                            .bg(rgb(theme::bg())),
                        &r_qr,
                        r_qr.radii.ctrl,
                    )
                        .flex()
                        .flex_col()
                        .gap(u(10.))
                        .child(qr_body)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(8.))
                                .child(div().flex_1().min_w(u(200.)).max_w_full().child(self.qr_import_input.clone()))
                                .child({
                                    let qr_hidden = self.qr_import_input.read(cx).secret;
                                    ui::icon_button(
                                        "qr-import-eye",
                                        if qr_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                        ButtonTone::Secondary,
                                        ui::ControlState::Normal,
                                    )
                                    .size(u(ui::CTRL_H))
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| crate::Tip(if qr_hidden { "Show pairing payload" } else { "Hide pairing payload" }.into())).into()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.qr_import_input.update(cx, |i, cx| {
                                            i.set_secret(!i.secret);
                                            cx.notify();
                                        });
                                        cx.notify();
                                    }))
                                })
                                .child(
                                    ui::action_button_compact("sync-qr-import", "Import pairing", ButtonTone::Secondary)
                                        .on_click(cx.listener(|this, _, _, cx| this.import_sync_pairing(cx))),
                                ),
                        )
                        .when(!self.qr_note.is_empty(), |d| {
                            d.child(match classify_note_tone(&self.qr_note) {
                                NoteTone::Error => error_line(&self.qr_note),
                                NoteTone::Warn => warn_line(&self.qr_note),
                                NoteTone::Info => note_line(&self.qr_note),
                            })
                        }),
                )
            })
            .when(insecure_http_url(&self.sync_host.read(cx).text), |d| {
                let allowed = self.store.read(cx).prefs().allow_insecure_http;
                d.child(self.insecure_http_banner(
                    "sync-allow-http",
                    "Warning: plain http:// sends your X-API-Token unencrypted outside localhost (blocked until opted in).",
                    allowed,
                    cx,
                ))
            });

        vec![
            section("Discord Rich Presence", "", many(vec![
                self.tracked_row(schema::ids::CON_DISCORD_RPC, discord_row),
                self.tracked_row(schema::ids::CON_DISCORD_ID, discord_id_row),
            ])),
            section("Cross-device sync", "Self-hosted SyncYomi server compatible with Mihon / Komikku.", one(self.tracked_row(schema::ids::CON_SYNCYOMI, sync))),
        ]
    }

}

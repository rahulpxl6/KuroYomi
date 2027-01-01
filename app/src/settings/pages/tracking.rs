use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 5: Tracking
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_tracking(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let trackers: Vec<AnyElement> = crate::track::TRACKERS
            .into_iter()
            .filter(|t| crate::track::configured(*t))
            .map(|tracker| {
                let user = self.store.read(cx).login(tracker).map(|l| l.user.clone());
                let waiting = self.signing_in == Some(tracker);
                let any_waiting = self.signing_in.is_some();
                let unauth_pending = user.is_some() && self.store.read(cx).has_unauthorized_track(tracker);
                let sign_out_armed = self.confirm_sign_out == Some(tracker);
                let (note, dot) = match &user {
                    Some(name) if unauth_pending => (format!("Session expired ({name}) — sign in again"), theme::danger_text()),
                    Some(name) => (format!("Signed in as {name}"), theme::success()),
                    None if waiting && (crate::track::uses_password(tracker) || crate::track::uses_token(tracker)) => ("Signing in…".into(), theme::warning()),
                    None if waiting => ("Waiting for the browser…".into(), theme::warning()),
                    None => ("Not signed in".to_string(), theme::faint()),
                };
                let (plain, colour) = crate::track::icons(tracker);
                let logo_r = crate::design::resolved().radii.ctrl;
                let logo = match &user {
                    Some(_) => img(colour).flex_none().size(u(32.)).rounded(u(logo_r)).into_any_element(),
                    None if plain.ends_with(".svg") => tile(plain, 20.).into_any_element(),
                    None => img(plain).flex_none().size(u(32.)).rounded(u(logo_r)).into_any_element(),
                };
                let button = match user {
                    Some(_) => ui::confirm_button_compact(("tracker-out", tracker as usize), "Sign out", ui::confirm_label("sign out"), sign_out_armed).on_click(cx.listener(move |this, _, _, cx| {
                        if this.confirm_sign_out != Some(tracker) {
                            this.clear_confirms();
                            this.confirm_sign_out = Some(tracker);
                            this.arm_confirm_timer(cx);
                            cx.notify();
                            return;
                        }
                        this.confirm_sign_out = None;
                        this.confirm_task = None;
                        let old = this.store.read(cx).login(tracker).cloned();
                        this.store.update(cx, |s, cx| s.set_login(tracker, None, cx));
                        if this.login_open == Some(tracker) {
                            this.login_open = None;
                            this.clear_login_inputs(cx);
                        }
                        if let Some(login) = old {
                            cx.spawn(async move |this, cx| {
                                let res = cx.background_executor().spawn(async move { crate::track::revoke(tracker, &login) }).await;
                                if let Err(e) = res {
                                    let _ = this.update(cx, |this, cx| {
                                        this.track_note = format!("Signed out locally, but {} couldn't revoke the session: {}", crate::track::name(tracker), e.message);
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        }
                    })),
                    None if waiting && !crate::track::uses_password(tracker) && !crate::track::uses_token(tracker) => {
                        ui::action_button_compact(("tracker-abort", tracker as usize), "Cancel", ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_sign_in(cx)))
                    }
                    None => ui::action_button_compact(("tracker-in", tracker as usize), "Sign in", ButtonTone::Secondary)
                        .when(any_waiting, |b| b.opacity(0.45))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.signing_in.is_some() {
                                return;
                            }
                            this.confirm_sign_out = None;
                            if crate::track::uses_password(tracker) {
                                this.clear_login_inputs(cx);
                                this.login_open = Some(tracker);
                                this.track_note.clear();
                                let hint = if tracker == crate::track::KITSU { "Email" } else { "Username" };
                                this.login_user.update(cx, |i, cx| {
                                    i.placeholder = hint.into();
                                    i.focus(window, cx)
                                });
                                this.login_pass.update(cx, |i, _| i.placeholder = "Password".into());
                                cx.notify();
                            } else if crate::track::uses_token(tracker) {
                                this.clear_login_inputs(cx);
                                this.login_open = Some(tracker);
                                this.track_note.clear();
                                this.login_pass.update(cx, |i, cx| {
                                    i.placeholder = "Access / Bearer token".into();
                                    i.focus(window, cx)
                                });
                                cx.notify();
                            } else {
                                this.clear_login_inputs(cx);
                                this.login_open = None;
                                this.sign_in(tracker, cx)
                            }
                        })),
                };
                let form = (self.login_open == Some(tracker) && user.is_none()).then(|| {
                    let is_token = crate::track::uses_token(tracker);
                    let help = crate::track::token_help(tracker);
                    let pass_hidden = self.login_pass.read(cx).secret;
                    let pass_toggle = self.login_pass.clone();
                    let user_inp = self.login_user.clone();
                    let pass_inp = self.login_pass.clone();
                    div()
                        .pb(u(12.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .capture_key_down(cx.listener(move |_, ev: &gpui::KeyDownEvent, window, cx| {
                            let m = &ev.keystroke.modifiers;
                            if is_token || ev.keystroke.key != "tab" || m.control || m.alt || m.platform || m.function {
                                return;
                            }
                            let user_focused = user_inp.read(cx).is_focused(window);
                            if user_focused {
                                pass_inp.update(cx, |i, cx| i.focus(window, cx));
                            } else {
                                user_inp.update(cx, |i, cx| i.focus(window, cx));
                            }
                            cx.stop_propagation();
                        }))
                        .when(!is_token, |d| d.child(div().flex_1().min_w(u(160.)).max_w_full().child(self.login_user.clone())))
                        .child(
                            div()
                                .flex_1()
                                .min_w(u(200.))
                                .max_w_full()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(div().flex_1().min_w_0().child(self.login_pass.clone()))
                                .child(
                                    ui::icon_button(
                                        ("tracker-pass-eye", tracker as usize),
                                        if pass_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                        ButtonTone::Secondary,
                                        ui::ControlState::Normal,
                                    )
                                    .size(u(ui::CTRL_H))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(if pass_hidden { "Show secret" } else { "Hide secret" }.into())).into())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        pass_toggle.update(cx, |i, cx| {
                                            i.set_secret(!i.secret);
                                            cx.notify();
                                        });
                                        cx.notify();
                                    })),
                                ),
                        )
                        .when_some(help, |d, (url, lbl)| {
                            d.child(ui::action_button_compact(("tracker-help", tracker as usize), lbl, ButtonTone::Secondary).on_click(move |_, _, cx| cx.open_url(url)))
                        })
                        .child(
                            ui::action_button_compact(
                                "tracker-submit",
                                if waiting { "Signing in…" } else { "Sign in" },
                                ButtonTone::Primary,
                            )
                            .when(waiting, |b| b.opacity(0.6))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.signing_in.is_none() {
                                    this.password_sign_in(cx);
                                }
                            })),
                        )
                        .child(ui::action_button_compact("tracker-cancel", "Cancel", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            if this.signing_in.is_some() {
                                this.cancel_sign_in(cx);
                            } else {
                                this.login_open = None;
                                this.clear_login_inputs(cx);
                                cx.notify();
                            }
                        })))
                });
                div()
                    .w_full()
                    .child(
                        div()
                            .py(u(12.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(12.))
                            .child(logo)
                            .child(label(crate::track::name(tracker), ""))
                            .child(status(("tracker-status", tracker as usize), note, dot))
                            .child(button),
                    )
                    .children(form)
                    .into_any_element()
            })
            .collect();

        let tracking = div()
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(card(trackers))
            .when(!self.track_note.is_empty(), |d| d.child(note_line(&self.track_note)));

        let auto_link = self.toggle_row("alink-sw", "Auto-link tracker on add", "Open the tracking picker automatically when adding a new series to your library.", prefs.auto_link_tracker, |p, v| p.auto_link_tracker = v);
        let track_mark = self.toggle_row("tmark-sw", "Update tracker when marked read", "Push chapter progress to linked trackers when marking chapters read manually.", prefs.track_on_mark_read, |p, v| p.track_on_mark_read = v);
        let track_sync = self.toggle_row("ttwo-sw", "Two-way tracker sync", "Sync ahead progress from linked trackers into local read marks when refreshing or closing Tracking.", prefs.track_two_way_sync, |p, v| p.track_two_way_sync = v);

        let sh_kind = crate::selfhosted::ServerKind::from_key(&prefs.self_hosted_kind);
        let sh_busy = self.sh_test_task.is_some();
        let sh_hidden = self.sh_key_input.read(cx).secret;
        let sh_toggle = self.sh_key_input.clone();
        let selfhosted_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Self-hosted server", "Connection test for Komga, Kavita, or Suwayomi-Server (credentials stored encrypted on this PC). Full browsing and progress sync are not built yet."))
            .child(
                choice_group(
                    [crate::selfhosted::ServerKind::Komga, crate::selfhosted::ServerKind::Kavita, crate::selfhosted::ServerKind::Suwayomi]
                        .into_iter()
                        .map(|k| {
                            let store = self.store.clone();
                            choice_item(SharedString::from(format!("sh-kind-{}", k.key())), k.label(), sh_kind == k)
                                .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.self_hosted_kind = k.key().into())))
                                .into_any_element()
                        })
                        .collect(),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(div().w(u(260.)).max_w_full().child(self.sh_url_input.clone()))
                    .child(div().w(u(185.)).max_w_full().child(self.sh_user_input.clone()))
                    .child(
                        div()
                            .w(u(240.))
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .child(div().flex_1().min_w_0().child(self.sh_key_input.clone()))
                            .child(
                                ui::icon_button(
                                    "sh-key-eye",
                                    if sh_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                    ButtonTone::Secondary,
                                    ui::ControlState::Normal,
                                )
                                .size(u(ui::CTRL_H))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(if sh_hidden { "Show key" } else { "Hide key" }.into())).into())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    sh_toggle.update(cx, |i, cx| {
                                        i.set_secret(!i.secret);
                                        cx.notify();
                                    });
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(
                                ui::action_button("sh-test", if sh_busy { "Testing…" } else { "Test connection" }, ButtonTone::Primary)
                                    .when(sh_busy, |b| b.opacity(0.6))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.sh_test_task.is_none() {
                                            this.test_self_hosted(cx);
                                        }
                                    })),
                            )
                            .when(sh_busy, |d| {
                                d.child(
                                    ui::action_button("sh-test-cancel", "Cancel", ButtonTone::Secondary)
                                        .on_click(cx.listener(|this, _, _, cx| this.cancel_self_hosted_test(cx))),
                                )
                            }),
                    ),
            )
            .when(insecure_http_url(&self.sh_url_input.read(cx).text), |d| {
                d.child(self.insecure_http_banner(
                    "sh-allow-http",
                    "Warning: plain http:// sends credentials unencrypted outside localhost (blocked until opted in).",
                    prefs.allow_insecure_http,
                    cx,
                ))
            })
            .when(!self.sh_note.is_empty(), |d| d.child(note_line(&self.sh_note)));

        let md_busy = self.md_renew_task.is_some();
        let md_has_rt = !prefs.mangadex_refresh_token.trim().is_empty();
        let md_exp = prefs.mangadex_token_expires_at;
        let now = crate::store::now_ms();
        let (md_status_txt, md_status_dot) = if !md_has_rt {
            ("Not configured".to_string(), theme::faint())
        } else if md_exp > now {
            let mins = (md_exp - now) / 60_000;
            (format!("Active · expires in ~{mins}m"), theme::success())
        } else if md_exp > 0 {
            ("Token expired — renew now".to_string(), theme::warning())
        } else {
            ("Refresh token saved".to_string(), theme::muted())
        };
        let md_hidden = self.md_rt_input.read(cx).secret;
        let md_toggle = self.md_rt_input.clone();
        let md_clear_armed = self.confirm_md_clear;
        let mangadex_auth = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(label("MangaDex auto-renew auth", "Optional personal OAuth refresh token renewed at launch and before expiry (stored encrypted on this PC)."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(status("md-auth-status", md_status_txt, md_status_dot))
                    .child(
                        ui::action_button_compact("md-docs-link", "Setup guide", ButtonTone::Ghost)
                            .on_click(|_, _, cx| cx.open_url("https://api.mangadex.org/docs/02-authentication/personal-clients/")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(220.))
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .child(div().flex_1().min_w_0().child(self.md_rt_input.clone()))
                            .child(
                                ui::icon_button(
                                    "md-rt-eye",
                                    if md_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                    ButtonTone::Secondary,
                                    ui::ControlState::Normal,
                                )
                                .size(u(ui::CTRL_H))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(if md_hidden { "Show token" } else { "Hide token" }.into())).into())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    md_toggle.update(cx, |i, cx| {
                                        i.set_secret(!i.secret);
                                        cx.notify();
                                    });
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        ui::action_button_compact("md-renew-btn", if md_busy { "Renewing…" } else { "Renew now" }, ButtonTone::Secondary)
                            .when(md_busy, |b| b.opacity(0.6))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.md_renew_task.is_some() {
                                    return;
                                }
                                this.flush_pending_inputs(cx);
                                let Some(_md_guard) = crate::track::try_begin_mangadex_renew(crate::store::now_ms(), false) else {
                                    this.md_note = "A MangaDex token renewal is already running.".into();
                                    cx.notify();
                                    return;
                                };
                                let rt = this.store.read(cx).prefs().mangadex_refresh_token.clone();
                                let rt_sent = rt.clone();
                                this.md_note = "Renewing…".into();
                                cx.notify();
                                this.md_renew_task = Some(cx.spawn(async move |this, cx| {
                                    let _guard = _md_guard;
                                    let res = cx.background_executor().spawn(async move { crate::track::refresh_mangadex_auth(&rt) }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.md_renew_task = None;
                                        match res {
                                            Ok((access, new_rt, expires_at)) => {
                                                if this.store.read(cx).prefs().mangadex_refresh_token != rt_sent {
                                                    this.md_note = "Refresh token changed while renewing; ignored stale response.".into();
                                                } else {
                                                    this.store.update(cx, |s, cx| {
                                                        s.edit_prefs(cx, |p| {
                                                            p.mangadex_refresh_token = new_rt.clone();
                                                            p.mangadex_access_token = access;
                                                            p.mangadex_token_expires_at = expires_at;
                                                        })
                                                    });
                                                    if !this.md_rt_input.read(cx).is_composing() {
                                                        this.last_md_rt = new_rt.clone();
                                                        this.md_rt_input.update(cx, |i, cx| i.set_text(new_rt, cx));
                                                    }
                                                    cx.emit(SettingsEvent::ApplyNetwork);
                                                    let mins = ((expires_at - crate::store::now_ms()).max(0)) / 60_000;
                                                    this.md_note = format!("MangaDex token renewed (expires in ~{mins}m).");
                                                }
                                            }
                                            Err(e) => this.md_note = e,
                                        }
                                        cx.notify();
                                    });
                                }));
                            })),
                    )
                    .when(md_busy, |d| {
                        d.child(
                            ui::action_button_compact("md-renew-cancel", "Cancel", ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.md_renew_task = None;
                                    this.md_note = "Renewal canceled.".into();
                                    cx.notify();
                                })),
                        )
                    })
                    .when(md_has_rt && !md_busy, |d| {
                        d.child(
                            ui::confirm_button_compact("md-clear-btn", "Disconnect", ui::confirm_label("disconnect"), md_clear_armed)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.confirm_md_clear {
                                        this.clear_confirms();
                                        this.confirm_md_clear = true;
                                        this.arm_confirm_timer(cx);
                                        cx.notify();
                                        return;
                                    }
                                    this.confirm_md_clear = false;
                                    this.confirm_task = None;
                                    this.last_md_rt.clear();
                                    this.md_rt_input.update(cx, |i, cx| i.clear(cx));
                                    this.store.update(cx, |s, cx| {
                                        s.edit_prefs(cx, |p| {
                                            p.mangadex_refresh_token.clear();
                                            p.mangadex_access_token.clear();
                                            p.mangadex_token_expires_at = 0;
                                        })
                                    });
                                    cx.emit(SettingsEvent::ApplyNetwork);
                                    this.md_note = "MangaDex auth disconnected.".into();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!self.md_note.is_empty(), |d| d.child(note_line(&self.md_note)));

        let overview_card = {
            let s = self.store.read(cx);
            let active_trackers: Vec<i64> = crate::track::TRACKERS
                .into_iter()
                .filter(|t| crate::track::configured(*t))
                .collect();
            let signed_in_n = active_trackers.iter().filter(|t| s.login(**t).is_some()).count();
            let mut linked_series = 0usize;
            let mut total_links = 0usize;
            let mut by_tracker: Vec<(i64, usize)> = Vec::new();
            let mut bucket_counts = [0usize; 5]; // Reading, Completed, On hold, Dropped, Plan to read
            let mut score_sum = 0.0f64;
            let mut score_n = 0usize;
            for series in s.library() {
                if !s.is_visible(crate::store::Area::Library, series, false) {
                    continue;
                }
                let valid_tracks: Vec<&crate::store::Track> = series
                    .tracks
                    .iter()
                    .filter(|t| t.media_id > 0 && active_trackers.contains(&t.tracker))
                    .collect();
                if valid_tracks.is_empty() {
                    continue;
                }
                linked_series += 1;
                total_links += valid_tracks.len();
                for t in valid_tracks {
                    if let Some((_, c)) = by_tracker.iter_mut().find(|(id, _)| *id == t.tracker) {
                        *c += 1;
                    } else {
                        by_tracker.push((t.tracker, 1));
                    }
                    if let Some(b) = crate::track::status_bucket(t.tracker, t.status)
                        && (1..=5).contains(&b)
                    {
                        bucket_counts[(b - 1) as usize] += 1;
                    }
                    if t.score > 0.0 {
                        let scale_max = match t.tracker {
                            crate::track::ANILIST | crate::track::MANGABAKA => 100.0,
                            crate::track::KITSU => 20.0,
                            _ => 10.0,
                        };
                        score_sum += ((t.score as f64 / scale_max) * 10.0).clamp(0.0, 10.0);
                        score_n += 1;
                    }
                }
            }
            by_tracker.sort_by_key(|a| std::cmp::Reverse(a.1));
            let r_ov = crate::design::resolved();
            if signed_in_n == 0 && total_links == 0 {
                // Keep D3's calm signed-out card when no trackers are connected or linked.
                None
            } else {
                let avg_score = (score_n > 0).then(|| format!("{:.1}/10", score_sum / score_n as f64));
                let status_labels = ["Reading", "Completed", "On hold", "Dropped", "Plan to read"];
                let card = div()
                    .p(u(14.))
                    .rounded(u(r_ov.radii.card))
                    .bg(rgb(theme::surface()))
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
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(8.))
                                    .child(ui::section_label("CROSS-TRACKER OVERVIEW", Some(linked_series)))
                                    .child(ui::status_pill(
                                        format!("{signed_in_n} of {} connected", active_trackers.len()),
                                        if signed_in_n > 0 { ui::StatusTone::Ok } else { ui::StatusTone::Neutral },
                                    ))
                                    .when(total_links > 0, |d| {
                                        d.child(ui::status_pill(
                                            format!("{total_links} {}", if total_links == 1 { "link" } else { "links" }),
                                            ui::StatusTone::Accent,
                                        ))
                                    })
                                    .when_some(avg_score, |d, sc| {
                                        d.child(ui::status_pill(format!("Avg {sc}"), ui::StatusTone::Warn))
                                    }),
                            ),
                    )
                    .when(!by_tracker.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(u(6.))
                                .children(by_tracker.into_iter().map(|(tid, cnt)| {
                                    div()
                                        .px(u(8.))
                                        .py(u(3.))
                                        .rounded(u(r_ov.radii.badge))
                                        .bg(rgb(theme::panel_bg()))
                                        .when(r_ov.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                            b.border_1().border_color(ui::control_border_color(&r_ov))
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(u(5.))
                                        .child(div().text_size(u(11.5)).text_color(rgb(theme::body())).child(crate::track::name(tid)))
                                        .child(ui::badge_count(format!("{cnt}"), false))
                                })),
                        )
                    })
                    .when(bucket_counts.iter().any(|&n| n > 0), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(u(12.))
                                .children(status_labels.into_iter().zip(bucket_counts).filter(|(_, n)| *n > 0).map(|(lbl, n)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(u(4.))
                                        .text_size(u(11.5))
                                        .child(div().text_color(rgb(theme::muted())).child(lbl))
                                        .child(div().font_family(crate::fonts::mono()).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(format!("{n}")))
                                })),
                        )
                    });
                Some(ui::apply_surface_rim(card, &r_ov, r_ov.radii.card))
            }
        };
        let mut out = Vec::new();
        if let Some(ov) = overview_card {
            out.push(section("Overview", "Linked library entries across all configured trackers (respects Library visibility).", one(ov)));
        }
        out.extend([
            section("Tracking services", format!("Link a series from its page under Tracking. Chapters read in {} sync automatically. For MangaDex sign-in, see Source accounts below.", ui::APP_NAME), self.tracked_row(schema::ids::TRK_SERVICES, tracking)),
            section("Sync behavior", "", many(vec![
                self.tracked_row(schema::ids::TRK_AUTO_LINK, auto_link),
                self.tracked_row(schema::ids::TRK_MARK_READ, track_mark),
                self.tracked_row(schema::ids::TRK_TWO_WAY, track_sync),
            ])),
            section("Enhanced self-hosted tracking", "Preview — connection testing only; full Komga, Kavita, and Suwayomi-Server clients are not implemented yet.", one(self.tracked_row(schema::ids::TRK_SELF_HOSTED, selfhosted_card))),
            section("Source accounts", "", one(self.tracked_row(schema::ids::TRK_MANGADEX_RT, mangadex_auth))),
        ]);
        out
    }

}

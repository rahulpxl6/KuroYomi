use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 9: Security & privacy
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_security(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let pin_set = !prefs.privacy_pin_hash.is_empty();
        if self.hello_status.is_none() {
            self.hello_status = Some(crate::security::HelloAvailability::Checking);
            self.hello_check_task = Some(cx.spawn(async move |this, cx| {
                let av = cx.background_executor().spawn(async move { crate::security::hello_availability() }).await;
                let _ = this.update(cx, |this, cx| {
                    this.hello_check_task = None;
                    this.hello_status = Some(av);
                    cx.notify();
                });
            }));
        }
        let hello_av = self.hello_status.unwrap_or(crate::security::HelloAvailability::Checking);
        let idle_mins = prefs.app_lock_idle_mins;

        let pin_hidden = self.pin_input.read(cx).secret;
        let reauth_pin_hidden = self.reauth_pin.read(cx).secret;
        let reauth_panel = self.reauth_action.clone().map(|pending| {
            let remove_disarms = matches!(pending, PendingSecurityAction::RemovePin)
                && prefs.app_lock_enabled
                && !prefs.app_lock_hello;
            let hello_off_disarms = matches!(pending, PendingSecurityAction::SetAppLockHello(false))
                && prefs.app_lock_enabled
                && !pin_set;
            div()
                .w_full()
                .p(u(12.))
                .rounded(u(crate::design::resolved().radii.ctrl))
                .bg(rgb(theme::warning_wash()))
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(
                    div()
                        .text_size(u(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::warning()))
                        .child(format!("Verify your identity to {}", pending.label())),
                )
                .when(remove_disarms, |d| {
                    d.child(
                        div()
                            .text_size(u(12.))
                            .text_color(rgb(theme::muted()))
                            .child("Windows Hello is off, so removing your PIN will also turn off App Lock on launch."),
                    )
                })
                .when(hello_off_disarms, |d| {
                    d.child(
                        div()
                            .text_size(u(12.))
                            .text_color(rgb(theme::muted()))
                            .child("No PIN is set, so disabling Windows Hello will also turn off App Lock on launch."),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .when(pin_set, |row| {
                            row.child(div().w(u(190.)).max_w_full().child(self.reauth_pin.clone()))
                                .child(
                                    ui::icon_button(
                                        "reauth-pin-eye",
                                        if reauth_pin_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                        ButtonTone::Secondary,
                                        ui::ControlState::Normal,
                                    )
                                    .size(u(ui::CTRL_H))
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| crate::Tip(if reauth_pin_hidden { "Show PIN" } else { "Hide PIN" }.into())).into()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reauth_pin.update(cx, |i, cx| {
                                            i.set_secret(!i.secret);
                                            cx.notify();
                                        });
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    ui::action_button_compact("reauth-verify-pin", "Verify & apply", ButtonTone::Primary)
                                        .on_click(cx.listener(|this, _, _, cx| this.verify_reauth_with_pin(cx))),
                                )
                        })
                        .when(prefs.app_lock_hello, |row| {
                            row.child(
                                ui::action_button_compact("reauth-hello", "Use Windows Hello", ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let hwnd = crate::security::window_hwnd(window);
                                        this.verify_reauth_with_hello(hwnd, cx);
                                    })),
                            )
                        })
                        .child(
                            ui::action_button_compact("reauth-cancel", "Cancel", ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.reauth_busy {
                                        this.cancel_reauth(cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .when(!self.reauth_note.is_empty(), |d| d.child(note_line(&self.reauth_note)))
        });

        let lock_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(12.))
            .child(label(
                "App Lock, Privacy PIN & Windows Hello",
                "Protected local PIN, encrypted saved credentials, and biometric/PIN unlock.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(div().w(u(200.)).max_w_full().child(self.pin_input.clone()))
                    .child(
                        ui::icon_button(
                            "pin-input-eye",
                            if pin_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                            ButtonTone::Secondary,
                            ui::ControlState::Normal,
                        )
                        .size(u(ui::CTRL_H))
                        .tooltip(move |_, cx| {
                            cx.new(|_| crate::Tip(if pin_hidden { "Show PIN" } else { "Hide PIN" }.into())).into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pin_input.update(cx, |i, cx| {
                                i.set_secret(!i.secret);
                                cx.notify();
                            });
                            cx.notify();
                        })),
                    )
                    .child(ui::action_button_compact("pin-save", if pin_set { "Update PIN" } else { "Set PIN" }, ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.set_pin(cx))))
                    .children(pin_set.then(|| {
                        ui::action_button_compact("pin-clear", "Remove PIN", ButtonTone::Danger)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.request_security_action(PendingSecurityAction::RemovePin, cx);
                            }))
                    }))
                    .when(pin_set || prefs.app_lock_hello, |d| {
                        d.child(ui::action_button_compact("lock-now-btn", "Lock now", ButtonTone::Secondary).on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(SettingsEvent::LockApp);
                        })))
                    }),
            )
            .children(reauth_panel)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(ui::toggle_switch("app-lock-sw", prefs.app_lock_enabled, Some("Lock app on launch".into())).on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.store.read(cx).prefs().app_lock_enabled;
                        this.request_security_action(PendingSecurityAction::SetAppLockEnabled(next), cx);
                    })))
                    .child(ui::toggle_switch("app-hello-sw", prefs.app_lock_hello, Some("Use Windows Hello".into())).on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.store.read(cx).prefs().app_lock_hello;
                        this.request_security_action(PendingSecurityAction::SetAppLockHello(next), cx);
                    })))
                    .child(ui::action_button_compact("hello-test-btn", if self.hello_test_task.is_some() { "Checking…" } else { "Test Windows Hello" }, ButtonTone::Secondary)
                        .when(self.reauth_busy || self.hello_test_task.is_some(), |b| b.opacity(0.55))
                        .on_click(cx.listener(|this, _, window, cx| {
                        if this.reauth_busy || this.hello_test_task.is_some() {
                            return;
                        }
                        let hwnd = crate::security::window_hwnd(window);
                        this.hello_note = "Checking Windows Hello…".into();
                        cx.notify();
                        this.hello_test_task = Some(cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move {
                                crate::security::verify_windows_hello(&format!("Verify Windows Hello for {}", ui::APP_NAME), hwnd)
                            }).await;
                            let _ = this.update(cx, |this, cx| {
                                this.hello_test_task = None;
                                this.hello_note = match res {
                                    crate::security::HelloResult::Verified => "Windows Hello verified.".into(),
                                    crate::security::HelloResult::Cancelled => "Canceled.".into(),
                                    crate::security::HelloResult::Failed(e) => e,
                                };
                                cx.notify();
                            });
                        }));
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child("Auto-lock after idle:"))
                    .child(choice_group(
                        [(0u32, "Launch only"), (5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "60 min")]
                            .into_iter()
                            .map(|(m, lbl)| {
                                let store = self.store.clone();
                                choice_item(SharedString::from(format!("idle-lk-{m}")), lbl, idle_mins == m)
                                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_lock_idle_mins = m)))
                                    .into_any_element()
                            })
                            .collect(),
                    )),
            )
            .child(status("hello-status", hello_av.label(), if hello_av.is_available() { theme::success() } else { theme::faint() }).self_start())
            .when(!self.hello_note.is_empty(), |d| d.child(note_line(&self.hello_note)))
            .when(!self.pin_note.is_empty(), |d| d.child(note_line(&self.pin_note)));

        let incognito = self.toggle_row(
            "incog-sw",
            "Incognito mode",
            format!("Reading isn't saved to history, progress or trackers. Turns off when {} closes.", ui::APP_NAME),
            prefs.incognito,
            |p, v| p.incognito = v,
        );
        let cbz_set = !prefs.cbz_password.is_empty();
        let cbz_status = row(
            "CBZ archive encryption",
            if cbz_set {
                "AES-256 CBZ password is configured and encrypted on this PC."
            } else {
                "No CBZ archive password set. Configure one under Downloads / Location & format."
            },
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(status("cbz-status", if cbz_set { "Protected" } else { "Off" }, if cbz_set { theme::success() } else { theme::faint() }))
                .child(ui::action_button_compact("go-dl-cbz", "Configure", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.go_to(SettingsPage::Downloads, cx)))),
        );
        let redact_row = self.toggle_row(
            "redact-logs-sw",
            "Redact sensitive headers in logs",
            "Mask Authorization, Cookie, API keys and Bearer tokens in diagnostic errors.",
            !prefs.allow_unredacted_logs,
            |p, v| p.allow_unredacted_logs = !v,
        );
        let armed_cookies = self.confirm_maint == Some("cookies");
        let clearing_cookies = self.clearing_cookies;
        let clear_cookies_row = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(row(
                "Cookies & WebView data",
                "Clears source cookies, custom site settings, browser-only site records, network cache, and embedded browser data.",
                div().child(
                    ui::action_button_compact(
                        "clear-cookies-btn",
                        if clearing_cookies {
                            "Clearing…"
                        } else if armed_cookies {
                            "Confirm clear?"
                        } else {
                            "Clear cookies"
                        },
                        if armed_cookies && !clearing_cookies { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.clearing_cookies || this.storage_clear_task.is_some() {
                            this.cookie_note = "Wait for the active storage cleanup to finish.".into();
                            return cx.notify();
                        }
                        if this.confirm_maint != Some("cookies") {
                            this.clear_confirms();
                            this.confirm_maint = Some("cookies");
                            this.arm_confirm_timer(cx);
                            return cx.notify();
                        }
                        this.confirm_maint = None;
                        this.confirm_task = None;
                        this.clearing_cookies = true;
                        this.cookie_note = "Clearing cookies & WebView data…".into();
                        this.invalidate_storage();
                        cx.emit(SettingsEvent::ClearHostCookies);
                        cx.notify();
                    })),
                ),
            ))
            .when(!self.cookie_note.is_empty(), |d| {
                d.pb(u(10.)).child(note_line(&self.cookie_note))
            });

        let dpapi_keys = self.store.read(cx).preserved_dpapi_keys();
        let mut sections = vec![
            section("App lock & Windows Hello", "", one(self.tracked_row(schema::ids::SEC_LOCK, lock_card))),
            section("Privacy", "", many(vec![
                self.tracked_row(schema::ids::SEC_INCOGNITO, incognito),
                self.tracked_row(schema::ids::SEC_CBZ_ENC, cbz_status),
                self.tracked_row(schema::ids::SEC_REDACT_LOGS, redact_row),
                self.tracked_row(schema::ids::SEC_COOKIES, clear_cookies_row),
            ])),
        ];
        if !dpapi_keys.is_empty() {
            let confirm_all = self.confirm_secret.as_deref() == Some("sec-all");
            let sec_card = div()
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
                            "Unreadable saved credentials",
                            "These saved entries could not be unlocked on this Windows account. They are kept safely until you re-enter or clear them.",
                        ))
                        .child(
                            ui::action_button_compact(
                                "sec-clear-all",
                                if confirm_all { "Confirm clear all?" } else { "Clear all" },
                                if confirm_all { ButtonTone::DangerSolid } else { ButtonTone::Danger },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_secret.as_deref() != Some("sec-all") {
                                    this.clear_confirms();
                                    this.confirm_secret = Some("sec-all".into());
                                    this.arm_confirm_timer(cx);
                                    return cx.notify();
                                }
                                this.confirm_secret = None;
                                this.confirm_task = None;
                                this.secret_note = match this.store.update(cx, |s, cx| {
                                    s.clear_all_preserved(crate::store::PreservedKind::Secrets, cx)
                                }) {
                                    Ok(()) => "Cleared all unreadable encrypted entries.".into(),
                                    Err(e) => format!("Failed to clear entries: {e}"),
                                };
                                cx.notify();
                            })),
                        ),
                )
                .children(dpapi_keys.into_iter().map(|key| {
                    let confirm_key = format!("sec:{key}");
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
                            let lbl_id = SharedString::from(format!("sec-lbl-{key}"));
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
                                SharedString::from(format!("sec-clear-one-{key}")),
                                if armed { "Confirm clear?" } else { "Clear entry" },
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
                                this.secret_note = match this.store.update(cx, |s, cx| s.clear_preserved_secret(&key, cx)) {
                                    Ok(()) => format!("Cleared {}.", crate::store::preserved_label(&key)),
                                    Err(e) => format!("Failed to clear entry: {e}"),
                                };
                                cx.notify();
                            })),
                        )
                }))
                .when(!self.secret_note.is_empty(), |d| d.child(note_line(&self.secret_note)));
            sections.push(section("Stored secret recovery", "", one(sec_card)));
        } else if !self.secret_note.is_empty() {
            sections.push(section("Stored secret recovery", "", one(div().py(u(10.)).child(note_line(&self.secret_note)))));
        }
        sections
    }

}

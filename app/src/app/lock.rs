//! App Lock helpers, PIN / Windows Hello unlock flows, backoff, and lock overlay.

use super::*;

pub(super) fn can_lock_app(pin_hash: &str, hello_enabled: bool) -> bool {
    !pin_hash.is_empty() || hello_enabled
}

pub(crate) fn lock_backoff_secs(failures: u32) -> u64 {
    if failures < 4 {
        0
    } else {
        (5u64.saturating_mul(1u64 << (failures - 4).min(6))).min(300)
    }
}

impl Root {
    pub(super) fn enter_lock(&mut self, cx: &mut Context<Self>) {
        self.locked = true;
        self.pending_lock_focus = true;
        self.lock_err.clear();
        let (failures, retry_at_ms) = self.store.read(cx).lock_state();
        self.lock_failures = failures;
        self.lock_retry_at = if retry_at_ms > 0 {
            let rem_ms = retry_at_ms.saturating_sub(store::now_ms()).clamp(0, 300_000) as u64;
            if rem_ms > 0 {
                let secs = rem_ms.div_ceil(1000);
                self.lock_err = format!("Too many wrong attempts. Try again in {secs}s.");
                Some(std::time::Instant::now() + std::time::Duration::from_millis(rem_ms))
            } else {
                None
            }
        } else {
            None
        };
        if self.lock_retry_at.is_some() {
            self.start_lock_backoff_ticker(cx);
        }
        crate::discord::clear();
        if let Some((reader, _)) = self.reader.as_ref() {
            reader.update(cx, |r, _| r.pause_auto_scroll());
        }
        if let Some(check) = self.check.as_ref() {
            check.update(cx, |c, _| c.set_locked_hidden(true));
        }
        if let Some((_, check, _)) = self.ext_check.as_ref() {
            check.update(cx, |c, _| c.set_locked_hidden(true));
        }
        self.library.update(cx, |l, cx| l.set_locked(true, cx));
        cx.notify();
    }

    pub(super) fn finish_unlock(&mut self, cx: &mut Context<Self>) {
        self.locked = false;
        self.pending_lock_focus = false;
        self.lock_hello_waiting = false;
        self.lock_show_pin_a = false;
        self.lock_failures = 0;
        self.lock_retry_at = None;
        self.lock_backoff_task = None;
        self.store.update(cx, |s, _| s.set_lock_state(0, 0));
        self.lock_err.clear();
        self.last_activity = std::time::Instant::now();
        note_activity();
        self.lock_pin.update(cx, |i, cx| i.clear(cx));
        if let Some(check) = self.check.as_ref() {
            check.update(cx, |c, _| c.set_locked_hidden(false));
        }
        if let Some((_, check, _)) = self.ext_check.as_ref() {
            check.update(cx, |c, _| c.set_locked_hidden(false));
        }
        self.library.update(cx, |l, cx| l.set_locked(false, cx));
        cx.notify();
    }

    pub(super) fn unlock_with_pin(&mut self, cx: &mut Context<Self>) {
        if self.lock_busy {
            return;
        }
        if let Some(until) = self.lock_retry_at {
            if let Some(rem) = until.checked_duration_since(std::time::Instant::now()) {
                let secs = rem.as_secs().max(1);
                self.lock_err = format!("Too many wrong attempts. Try again in {secs}s.");
                self.start_lock_backoff_ticker(cx);
                return cx.notify();
            }
            self.lock_retry_at = None;
            self.lock_backoff_task = None;
        }
        let entered = self.lock_pin.read(cx).text.clone();
        if entered.trim().is_empty() {
            self.lock_err = "Enter your PIN.".into();
            return cx.notify();
        }
        let expected = self.store.read(cx).prefs().privacy_pin_hash.clone();
        self.lock_busy = true;
        self.lock_hello_waiting = false;
        self.lock_err = "Verifying…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (ok, upgraded) = cx
                .background_executor()
                .spawn(async move {
                    let (ok, needs_rehash) = store::verify_pin(&entered, &expected);
                    let upgraded = (ok && needs_rehash).then(|| security::try_pin_hash(&entered).ok()).flatten();
                    (ok, upgraded)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.lock_busy = false;
                if !this.locked {
                    return;
                }
                if ok {
                    if let Some(hash) = upgraded {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash = hash));
                    }
                    this.finish_unlock(cx);
                } else {
                    this.lock_failures = this.lock_failures.saturating_add(1);
                    let wait = lock_backoff_secs(this.lock_failures);
                    let retry_at_ms = if wait > 0 {
                        this.lock_retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(wait));
                        this.lock_err = format!("Incorrect PIN. Try again in {wait}s.");
                        this.start_lock_backoff_ticker(cx);
                        store::now_ms().saturating_add((wait * 1000) as i64)
                    } else {
                        this.lock_retry_at = None;
                        this.lock_err = "Incorrect PIN.".into();
                        0
                    };
                    let failures = this.lock_failures;
                    this.store.update(cx, |s, _| s.set_lock_state(failures, retry_at_ms));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_lock_backoff_ticker(&mut self, cx: &mut Context<Self>) {
        self.lock_backoff_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let keep = this
                    .update(cx, |this, cx| {
                        if !this.locked {
                            this.lock_backoff_task = None;
                            return false;
                        }
                        if let Some(until) = this.lock_retry_at {
                            if let Some(rem) = until.checked_duration_since(std::time::Instant::now()) {
                                let secs = rem.as_secs().max(1);
                                this.lock_err = format!("Too many wrong attempts. Try again in {secs}s.");
                                cx.notify();
                                return true;
                            }
                            this.lock_retry_at = None;
                            this.lock_err.clear();
                            cx.notify();
                        }
                        this.lock_backoff_task = None;
                        false
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    pub(super) fn unlock_with_hello(&mut self, hwnd: Option<isize>, cx: &mut Context<Self>) {
        if !self.locked || self.lock_busy {
            return;
        }
        self.lock_busy = true;
        self.lock_hello_waiting = true;
        self.lock_err = "Waiting for Windows Hello…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { security::verify_windows_hello("Unlock KuroYomi library", hwnd) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.lock_busy = false;
                this.lock_hello_waiting = false;
                if !this.locked {
                    return;
                }
                match res {
                    security::HelloResult::Verified => this.finish_unlock(cx),
                    security::HelloResult::Cancelled => this.lock_err.clear(),
                    security::HelloResult::Failed(e) => this.lock_err = e,
                }
                cx.notify();
            });
        })
        .detach();
    }


    pub(crate) fn lock_if_configured(&mut self, cx: &mut Context<Self>) {
        let p = self.store.read(cx).prefs();
        if can_lock_app(&p.privacy_pin_hash, p.app_lock_hello) {
            self.enter_lock(cx);
        }
    }


    pub(super) fn lock_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        if !self.locked {
            return None;
        }
        let d = design::resolved();
        let variant = d.families.applock;
        let show_brand = d.lock_show_brand;
        let show_counts = d.lock_show_counts;
        let stealth = !show_brand;
        let (hello_on, has_pin, series_count) = {
            let store = self.store.read(cx);
            let p = store.prefs();
            let count = if show_counts {
                store
                    .library()
                    .into_iter()
                    .filter(|s| store.is_visible(store::Area::Library, s, false))
                    .count()
            } else {
                0
            };
            (p.app_lock_hello, !p.privacy_pin_hash.is_empty(), count)
        };
        let pin_hidden = self.lock_pin.read(cx).secret;
        let pin_len = self.lock_pin.read(cx).text.chars().filter(|c| !c.is_whitespace()).count();
        let dot_slots = pin_len.clamp(4, 10);
        let pin_focus_variant = variant == design::Variant::B;
        let backing_off = self.lock_retry_at.is_some_and(|u| u > std::time::Instant::now());
        // `#22 A/D` highlight Hello; `Current`, `#22 B`, and `#22 C` highlight PIN (matching Studio preview).
        let hello_primary = hello_on && (!has_pin || matches!(variant, design::Variant::A | design::Variant::D));
        let show_dots = has_pin && pin_hidden && (variant != design::Variant::A || self.lock_show_pin_a);
        let dot_size = if pin_focus_variant { 12. } else { 9. };
        let dot_gap = if pin_focus_variant { 10. } else { 8. };
        let subtitle = if stealth {
            "Enter credentials to unlock."
        } else {
            match (hello_on, has_pin) {
                (true, true) => "Verify with Windows Hello or enter your PIN to unlock your library.",
                (true, false) => "Verify with Windows Hello to unlock your library.",
                (false, true) => "Enter your PIN to unlock your library.",
                (false, false) => "App is locked.",
            }
        };
        let count_line = show_counts.then(|| {
            if series_count == 1 {
                "1 series".to_string()
            } else {
                format!("{series_count} series")
            }
        });
        let status_dot = if self.lock_busy { theme::warning() } else { theme::danger() };
        let pin_row = has_pin.then(|| {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().flex_1().min_w_0().child(self.lock_pin.clone()))
                .child(
                    ui::icon_button(
                        "lock-pin-eye",
                        if pin_hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                        ui::ButtonTone::Secondary,
                        ui::ControlState::Normal,
                    )
                    .size(u(ui::CTRL_H))
                    .tooltip(move |_, cx| {
                        cx.new(|_| crate::Tip(if pin_hidden { "Show PIN" } else { "Hide PIN" }.into())).into()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lock_pin.update(cx, |i, cx| {
                            i.set_secret(!i.secret);
                            cx.notify();
                        });
                        cx.notify();
                    })),
                )
        });
        let hello_btn = hello_on.then(|| {
            ui::action_button(
                "lock-hello",
                if self.lock_hello_waiting {
                    "Waiting for Windows Hello…"
                } else if has_pin && !hello_primary {
                    "Use Windows Hello"
                } else {
                    "Unlock with Windows Hello"
                },
                if hello_primary { ui::ButtonTone::Primary } else { ui::ButtonTone::Secondary },
            )
            .w_full()
            .h(u(38.))
            .when(self.lock_busy, |b| b.opacity(0.6))
            .on_click(cx.listener(|this, _, window, cx| {
                let hwnd = security::window_hwnd(window);
                this.unlock_with_hello(hwnd, cx);
            }))
        });
        let pin_btn = has_pin.then(|| {
            ui::action_button(
                "lock-unlock",
                if hello_primary { "Unlock with PIN" } else { "Unlock" },
                if hello_primary { ui::ButtonTone::Secondary } else { ui::ButtonTone::Primary },
            )
            .w_full()
            .h(u(38.))
            .when(self.lock_busy || backing_off, |b| b.opacity(0.55))
            .on_click(cx.listener(|this, _, _, cx| this.unlock_with_pin(cx)))
        });
        let pad_locked = self.lock_busy || backing_off;
        let keypad_3x4 = (pin_focus_variant && has_pin).then(|| {
            type KeyAct = Box<dyn Fn(&mut Root, &mut Window, &mut Context<Root>)>;
            let key_btn = |id: SharedString, lbl: &'static str, allow_during_backoff: bool, on_act: KeyAct| {
                let disabled = self.lock_busy || (backing_off && !allow_during_backoff);
                ui::action_button_compact(id, lbl, ui::ButtonTone::Secondary)
                    .flex_1()
                    .h(u(38.))
                    .justify_center()
                    .font_family(fonts::mono())
                    .text_size(u(14.))
                    .when(disabled, |b| b.opacity(0.5))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.lock_busy
                            || (!allow_during_backoff
                                && this.lock_retry_at.is_some_and(|u| u > std::time::Instant::now()))
                        {
                            return;
                        }
                        on_act(this, window, cx);
                    }))
            };
            let digit_row = |ds: [&'static str; 3]| {
                div().w_full().flex().gap(u(6.)).children(ds.into_iter().map(|dig| {
                    key_btn(
                        SharedString::from(format!("lock-pad-{dig}")),
                        dig,
                        false,
                        Box::new(move |this, _, cx| {
                            this.lock_pin.update(cx, |i, cx| {
                                if i.text.chars().filter(|c| !c.is_whitespace()).count() < 10 {
                                    i.set_text(format!("{}{dig}", i.text), cx);
                                }
                            });
                            cx.notify();
                        }),
                    )
                }))
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(digit_row(["1", "2", "3"]))
                .child(digit_row(["4", "5", "6"]))
                .child(digit_row(["7", "8", "9"]))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap(u(6.))
                        .child(if hello_on {
                            key_btn(
                                "lock-pad-hello".into(),
                                "Hello",
                                true,
                                Box::new(|this, window, cx| {
                                    let hwnd = security::window_hwnd(window);
                                    this.unlock_with_hello(hwnd, cx);
                                }),
                            )
                        } else {
                            key_btn(
                                "lock-pad-clear".into(),
                                "Clear",
                                true,
                                Box::new(|this, _, cx| {
                                    this.lock_pin.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                }),
                            )
                        })
                        .child(key_btn(
                            "lock-pad-0".into(),
                            "0",
                            false,
                            Box::new(|this, _, cx| {
                                this.lock_pin.update(cx, |i, cx| {
                                    if i.text.chars().filter(|c| !c.is_whitespace()).count() < 10 {
                                        i.set_text(format!("{}0", i.text), cx);
                                    }
                                });
                                cx.notify();
                            }),
                        ))
                        .child(
                            ui::action_button_compact("lock-pad-bk", "", ui::ButtonTone::Secondary)
                                .flex_1()
                                .h(u(38.))
                                .justify_center()
                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Backspace".into())).into())
                                .when(self.lock_busy, |b| b.opacity(0.5))
                                .child(
                                    gpui::svg()
                                        .path("icons/backspace.svg")
                                        .size(u(16.))
                                        .text_color(rgb(theme::body())),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.lock_busy {
                                        return;
                                    }
                                    this.lock_pin.update(cx, |i, cx| {
                                        let mut s = i.text.clone();
                                        s.pop();
                                        i.set_text(s, cx);
                                    });
                                    cx.notify();
                                })),
                        ),
                )
        });
        let _ = pad_locked;
        let or_divider = (hello_on && has_pin).then(|| {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(div().flex_1().h(u(1.)).bg(rgb(theme::rule())))
                .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("OR"))
                .child(div().flex_1().h(u(1.)).bg(rgb(theme::rule())))
        });
        Some(
            div()
                .id("app-lock-overlay")
                .occlude()
                .absolute()
                .inset_0()
                .bg(rgb(theme::bg()))
                .overflow_y_scroll()
                .child(
                    div()
                        .w_full()
                        .min_h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(u(24.))
                        .child(
                            ui::app_lock_card(&d)
                        // Emblem + title + status badge + optional count (hidden in stealth mode).
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(u(10.))
                                .when(show_brand, |col| {
                                    col.child(
                                        gpui::img(app_icon::active_image(app_icon::phys_px(64., window)))
                                            .flex_none()
                                            .size(u(64.)),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_center()
                                        .gap(u(8.))
                                        .child(
                                            div()
                                                .font_family(fonts::display())
                                                .text_size(u(if show_brand { 26. } else { 22. }))
                                                .font_weight(FontWeight::EXTRA_BOLD)
                                                .text_color(rgb(if show_brand { theme::text() } else { theme::muted() }))
                                                .child(if show_brand { ui::APP_NAME_UPPER } else { "LOCKED" }),
                                        )
                                        .when(show_brand, |row| row.child(ui::status_pill("LOCKED", ui::StatusTone::Neutral))),
                                )
                                .when_some(count_line, |col, txt| {
                                    col.child(
                                        div()
                                            .font_family(fonts::mono())
                                            .text_size(u(11.))
                                            .text_color(rgb(theme::faint()))
                                            .child(txt),
                                    )
                                })
                                .child(
                                    div()
                                        .max_w(u(320.))
                                        .text_center()
                                        .text_size(u(12.5))
                                        .text_color(rgb(theme::muted()))
                                        .child(subtitle),
                                )
                                .when(show_dots, |col| {
                                    col.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(dot_gap))
                                            .pt(u(2.))
                                            .children((0..dot_slots).map(|i| {
                                                let filled = i < pin_len;
                                                div()
                                                    .size(u(dot_size))
                                                    .rounded(u(d.radii.pill))
                                                    .bg(rgb(if filled { theme::accent() } else { theme::surface() }))
                                                    .when(!filled && d.edge_style != design::EdgeStyle::SolidFill, |dot| dot.border_1().border_color(theme::rim_strong()))
                                            })),
                                    )
                                }),
                        )
                        // Compact status / backoff feedback pill.
                        .when(!self.lock_err.is_empty(), |box_| {
                            box_.child(
                                div()
                                    .w_full()
                                    .px(u(12.))
                                    .py(u(8.))
                                    .rounded(u(d.radii.ctrl))
                                    .bg(rgb(if self.lock_busy {
                                        theme::surface()
                                    } else {
                                        theme::danger_wash()
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(u(8.))
                                    .text_size(u(12.5))
                                    .text_color(rgb(if self.lock_busy { theme::muted() } else { theme::danger_text() }))
                                    .child(div().flex_none().size(u(6.)).rounded(u(d.radii.pill)).bg(rgb(status_dot)))
                                    .child(div().flex_1().min_w_0().text_center().child(self.lock_err.clone())),
                            )
                        })
                        // Actions: Hello Primary first in `#22 A/D`, PIN (+ 3×4 keypad in `B`) first in `Current/B/C`.
                        .child({
                            let actions = div().w_full().flex().flex_col().gap(u(10.));
                            if variant == design::Variant::A && hello_primary && has_pin && !self.lock_show_pin_a {
                                actions
                                    .children(hello_btn)
                                    .child(
                                        ui::action_button_compact("lock-use-pin-a", "Use PIN instead", ui::ButtonTone::Ghost)
                                            .w_full()
                                            .justify_center()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.lock_show_pin_a = true;
                                                this.lock_pin.update(cx, |i, cx| i.focus(window, cx));
                                                cx.notify();
                                            })),
                                    )
                            } else if hello_primary {
                                actions
                                    .children(hello_btn)
                                    .children(or_divider)
                                    .children(pin_row)
                                    .children(pin_btn)
                            } else {
                                actions
                                    .children(pin_row)
                                    .children(keypad_3x4)
                                    .children(pin_btn)
                                    .children(or_divider)
                                    .children(hello_btn)
                            }
                        })
                        // Footer hint + stealth mode toggle.
                        .child(
                            div()
                                .w_full()
                                .pt(u(4.))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(
                                    div()
                                        .font_family(fonts::mono())
                                        .text_size(u(11.))
                                        .text_color(rgb(theme::faint()))
                                        .child(if has_pin { "Enter to unlock" } else { "Biometric or Windows PIN" }),
                                )
                                .when(stealth || variant != design::Variant::Current, |row| {
                                    row.child(
                                        ui::filter_chip_compact(
                                            "lock-stealth",
                                            if stealth { "Privacy mode on" } else { "Privacy mode" },
                                            stealth,
                                        )
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| crate::Tip(if stealth {
                                                "Shows neutral lock screen without app branding or counts"
                                            } else {
                                                "Hide app branding and library counts while locked"
                                            }.into())).into()
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if design::last_fatal() {
                                                this.show_toast(
                                                    "Saved style settings have an error — reset defaults in Settings > Design Studio first.".into(),
                                                    true,
                                                    cx,
                                                );
                                                return;
                                            }
                                            let mut spec = (*design::current()).clone();
                                            if stealth {
                                                spec.overrides.app_lock_stealth = false;
                                                if spec.families.applock == design::Variant::C {
                                                    spec.families.applock = design::Variant::D;
                                                }
                                            } else {
                                                spec.overrides.app_lock_stealth = true;
                                            }
                                            this.store.update(cx, |s, cx| s.set_design_spec(spec, true, cx));
                                            cx.refresh_windows();
                                        })),
                                    )
                                }),
                        ),
                ),
            ),
        )
    }
}

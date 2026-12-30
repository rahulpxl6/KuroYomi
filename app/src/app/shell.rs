//! Top-level window `Render` implementation, Browse/Downloads sub-shells, and page layout.

use super::*;

impl Root {
    fn browse_shell(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.browse_sub == BrowseSub::Sources && self.browse_in_source {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .px(u(ui::PAGE_PAD))
                        .pt(u(16.))
                        .flex()
                        .items_center()
                        .child(
                            ui::action_button("back-to-sources", "← Sources", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                this.browse.update(cx, |b, cx| {
                                    let _ = b.close_overlay(cx);
                                });
                                this.browse_in_source = false;
                                cx.notify();
                            })),
                        ),
                )
                .child(div().flex_1().min_h_0().child(self.browse.clone()))
                .into_any_element();
        }
        let ext_updates = self.registry.read(cx).visible_update_count(self.store.read(cx));
        let note = match self.browse_sub {
            BrowseSub::Sources => format!("{} sources", self.registry.read(cx).browsable(self.store.read(cx)).len()),
            BrowseSub::Extensions if ext_updates == 1 => "1 update".into(),
            BrowseSub::Extensions if ext_updates > 1 => format!("{ext_updates} updates"),
            BrowseSub::Extensions => format!("{} installed", self.registry.read(cx).installed.len()),
            BrowseSub::Migrate => "select a source".into(),
        };
        let body: AnyElement = match self.browse_sub {
            BrowseSub::Sources | BrowseSub::Migrate => self.sources_view.clone().into_any_element(),
            BrowseSub::Extensions => self.catalog.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
        };
        let mut actions = vec![
            self.browse_tabs
                .render("browse-hub-tabs", cx.listener(|this, i: &usize, window, cx| {
                    this.browse_tabs.pick(*i);
                    this.browse_in_source = false;
                    let sub = [BrowseSub::Sources, BrowseSub::Extensions, BrowseSub::Migrate][*i];
                    this.browse_sub = sub;
                    this.sources_view.update(cx, |s, cx| s.set_migrate_mode(sub == BrowseSub::Migrate, cx));
                    if sub == BrowseSub::Extensions {
                        this.show(Tab::Extensions, window, cx);
                    } else {
                        cx.notify();
                    }
                }))
                .into_any_element(),
        ];
        if ext_updates > 0 && self.browse_sub != BrowseSub::Extensions {
            actions.push(
                div()
                    .id("browse-ext-updates")
                    .cursor_pointer()
                    .tooltip(|_, cx| cx.new(|_| Tip("Open Extensions to update".into())).into())
                    .child(ui::status_pill(
                        format!("{ext_updates} ext {}", if ext_updates == 1 { "update" } else { "updates" }),
                        ui::StatusTone::Accent,
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.show(Tab::Extensions, window, cx)))
                    .into_any_element(),
            );
        }
        let d_spec = design::resolved();
        actions.push(
            ui::apply_overlay_rim_stateful(
                div()
                    .id("browse-global-search")
                    .max_w_full()
                    .h(u(ui::CTRL_H))
                    .px(u(14.))
                    .rounded(u(d_spec.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .cursor_pointer()
                    .text_size(u(13.))
                    .text_color(rgb(theme::muted()))
                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                    .child(search_icon())
                    .child(div().min_w_0().truncate().child("Search all sources…"))
                    .child(ui::kbd(ui::shortcut_label(&[ui::ShortcutMod::CmdOrCtrl, ui::ShortcutMod::Shift], "F")))
                    .on_click(cx.listener(|this, _, window, cx| this.show(Tab::Search, window, cx))),
                &d_spec,
            )
            .into_any_element(),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(u(ui::PAGE_PAD))
                    .pt(u(ui::TOP_PAD))
                    .child(ui::page_header_bar("Browse", None, Some(note.into()), actions)),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }


    fn downloads_shell(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (active, failed) = downloads::get(cx).read(cx).counts();
        let note = match (self.downloads_sub, active, failed) {
            (DownloadsSub::Queue, 0, 0) => "nothing queued".into(),
            (DownloadsSub::Queue, a, 0) => format!("{a} in queue"),
            (DownloadsSub::Queue, a, f) => format!("{a} in queue · {f} failed"),
            (DownloadsSub::Downloaded, _, _) => "offline library".into(),
        };
        let body: AnyElement = match self.downloads_sub {
            DownloadsSub::Queue => downloads::get(cx).into_any_element(),
            DownloadsSub::Downloaded => self.saved.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
        };
        let tabs = self
            .downloads_tabs
            .render("downloads-hub-tabs", cx.listener(|this, i: &usize, window, cx| {
                this.downloads_tabs.pick(*i);
                this.show(if *i == 0 { Tab::Downloads } else { Tab::Saved }, window, cx);
            }))
            .into_any_element();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(u(ui::PAGE_PAD))
                    .pt(u(ui::TOP_PAD))
                    .child(ui::page_header_bar(
                        "Downloads",
                        (failed > 0).then(|| (format!("{failed} failed").into(), ui::StatusTone::Danger)),
                        Some(note.into()),
                        vec![tabs],
                    )),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        set_scale_factor(window.scale_factor());
        app_icon::drain_dropped_images(window, cx);
        drain_pending_image_drops(window, cx);
        let stealth_lock = self.locked && !design::resolved().lock_show_brand;
        if self.stealth_chrome_applied != Some(stealth_lock) {
            self.stealth_chrome_applied = Some(stealth_lock);
            if stealth_lock {
                window.set_window_title("Locked");
                app_icon::apply_neutral_to_window(window);
            } else {
                window.set_window_title(ui::APP_NAME);
                app_icon::apply_to_window(window);
            }
        }
        let title = if self.locked {
            if design::resolved().lock_show_brand {
                "Locked".into()
            } else {
                String::new()
            }
        } else if let Some((r, _)) = self.reader.as_ref() {
            r.read(cx).window_title(cx)
        } else {
            match self.tab {
                Tab::Library | Tab::Updates => self.library.read(cx).breadcrumb_label(cx),
                Tab::Downloads if self.downloads_sub == DownloadsSub::Downloaded => "Downloads · Offline".into(),
                Tab::Downloads => "Downloads · Queue".into(),
                Tab::Saved => "Downloads · Offline".into(),
                Tab::Browse if self.browse_in_source => self
                    .browse
                    .read(cx)
                    .source_name()
                    .map(|n| format!("Browse · {n}"))
                    .unwrap_or_else(|| "Browse · Sources".into()),
                Tab::Browse if self.browse_sub == BrowseSub::Extensions => "Browse · Extensions".into(),
                Tab::Browse if self.browse_sub == BrowseSub::Migrate => "Browse · Migrate".into(),
                Tab::Browse => "Browse · Sources".into(),
                Tab::Extensions => "Browse · Extensions".into(),
                Tab::Settings => self
                    .settings
                    .as_ref()
                    .map(|s| s.read(cx).breadcrumb_label())
                    .unwrap_or_else(|| "Settings".into()),
                other => other.label().to_string(),
            }
        };
        let page = self.page(window, cx);
        titlebar::wrap_with_title_stealth(page, (!title.is_empty()).then_some(title.as_str()), stealth_lock, window)
    }
}

impl Root {
    pub(crate) fn close_top_overlay(&mut self, from_escape: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.check.is_some() {
            self.check = None;
            self.check_sub = None;
            cx.notify();
            return true;
        }
        if self.ext_check.is_some() {
            cx.defer(webviews::cancel_shown);
            return true;
        }
        if let Some((reader, _)) = self.reader.as_ref().map(|(r, s)| (r.clone(), s)) {
            if !reader.update(cx, |r, cx| r.close_top_overlay(window, cx)) {
                self.close_reader(window, cx);
            }
            return true;
        }
        if self.pin_menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return true;
        }
        if let Some(es) = self.ext_settings.as_ref().map(|(v, _)| v.clone()) {
            es.update(cx, |v, cx| v.close_with_flush(cx));
            return true;
        }
        if self.shortcuts_open {
            self.shortcuts_open = false;
            cx.notify();
            return true;
        }
        if self.menu.read(cx).is_open() {
            self.menu.update(cx, |m, cx| m.close(cx));
            return true;
        }
        if let Some(mig) = self.migrate.as_ref().map(|(m, _)| m.clone()) {
            mig.update(cx, |m, cx| {
                if !m.close_overlay(cx) {
                    m.cancel(cx);
                }
            });
            return true;
        }
        if let Some(manga) = self.manga.as_ref().map(|(m, _)| m.clone()) {
            if !manga.update(cx, |m, cx| m.close_overlay(cx)) {
                if self.panel_expanded {
                    self.panel_expanded = false;
                    manga.update(cx, |mv, cx| {
                        mv.expanded = false;
                        cx.notify();
                    });
                    self.panel_moves += 1;
                    cx.notify();
                } else {
                    self.close_manga(cx);
                }
            }
            return true;
        }
        if (matches!(self.tab, Tab::Library | Tab::Updates) && self.library.update(cx, |l, cx| l.close_errors(cx)))
            || (matches!(self.tab, Tab::Browse) && !self.browse_in_source && matches!(self.browse_sub, BrowseSub::Sources | BrowseSub::Migrate) && self.sources_view.update(cx, |s, cx| s.close_overlay(cx)))
            || (matches!(self.tab, Tab::Browse) && self.browse_in_source && self.browse.update(cx, |b, cx| b.close_overlay(cx)))
            || (matches!(self.tab, Tab::Browse) && !self.browse_in_source && self.browse_sub == BrowseSub::Extensions && self.catalog.as_ref().is_some_and(|c| c.update(cx, |c, cx| c.close_overlay(cx))))
            || (matches!(self.tab, Tab::Search) && self.global.update(cx, |g, cx| g.close_overlay(cx)))
            || (matches!(self.tab, Tab::Settings) && self.settings.as_ref().is_some_and(|s| s.update(cx, |s, cx| s.close_overlay(cx))))
        {
            return true;
        }
        if from_escape && !cfg!(target_os = "macos") && window.is_fullscreen() && !self.checking(cx) {
            // macOS handles Escape out of fullscreen natively.
            window.toggle_fullscreen();
            return true;
        }
        false
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        window.set_rem_size(u(16.));
        if self.locked && self.pending_lock_focus {
            self.pending_lock_focus = false;
            if !self.store.read(cx).prefs().privacy_pin_hash.is_empty() {
                self.lock_pin.update(cx, |i, cx| i.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        }
        let undo_bottom = {
            let (app_banner, lib_checking, _) = self.bottom_right_flags(cx);
            let mut b = 24. + self.bulk_dock_bottom_inset(cx);
            if app_banner {
                b += 52.;
            }
            if lib_checking {
                b += 60.;
            }
            b
        };
        self.menu.read(cx).set_undo_bottom(undo_bottom);
        let root = div()
            .relative()
            .size_full()
            .flex()
            .bg(rgb(theme::bg()))
            .text_color(rgb(theme::text()))
            .font_family(fonts::sans())
            .map(|mut d| {
                d.text_style().font_fallbacks = Some(fonts::fallbacks());
                d
            })
            .text_size(u(14.))
            .on_action(cx.listener(|this, _: &ShowLibrary, window, cx| if !this.locked { this.show(Tab::Library, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowUpdates, window, cx| if !this.locked { this.show(Tab::Updates, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowFeed, window, cx| if !this.locked { this.show(Tab::Feed, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| if !this.locked { this.show(Tab::History, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowSaved, window, cx| if !this.locked { this.show(Tab::Saved, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowBrowse, window, cx| if !this.locked { this.show(Tab::Browse, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowDownloads, window, cx| if !this.locked { this.show(Tab::Downloads, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowExtensions, window, cx| if !this.locked { this.show(Tab::Extensions, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowStats, window, cx| if !this.locked { this.show(Tab::Stats, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowGlobalSearch, window, cx| if !this.locked { this.show(Tab::Search, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| if !this.locked { this.show(Tab::Settings, window, cx) }))
            .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| if !this.locked { this.open_shortcuts(cx) }))
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                if this.locked {
                    return;
                }
                if this.palette.is_some() {
                    this.close_palette(window, cx);
                    return;
                }
                if this.reader.is_some() {
                    this.close_reader(window, cx);
                }
                this.open_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| if !this.locked { this.toggle_sidebar(cx) }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| if !this.locked { this.zoom_by(0.1, cx) }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| if !this.locked { this.zoom_by(-0.1, cx) }))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| if !this.locked { this.zoom_by(1. - zoom(), cx) }))
            .on_action(cx.listener(|this, _: &LockApp, _, cx| this.lock_if_configured(cx)))
            .on_action(cx.listener(|this, _: &ApplyNetwork, _, cx| {
                if this.locked {
                    return;
                }
                let p = this.store.read(cx).prefs().clone();
                apply_network_prefs(&this.host_handle, &p, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearHostCookies, _, cx| if !this.locked { this.clear_host_cookies(cx) }))
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Back), cx.listener(|this, _, window, cx| {
                this.touch_activity();
                if this.locked {
                    return;
                }
                let _ = this.close_top_overlay(false, window, cx);
            }))
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward), cx.listener(|this, _, _, _| this.touch_activity()))
            .on_mouse_down(gpui::MouseButton::Middle, cx.listener(|this, _, _, _| this.touch_activity()))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, _| this.touch_activity()))
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, _| this.touch_activity()))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                this.touch_activity();
                if let Some((start_x, start_w)) = this.panel_drag {
                    if ev.pressed_button == Some(gpui::MouseButton::Left)
                        && design::resolved().series_panel_supports_resize
                    {
                        let z = zoom().max(0.5);
                        let dx = (start_x - f32::from(ev.position.x)) / z;
                        let vp_w = f32::from(titlebar::viewport(window).width) / z;
                        let d_drag = design::resolved();
                        let sidebar_w = if this.store.read(cx).prefs().sidebar_collapsed {
                            d_drag.sidebar_width_rail
                        } else {
                            d_drag.sidebar_width_wide
                        };
                        let max_w = (vp_w - sidebar_w).max(360.);
                        this.panel_width = Some((start_w + dx).clamp(360., max_w));
                        cx.notify();
                    } else {
                        this.panel_drag = None;
                    }
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, _| {
                this.panel_drag = None;
            }))
            .on_scroll(cx.listener(|this, _, _, _| this.touch_activity()));
        if let Some((reader, _)) = &self.reader {
            glide::stop(); // Reader runs its own glide & zoom handling.
            let locked = self.locked;
            return root
                .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                    this.touch_activity();
                    if this.locked {
                        return;
                    }
                    if ev.keystroke.key == "escape" {
                        if this.check.is_some() {
                            cx.stop_propagation();
                            this.check = None;
                            this.check_sub = None;
                            cx.notify();
                        } else if this.ext_check.is_some() {
                            cx.stop_propagation();
                            cx.defer(webviews::cancel_shown);
                        }
                    }
                }))
                .when(!locked, |d| d.child(reader.clone()))
                .when(!locked, |d| d.children(self.shortcuts_modal(cx)))
                .children(self.check.clone())
                .children(self.check.is_none().then(|| self.ext_check.as_ref().map(|c| c.1.clone())).flatten())
                .children(self.lock_overlay(window, cx))
                .children(self.render_toast(cx));
        }
        let screen: AnyElement = match self.tab {
            _ if self.migrate.is_some() => self.migrate.as_ref().unwrap().0.clone().into_any_element(),
            Tab::Library | Tab::Updates => self.library.clone().into_any_element(),
            Tab::Browse | Tab::Extensions => self.browse_shell(cx),
            Tab::Search => self.global.clone().into_any_element(),
            Tab::Downloads | Tab::Saved => self.downloads_shell(cx),
            Tab::History => self.history.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
            Tab::Feed => self.feed.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
            Tab::Stats => self.stats.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
            Tab::Settings => self.settings.clone().map(IntoElement::into_any_element).unwrap_or_else(|| div().into_any_element()),
        };
        // The series slides open beside the grid, so you keep your place in it.
        let open = self.manga.is_some();
        let view = self.manga.as_ref().map(|(m, _)| m.clone()).or_else(|| self.closing.clone()).filter(|_| self.migrate.is_none());
        let d_spec = design::resolved();
        if !d_spec.series_panel_supports_expand && self.panel_expanded {
            self.panel_expanded = false;
            if let Some((m, _)) = &self.manga {
                m.update(cx, |mv, cx| {
                    if mv.expanded {
                        mv.expanded = false;
                        cx.notify();
                    }
                });
            }
        }
        let vp_w = f32::from(titlebar::viewport(window).width) / zoom().max(0.5);
        // Derive settled sidebar width directly so `SeriesPanel` never lags 1 frame behind preset switches.
        let sidebar_w = if self.store.read(cx).prefs().sidebar_collapsed {
            d_spec.sidebar_width_rail
        } else {
            d_spec.sidebar_width_wide
        };
        let full_panel_w = (vp_w - sidebar_w).max(320.);
        let is_expanded = d_spec.series_panel_always_expanded
            || (self.panel_expanded && d_spec.series_panel_supports_expand);
        let target_w = if is_expanded {
            full_panel_w
        } else {
            let base_w = if d_spec.series_panel_supports_resize {
                self.panel_width.unwrap_or(d_spec.series_panel_base_width)
            } else {
                d_spec.series_panel_base_width
            };
            base_w.min(full_panel_w).max(320.)
        };
        let panel = view.map(|view| {
            let (from, to) = if open { (0., target_w) } else { (target_w, 0.) };
            let can_resize = open && !is_expanded && d_spec.series_panel_supports_resize;
            let resize_handle = can_resize.then(|| {
                div()
                    .id("panel-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(u(6.))
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .hover(|s| s.bg(theme::wash_rgba(theme::accent())))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if ev.click_count == 2 {
                            this.panel_width = None;
                            this.panel_drag = None;
                            cx.notify();
                        } else {
                            this.panel_drag = Some((f32::from(ev.position.x), target_w));
                        }
                    }))
            });
            let inner = div()
                .flex_none()
                .relative()
                .h_full()
                .overflow_hidden()
                .border_l_1()
                .border_color(rgb(theme::rule()))
                .bg(rgb(theme::panel_bg()))
                // A fixed width pinned to the right, so it slides in whole instead of rewrapping.
                .child(div().absolute().top_0().bottom_0().right_0().w(u(target_w)).child(view))
                .children(resize_handle);
            if self.panel_drag.is_some() {
                PANEL.store(target_w.to_bits(), Ordering::Relaxed);
                inner.w(u(target_w)).into_any_element()
            } else {
                inner
                    .with_animation(("panel", self.panel_moves), Animation::new(SLIDE).with_easing(gpui::ease_out_quint()), move |d, t| {
                        let w = from + (to - from) * t;
                        PANEL.store(w.to_bits(), Ordering::Relaxed);
                        d.w(u(w))
                    })
                    .into_any_element()
            }
        });
        if panel.is_none() {
            PANEL.store(0f32.to_bits(), Ordering::Relaxed);
        }
        let library = self.library.clone();
        let locked = self.locked;
        if locked || library.read(cx).dial_open(cx) {
            glide::stop();
        }
        root.track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, _, _, _| {
                this.touch_activity();
            }))
            .child(glide::catcher(move |cx| locked || library.read(cx).dial_open(cx)))
            .child(self.sidebar(window, cx))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                if this.locked {
                    return;
                }
                if ev.keystroke.key != "escape" {
                    return;
                }
                if this.close_top_overlay(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(screen)
                    .when_some(
                        (!self.locked && self.reader.is_none() && !self.any_right_drawer_open(cx))
                            .then(|| self.legacy_data_notice.clone())
                            .flatten(),
                        |d, note| {
                            let d_spec = design::resolved();
                            let bottom = 20. + self.bulk_dock_bottom_inset(cx);
                            d.child(ui::apply_overlay_rim_stateful(
                                div()
                                    .id("legacy-data-notice")
                                    .occlude()
                                    .absolute()
                                    .left(u(20.))
                                    .bottom(u(bottom))
                                    .max_w(u(480.))
                                    .px(u(14.))
                                    .py(u(10.))
                                    .rounded(u(d_spec.radii.ctrl))
                                    .bg(rgb(theme::surface()))
                                    .shadow_lg()
                                    .flex()
                                    .items_center()
                                    .gap(u(12.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(u(12.))
                                            .text_color(rgb(theme::body()))
                                            .child(note),
                                    )
                                    .child(
                                        ui::action_button("legacy-data-dismiss", "Dismiss", ui::ButtonTone::Secondary)
                                            .h(u(26.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.legacy_data_notice = None;
                                                cx.notify();
                                            })),
                                    ),
                                &d_spec,
                            ))
                        },
                    ),
            )
            .children(panel)
            .children((!self.checking(cx)).then(|| self.banner.clone()))
            .when_some(
                {
                    let on_extensions = self.tab == Tab::Browse && self.browse_sub == BrowseSub::Extensions && !self.browse_in_source;
                    let prefs = self.store.read(cx).prefs();
                    if self.locked || self.reader.is_some() || on_extensions || prefs.ext_update_banner_off || self.checking(cx) || self.any_right_drawer_open(cx) {
                        None
                    } else {
                        let (ext_updates, sig) = self.registry.read(cx).visible_update_summary(self.store.read(cx));
                        let (app_banner, lib_checking, _) = self.bottom_right_flags(cx);
                        let mut bottom = 24. + self.bulk_dock_bottom_inset(cx);
                        if app_banner {
                            bottom += 48.;
                        }
                        if lib_checking {
                            bottom += 60.;
                        }
                        (ext_updates > 0 && !sig.is_empty() && sig != prefs.dismissed_ext_update)
                            .then_some((ext_updates, sig, bottom))
                    }
                },
                |d, (count, sig, bottom)| {
                    let d_spec = design::resolved();
                    let label = if count == 1 {
                        "1 extension update available".to_string()
                    } else {
                        format!("{count} extension updates available")
                    };
                    let store_dismiss = self.store.clone();
                    d.child(
                        ui::apply_overlay_rim_stateful(
                            div()
                                .id("ext-update-banner")
                                .occlude()
                                .absolute()
                                .bottom(u(bottom))
                                .right(u(24.))
                                .max_w(u(420.))
                                .h(u(40.))
                                .pl(u(16.))
                                .pr(u(5.))
                                .gap(u(12.))
                                .flex()
                                .items_center()
                                .rounded(u(d_spec.radii.pill))
                                .bg(rgb(theme::surface()))
                                .shadow_md(),
                            &d_spec,
                        )
                        .text_size(u(13.))
                        .text_color(rgb(theme::muted()))
                        .child(div().flex_none().size(u(8.)).rounded(u(d_spec.radii.pill)).bg(rgb(theme::accent())))
                        .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(label))
                        .child(
                            div()
                                .id("ext-update-view")
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::accent_text()))
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .child("View")
                                .on_click(cx.listener(|this, _, window, cx| this.show(Tab::Extensions, window, cx))),
                        )
                        .child(
                            div()
                                .id("ext-update-hide")
                                .group("ext-update-hide-g")
                                .ml(px(-4.))
                                .size(u(30.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(u(d_spec.radii.pill))
                                .cursor_pointer()
                                .child(
                                    gpui::svg()
                                        .path("icons/close.svg")
                                        .size(u(14.))
                                        .text_color(rgb(theme::faint()))
                                        .group_hover("ext-update-hide-g", |s| s.text_color(rgb(theme::text()))),
                                )
                                .on_click(move |_, _, cx| {
                                    let sig = sig.clone();
                                    store_dismiss.update(cx, |s, cx| s.edit_prefs(cx, |p| p.dismissed_ext_update = sig.clone()));
                                }),
                        ),
                    )
                },
            )
            .when_some(self.legacy_data_notice.clone(), |d, note| {
                let d_spec = design::resolved();
                d.child(ui::apply_overlay_rim_stateful(
                    div()
                        .id("legacy-data-notice")
                        .absolute()
                        .left(u(20.))
                        .bottom(u(20.))
                        .max_w(u(480.))
                        .px(u(14.))
                        .py(u(10.))
                        .rounded(u(d_spec.radii.ctrl))
                        .bg(rgb(theme::surface()))
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(u(12.))
                                .text_color(rgb(theme::body()))
                                .child(note),
                        )
                        .child(
                            ui::action_button("legacy-data-dismiss", "Dismiss", ui::ButtonTone::Secondary)
                                .h(u(26.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.legacy_data_notice = None;
                                    cx.notify();
                                })),
                        ),
                    &d_spec,
                ))
            })
            .when_some(
                (!self.locked && self.reader.is_none() && !matches!(self.tab, Tab::Library | Tab::Updates) && !self.any_right_drawer_open(cx))
                    .then(|| self.library.read(cx).checking())
                    .flatten(),
                |d, (done, total)| {
                let pct = if total > 0 { (done as f32 / total as f32).clamp(0., 1.) } else { 0. };
                let (app_banner, _, _) = self.bottom_right_flags(cx);
                let pill_bottom = (if app_banner { 72. } else { 20. }) + self.bulk_dock_bottom_inset(cx);
                let d_spec = design::resolved();
                d.child(ui::apply_overlay_rim_stateful(
                    div()
                        .id("global-update-pill")
                        .absolute()
                        .right(u(20.))
                        .bottom(u(pill_bottom))
                        .min_w(u(216.))
                        .px(u(12.))
                        .py(u(9.))
                        .rounded(u(d_spec.radii.card))
                        .bg(rgb(theme::surface()))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| this.show(Tab::Updates, window, cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .child(
                                    div()
                                        .size(u(7.))
                                        .rounded(u(d_spec.radii.pill))
                                        .bg(rgb(theme::accent())),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .font_family(fonts::mono())
                                        .text_size(u(11.5))
                                        .text_color(rgb(theme::text()))
                                        .child(format!("Updating {done}/{total}")),
                                )
                                .child(
                                    div()
                                        .id("global-update-stop")
                                        .size(u(20.))
                                        .rounded(u(d_spec.radii.pill))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())))
                                        .child(gpui::svg().path("icons/close.svg").size(u(11.)).text_color(rgb(theme::muted())))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.library.update(cx, |l, cx| l.stop_updating(cx));
                                        })),
                                ),
                        )
                        .child(ui::progress_bar(pct, theme::accent())),
                    &d_spec,
                ))
            })
            .children(self.ext_settings.as_ref().map(|c| c.0.clone()))
            .child(self.menu.clone())
            .children(self.palette(window, cx))
            .children(self.shortcuts_modal(cx))
            .children(self.check.clone())
            .children(self.check.is_none().then(|| self.ext_check.as_ref().map(|c| c.1.clone())).flatten())
            .children(self.lock_overlay(window, cx))
            .children(self.render_toast(cx))
    }

}

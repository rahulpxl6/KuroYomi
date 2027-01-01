//! Top-level window `Render` implementation, Browse/Downloads sub-shells, and page layout.

use super::*;

impl Root {
    fn browse_shell(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.browse_sub == BrowseSub::Sources && self.browse_in_source {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(self.browse.clone()))
                .into_any_element();
        }
        let ext_updates = self.registry.read(cx).visible_update_count(self.store.read(cx));
        let note: Option<SharedString> = match self.browse_sub {
            BrowseSub::Sources => Some(format!("{} sources", self.registry.read(cx).browsable(self.store.read(cx)).len()).into()),
            BrowseSub::Extensions if ext_updates == 1 => Some("1 update".into()),
            BrowseSub::Extensions if ext_updates > 1 => Some(format!("{ext_updates} updates").into()),
            BrowseSub::Extensions => None,
            BrowseSub::Migrate => Some(self.sources_view.read(cx).migrate_subtitle(cx)),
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
                    .child(ui::page_header_bar("Browse", None, note, actions)),
            )
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }


    fn downloads_shell(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dl_ent = downloads::get(cx);
        let (active, failed, paused) = {
            let d = dl_ent.read(cx);
            let (a, f) = d.counts();
            (a, f, d.is_paused())
        };
        let on_queue = self.downloads_sub == DownloadsSub::Queue;
        let note = match (self.downloads_sub, active) {
            (DownloadsSub::Queue, 0) => None,
            (DownloadsSub::Queue, a) => Some(format!("{a} in queue").into()),
            (DownloadsSub::Downloaded, _) => None,
        };
        let badge = if on_queue && paused && failed > 0 {
            Some((format!("{failed} failed · Paused").into(), ui::StatusTone::Danger))
        } else if on_queue && paused {
            Some(("Paused".into(), ui::StatusTone::Warn))
        } else if on_queue && failed > 0 {
            Some((format!("{failed} failed").into(), ui::StatusTone::Danger))
        } else {
            None
        };
        let body: AnyElement = match self.downloads_sub {
            DownloadsSub::Queue => dl_ent.into_any_element(),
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
                    .child(ui::page_header_bar("Downloads", badge, note, vec![tabs])),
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
        if self.shortcuts_open {
            self.shortcuts_open = false;
            cx.notify();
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
                    self.panel_anim_start = Some((std::time::Instant::now(), self.panel_last_w));
                    cx.notify();
                } else {
                    self.close_manga(cx);
                }
            }
            return true;
        }
        if (matches!(self.tab, Tab::Library | Tab::Updates) && self.library.update(cx, |l, cx| l.close_errors(cx)))
            || (matches!(self.tab, Tab::History) && self.history.as_ref().is_some_and(|h| h.update(cx, |h, cx| h.close_overlay(cx))))
            || (matches!(self.tab, Tab::Feed) && self.feed.as_ref().is_some_and(|f| f.update(cx, |f, cx| f.close_overlay(cx))))
            || (matches!(self.tab, Tab::Browse) && !self.browse_in_source && matches!(self.browse_sub, BrowseSub::Sources | BrowseSub::Migrate) && self.sources_view.update(cx, |s, cx| s.close_overlay(cx)))
            || (matches!(self.tab, Tab::Browse) && self.browse_in_source && self.browse.update(cx, |b, cx| b.close_overlay(cx)))
            || (matches!(self.tab, Tab::Browse) && !self.browse_in_source && self.browse_sub == BrowseSub::Extensions && self.catalog.as_ref().is_some_and(|c| c.update(cx, |c, cx| c.close_overlay(cx))))
            || (matches!(self.tab, Tab::Search) && self.global.update(cx, |g, cx| g.close_overlay(cx)))
            || (matches!(self.tab, Tab::Settings) && self.settings.as_ref().is_some_and(|s| s.update(cx, |s, cx| s.close_overlay(cx))))
        {
            return true;
        }
        if !from_escape && self.tab == Tab::Browse && self.browse_in_source {
            self.browse.update(cx, |b, cx| {
                let _ = b.close_overlay(cx);
            });
            self.browse_in_source = false;
            cx.notify();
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
        let overlays = self.bottom_overlay_layout(cx);
        self.banner.read(cx).set_layout(overlays.app_banner_bottom, !overlays.show_app_banner);
        self.menu.read(cx).set_undo_bottom(overlays.undo_bottom);
        if let Some(check) = &self.check {
            check.read(cx).set_banner_bottom(overlays.check_pill_bottom);
        }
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
                        let sidebar_w = if sidebar::effective_collapsed(window, this.store.read(cx).prefs().sidebar_collapsed) {
                            d_drag.sidebar_width_rail
                        } else {
                            d_drag.sidebar_width_wide
                        };
                        let max_w = (vp_w - sidebar_w - 320.).max(360.);
                        this.panel_width = Some((start_w + dx).clamp(360., max_w));
                        cx.notify();
                    } else {
                        let next_w = this.panel_width;
                        this.panel_drag = None;
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.panel_width = next_w));
                    }
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.panel_drag.take().is_some() {
                    let next_w = this.panel_width;
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.panel_width = next_w));
                }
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
                        } else if this.shortcuts_open {
                            cx.stop_propagation();
                            this.shortcuts_open = false;
                            cx.notify();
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
        let sidebar_w = if sidebar::effective_collapsed(window, self.store.read(cx).prefs().sidebar_collapsed) {
            d_spec.sidebar_width_rail
        } else {
            d_spec.sidebar_width_wide
        };
        let full_panel_w = (vp_w - sidebar_w).max(360.);
        let max_resizable_w = (vp_w - sidebar_w - 320.).max(360.);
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
            base_w.min(max_resizable_w).max(360.)
        };
        let dest_w = if open { target_w } else { 0. };
        let current_panel_w = if self.panel_drag.is_some() || view.is_none() {
            self.panel_anim_start = None;
            dest_w
        } else if let Some((since, from_w)) = self.panel_anim_start {
            let t = (since.elapsed().as_secs_f32() / PANEL_SLIDE.as_secs_f32()).min(1.);
            let eased = gpui::ease_out_quint()(t);
            let w = from_w + (dest_w - from_w) * eased;
            if t < 1. {
                window.request_animation_frame();
            } else {
                self.panel_anim_start = None;
                if !open {
                    self.closing = None;
                    self.panel_expanded = false;
                }
            }
            w
        } else {
            dest_w
        };
        self.panel_last_w = current_panel_w;
        PANEL.store(current_panel_w.to_bits(), Ordering::Relaxed);
        PANEL_TARGET.store(dest_w.to_bits(), Ordering::Relaxed);
        let panel = view.map(|view| {
            let can_resize = open && !is_expanded && d_spec.series_panel_supports_resize;
            let resize_handle = can_resize.then(|| {
                div()
                    .id("panel-resize-handle")
                    .group("panel-resize-g")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(u(8.))
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::wash_rgba(theme::accent())))
                    .child(
                        div()
                            .w(px(2.))
                            .h(u(36.))
                            .rounded(u(d_spec.radii.pill))
                            .bg(rgb(theme::line()))
                            .group_hover("panel-resize-g", |s| s.bg(rgb(theme::accent()))),
                    )
                    .tooltip(|_, cx| cx.new(|_| Tip("Drag to resize · Double-click to reset".into())).into())
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if ev.click_count == 2 {
                            this.panel_width = None;
                            this.panel_drag = None;
                            this.panel_anim_start = None;
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.panel_width = None));
                            cx.notify();
                        } else {
                            this.panel_anim_start = None;
                            this.panel_drag = Some((f32::from(ev.position.x), target_w));
                        }
                    }))
            });
            div()
                .flex_none()
                .relative()
                .h_full()
                .w(u(current_panel_w))
                .overflow_hidden()
                .border_l_1()
                .border_color(rgb(theme::rule()))
                .bg(rgb(theme::panel_bg()))
                // A fixed width pinned to the right, so it slides in whole instead of rewrapping.
                .child(div().absolute().top_0().bottom_0().right_0().w(u(target_w)).child(view))
                .children(resize_handle)
                .into_any_element()
        });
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
                if ev.keystroke.key == "left"
                    && ev.keystroke.modifiers.alt
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.shift
                    && !ev.keystroke.modifiers.platform
                    && this.tab == Tab::Browse
                    && this.browse_in_source
                    && !this.any_right_drawer_open(cx)
                {
                    this.browse.update(cx, |b, cx| {
                        let _ = b.close_overlay(cx);
                    });
                    this.browse_in_source = false;
                    cx.stop_propagation();
                    cx.notify();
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
                        (!self.locked && self.reader.is_none() && !overlays.hide_for_drawer)
                            .then(|| self.legacy_data_notice.clone())
                            .flatten(),
                        |d, note| {
                            let d_spec = design::resolved();
                            // Lift legacy notice above the full bottom-right stack on narrow widths (`ca-bn-A`).
                            let content_w = crate::content_width(window) / crate::zoom().max(0.5);
                            let has_right_stack = !self.toasts.is_empty()
                                || overlays.show_app_banner
                                || overlays.show_lib_pill
                                || overlays.show_undo
                                || overlays.show_ext_banner
                                || overlays.show_check_pill;
                            let bottom = if content_w >= 820. || !has_right_stack {
                                20. + self.bulk_dock_bottom_inset(cx)
                            } else {
                                overlays.toast_bottom + (self.toasts.len() as f32 * 56.)
                            };
                            d.child(ui::apply_overlay_rim_stateful(
                                div()
                                    .id("legacy-data-notice")
                                    .occlude()
                                    .absolute()
                                    .left(u(20.))
                                    .bottom(u(bottom))
                                    .max_w(u(380.))
                                    .px(u(14.))
                                    .py(u(10.))
                                    .rounded(u(d_spec.radii.ctrl))
                                    .bg(rgb(theme::surface()))
                                    .shadow_lg()
                                    .flex()
                                    .items_center()
                                    .gap(u(10.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(u(12.))
                                            .text_color(rgb(theme::body()))
                                            .child(note),
                                    )
                                    .child(
                                        ui::action_button_compact("legacy-data-dismiss", "Dismiss", ui::ButtonTone::Secondary)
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
                overlays.show_ext_banner.then(|| {
                    let (ext_updates, sig) = self.registry.read(cx).visible_update_summary(self.store.read(cx));
                    (ext_updates, sig, overlays.ext_banner_bottom)
                }),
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
                                .right(u(20.))
                                .max_w(u(420.))
                                .h(u(40.))
                                .pl(u(14.))
                                .pr(u(8.))
                                .gap(u(10.))
                                .flex()
                                .items_center()
                                .rounded(u(d_spec.radii.ctrl))
                                .bg(rgb(theme::surface()))
                                .shadow_lg(),
                            &d_spec,
                        )
                        .text_size(u(13.))
                        .text_color(rgb(theme::muted()))
                        .child(div().flex_none().size(u(8.)).rounded(u(d_spec.radii.pill)).bg(rgb(theme::accent())))
                        .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(label))
                        .child(
                            ui::action_button_compact("ext-update-view", "View", ui::ButtonTone::AccentText)
                                .flex_none()
                                .on_click(cx.listener(|this, _, window, cx| this.show(Tab::Extensions, window, cx))),
                        )
                        .child(
                            div()
                                .id("ext-update-hide")
                                .group("ext-update-hide-g")
                                .size(u(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(u(d_spec.radii.pill))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())))
                                .child(
                                    gpui::svg()
                                        .path("icons/close.svg")
                                        .size(u(12.))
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
            .when_some(
                overlays
                    .show_lib_pill
                    .then(|| self.library.read(cx).checking())
                    .flatten(),
                |d, (done, total)| {
                let pct = if total > 0 { (done as f32 / total as f32).clamp(0., 1.) } else { 0. };
                let pill_bottom = overlays.lib_pill_bottom;
                let d_spec = design::resolved();
                d.child(ui::apply_overlay_rim_stateful(
                    div()
                        .id("global-update-pill")
                        .occlude()
                        .absolute()
                        .right(u(20.))
                        .bottom(u(pill_bottom))
                        .min_w(u(216.))
                        .px(u(12.))
                        .py(u(9.))
                        .rounded(u(d_spec.radii.ctrl))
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
                                        .size(u(24.))
                                        .rounded(u(d_spec.radii.pill))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())))
                                        .child(gpui::svg().path("icons/close.svg").size(u(12.)).text_color(rgb(theme::muted())))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.library.update(cx, |l, cx| l.cancel_updates(cx));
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

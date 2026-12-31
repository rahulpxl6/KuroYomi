use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 7: Browse
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_browse(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let local_path = self.store.read(cx).local_dir();
        let local_custom = !prefs.local_dir.is_empty();
        let local_source_row = row(
            "Local source folder",
            format!("{}. Place series subfolders with .cbz/.zip files, image folders, ComicInfo.xml or custom covers.", local_path.display()),
            div()
                .flex()
                .gap(u(6.))
                .child(
                    ui::action_button_compact("local-open", "Open", ButtonTone::Secondary)
                        .tooltip({
                            let tip: SharedString = format!("Open {}", local_path.display()).into();
                            move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                        })
                        .on_click(move |_, _, _| crate::open_folder(&local_path)),
                )
                .child(ui::action_button_compact("local-change", "Change", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.pick_local_dir(cx))))
                .children(local_custom.then(|| {
                    let store = self.store.clone();
                    ui::action_button_compact("local-reset", "Default", ButtonTone::Secondary).on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.local_dir.clear())))
                })),
        );

        let chosen = prefs.host_heap_mb.map(|m| m.max(crate::host::MIN_HEAP_MB));
        let auto = crate::host::auto_heap_mb();
        let effective = chosen.unwrap_or(auto);
        let restart = crate::host::LAUNCH_HEAP_MB.get().is_some_and(|m| *m != effective);
        let heap_chips: Vec<AnyElement> = std::iter::once((format!("Auto · {auto} MB"), None))
            .chain(crate::host::HEAP_CHOICES_MB.map(|mb| (format!("{mb} MB"), Some(mb))))
            .enumerate()
            .map(|(i, (lbl, val))| {
                let store = self.store.clone();
                choice_item(("heap", i), lbl, chosen == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.host_heap_mb = val)))
                    .into_any_element()
            })
            .collect();
        let heap = labelled_row(
            label("Extension memory", "Maximum JVM heap allocated to installed extensions.")
                .when(restart, |d| d.child(note_line(&format!("Restart {} to apply.", ui::APP_NAME)))),
            choice_group(heap_chips),
        );

        let trusted = prefs.trusted_extensions.clone();
        let trusted_row = div()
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
                    .child(label("Trusted unknown extensions", "Sideloaded extension packages you explicitly allowed to run."))
                    .child(ui::action_button_compact("open-ext-btn", "Manage Extensions", ButtonTone::Secondary).on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenExtensions)))),
            )
            .when(trusted.is_empty(), |d| {
                d.child(div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No sideloaded extensions trusted."))
            })
            .when(!trusted.is_empty(), |d| {
                d.child(div().flex().flex_col().gap(u(6.)).children(trusted.into_iter().map(|pkg| {
                    let armed = self.revoke_armed.as_deref() == Some(pkg.as_str());
                    let pkg_arm = pkg.clone();
                    let pkg_rev = pkg.clone();
                    let r_tr = crate::design::resolved();
                    ui::apply_surface_rim(
                        div()
                            .w_full()
                            .py(u(6.))
                            .px(u(10.))
                            .rounded(u(r_tr.radii.ctrl))
                            .bg(rgb(theme::bg())),
                        &r_tr,
                        r_tr.radii.ctrl,
                    )
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(10.))
                        .child({
                            let pkg_tip: SharedString = pkg.clone().into();
                            let pkg_id = SharedString::from(format!("trusted-pkg-{pkg}"));
                            div()
                                .id(pkg_id)
                                .min_w_0()
                                .truncate()
                                .font_family(fonts::mono())
                                .text_size(u(12.))
                                .text_color(rgb(theme::body()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(pkg_tip.clone())).into())
                                .child(pkg)
                        })
                        .child(
                            ui::action_button_compact(
                                SharedString::from(format!("set-revoke-ext-{pkg_arm}")),
                                if armed { "Confirm revoke?" } else { "Revoke" },
                                if armed { ButtonTone::DangerSolid } else { ButtonTone::Secondary },
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !armed {
                                    this.clear_confirms();
                                    this.revoke_armed = Some(pkg_arm.clone());
                                    this.arm_confirm_timer(cx);
                                    return cx.notify();
                                }
                                this.revoke_armed = None;
                                this.confirm_task = None;
                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.trusted_extensions.retain(|x| x != &pkg_rev)));
                                cx.notify();
                            })),
                        )
                })))
            });

        let nsfw = prefs.nsfw;
        let nsfw_toggle = |id: &'static str, title: &'static str, note: &'static str, on: bool, locked: bool, nested: bool, flip: fn(&mut crate::store::Nsfw), store: Entity<Store>| {
            let row = checkbox(id, title, note, on, locked, nested);
            if locked { row } else { row.on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| flip(&mut p.nsfw)))) }
        };
        type NsfwPart = (&'static str, &'static str, &'static str, crate::store::Area, fn(&mut crate::store::Nsfw));
        let parts: [NsfwPart; 6] = [
            ("nsfw-library", "Library", "", crate::store::Area::Library, |n| n.library = !n.library),
            ("nsfw-updates", "Updates", "", crate::store::Area::Updates, |n| n.updates = !n.updates),
            ("nsfw-history", "History", "and Continue reading", crate::store::Area::History, |n| n.history = !n.history),
            ("nsfw-downloaded", "Downloaded", "", crate::store::Area::Downloaded, |n| n.downloaded = !n.downloaded),
            ("nsfw-sources", "Sources", "sidebar, Browse, search and palette", crate::store::Area::Sources, |n| n.sources = !n.sources),
            ("nsfw-extensions", "Installed extensions", "", crate::store::Area::Extensions, |n| n.extensions = !n.extensions),
        ];
        let any_nsfw_on = nsfw.all || nsfw.library || nsfw.updates || nsfw.history || nsfw.downloaded || nsfw.sources || nsfw.extensions;
        let nsfw_rows = div()
            .w_full()
            .py(u(10.))
            .flex()
            .flex_col()
            .child(nsfw_toggle("nsfw-all", "Hide all NSFW", "Everything from sources flagged 18+ by extension repos across every place below.", nsfw.all, false, false, |n| n.all = !n.all, self.store.clone()))
            .child(
                div()
                    .ml(u(9.))
                    .mb(u(6.))
                    .pl(u(20.))
                    .border_l_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .children(parts.map(|(id, title, note, area, flip)| nsfw_toggle(id, title, note, nsfw.get(area), nsfw.all, true, flip, self.store.clone()))),
            )
            .child(
                div().mt(u(4.)).pt(u(10.)).border_t_1().border_color(rgb(theme::rule())).child(nsfw_toggle(
                    "nsfw-mixed",
                    "Also hide mixed sources",
                    if any_nsfw_on {
                        "Extensions offering 18+ sources alongside regular ones (like MangaDex) count as mixed."
                    } else {
                        "Turn on at least one area filter above for this option to take effect."
                    },
                    nsfw.mixed && any_nsfw_on,
                    !any_nsfw_on,
                    false,
                    |n| n.mixed = !n.mixed,
                    self.store.clone(),
                )),
            );

        let marked = prefs.nsfw_categories.clone();
        let cat_list = self.store.read(cx).categories();
        let nsfw_categories = div()
            .w_full()
            .py(u(12.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(label("NSFW categories", "Series in selected categories are hidden wherever NSFW is filtered."))
            .child(div().flex().flex_wrap().gap(u(6.)).children(cat_list.iter().map(|c| {
                let (id, on, store) = (c.id, marked.contains(&c.id), self.store.clone());
                ui::filter_chip_compact(("nsfw-category", id as usize), c.name.clone(), on).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| {
                        s.edit_prefs(cx, |p| match p.nsfw_categories.iter().position(|o| *o == id) {
                            Some(i) => drop(p.nsfw_categories.remove(i)),
                            None => p.nsfw_categories.push(id),
                        })
                    })
                })
            })))
            .when(cat_list.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No categories yet.")));

        let ext_updates_banner = self.toggle_row(
            "ext-update-banner-sw",
            "Extension update banner",
            "Show a dismissible notice when installed extensions have newer versions available.",
            !prefs.ext_update_banner_off,
            |p, v| p.ext_update_banner_off = !v,
        );

        vec![
            section("Local source", "", one(self.tracked_row(schema::ids::BRW_LOCAL_DIR, local_source_row))),
            section("Extensions", "", many(vec![
                self.tracked_row(schema::ids::BRW_EXT_MEM, heap),
                self.tracked_row(schema::ids::BRW_EXT_UPDATES, ext_updates_banner),
                self.tracked_row(schema::ids::BRW_TRUSTED, trusted_row),
            ])),
            section("Content filter (NSFW)", "Uses extension repository flags; unflagged sources are not hidden.", many(vec![
                self.tracked_row(schema::ids::BRW_NSFW, nsfw_rows),
                self.tracked_row(schema::ids::BRW_NSFW_CATS, nsfw_categories),
            ])),
        ]
    }

}

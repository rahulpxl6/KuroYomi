//! Global GPUI keyboard actions and the shortcuts help modal.

use super::*;

gpui::actions!(yomi, [Quit, ShowLibrary, ShowUpdates, ShowFeed, ShowSaved, ShowDownloads, ShowBrowse, ShowExtensions, ShowHistory, ShowStats, ShowGlobalSearch, ShowShortcuts, ShowSettings, Search, ToggleSidebar, ZoomIn, ZoomOut, ZoomReset, LockApp, ApplyNetwork, ClearHostCookies]);

impl Root {
    pub(crate) fn open_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_open = !self.shortcuts_open;
        cx.notify();
    }

    pub(super) fn shortcuts_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.shortcuts_open {
            return None;
        }
        let cmd = |k: &str| ui::shortcut_label(&[ui::ShortcutMod::CmdOrCtrl], k);
        let cmd_shift = |k: &str| ui::shortcut_label(&[ui::ShortcutMod::CmdOrCtrl, ui::ShortcutMod::Shift], k);
        let rows: Vec<(&str, String)> = vec![
            ("Library / Updates / History", format!("{} / 2 / 3", cmd("1"))),
            ("Downloaded / Browse / Downloads", format!("{} / 5 / 6", cmd("4"))),
            ("Extensions / Statistics / Feed", format!("{} / 8 / 9", cmd("7"))),
            ("Global Search", cmd_shift("F")),
            ("Command palette", cmd("K")),
            ("Settings", cmd(",")),
            ("Toggle sidebar", cmd("\\")),
            ("Zoom in / out / reset", format!("{} / - / 0", cmd("+"))),
            ("Keyboard shortcuts", cmd("/")),
            ("Close overlay / panel / reader", "Esc".into()),
            ("Reader: next / previous page", "← / → · Space".into()),
            ("Reader: scroll (vertical)", "↑ / ↓ · W / S · Space".into()),
            ("Reader: home / end", "Home / End".into()),
            ("Reader: toggle vertical / paged", "V".into()),
            ("Reader: double page / offset", "D / O".into()),
            ("Reader: gap / auto-scroll", "G / A".into()),
            ("Reader: bookmark / browser", "M / B".into()),
            ("Reader: zoom in / out / reset", "+ / - / 0".into()),
            ("Reader: fullscreen / HUD", "F / F11 · H".into()),
        ];
        Some(
            ui::modal_backdrop("shortcuts-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shortcuts_open = false;
                    cx.notify();
                }))
                .child(
                    ui::modal_shell("shortcuts-box", 520.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(10.))
                                .child(div().min_w_0().truncate().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(22.)).child("KEYBOARD SHORTCUTS"))
                                .child(if ui::modal_uses_esc_cap(&design::resolved()) {
                                    div()
                                        .id("shortcuts-close")
                                        .flex_none()
                                        .cursor_pointer()
                                        .child(ui::kbd("Esc"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shortcuts_open = false;
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                } else {
                                    ui::icon_button_compact("shortcuts-close", "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shortcuts_open = false;
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                }),
                        )
                        .child(div().h(px(1.)).bg(rgb(theme::rule())))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(7.))
                                .children(rows.into_iter().map(|(label, key)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(u(12.))
                                        .text_size(u(12.5))
                                        .child(div().min_w_0().truncate().text_color(rgb(theme::body())).child(label))
                                        .child(ui::kbd(key))
                                })),
                        ),
                ),
        )
    }

}

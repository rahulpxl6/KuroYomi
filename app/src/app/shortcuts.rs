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
        let nav_rows: Vec<(&str, String)> = vec![
            ("Library", cmd("1")),
            ("Updates", cmd("2")),
            ("History", cmd("3")),
            ("Offline", cmd("4")),
            ("Browse", cmd("5")),
            ("Downloads", cmd("6")),
            ("Extensions", cmd("7")),
            ("Statistics", cmd("8")),
            ("Feed", cmd("9")),
            ("Global Search", cmd_shift("F")),
            ("Command palette", cmd("K")),
            ("Settings", cmd(",")),
            ("Toggle sidebar", cmd("\\")),
            ("Zoom in / out / reset", format!("{} / - / 0", cmd("+"))),
            ("Keyboard shortcuts", cmd("/")),
            ("Lock app", ui::shortcut_label(&[ui::ShortcutMod::CmdOrCtrl, ui::ShortcutMod::Alt], "L")),
            ("Close overlay / panel / reader", "Esc".into()),
        ];
        let reader_rows: Vec<(&str, String)> = vec![
            ("Next / previous page", "Left / Right • Space • J / K".into()),
            ("Reverse page / scroll", "Shift + Space".into()),
            ("Single page step (paged)", "Shift + Left / Right".into()),
            ("Scroll (vertical)", "Up / Down • W / S • Space".into()),
            ("First / last page", "Home / End".into()),
            ("Toggle vertical / paged", "V".into()),
            ("Double page / offset", "D / O".into()),
            ("Guided panels (paged)", "P".into()),
            ("OCR text capture", "T".into()),
            ("Gap / auto-scroll", "G / A".into()),
            ("Bookmark / open in browser", "M / B".into()),
            ("Zoom in / out / reset", "+ / - / 0".into()),
            ("Fullscreen / HUD / Layout / Keys", "F / F11 • H • L • ?".into()),
        ];
        let render_row = |(label, key): (&'static str, String)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(12.))
                .text_size(u(12.5))
                .child(div().min_w_0().truncate().text_color(rgb(theme::body())).child(label))
                .child(ui::kbd(key))
        };
        Some(
            ui::modal_backdrop("shortcuts-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shortcuts_open = false;
                    cx.notify();
                }))
                .child(
                    ui::modal_shell_frame("shortcuts-box", 520.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(ui::modal_header(
                            "Keyboard shortcuts",
                            "shortcuts-close",
                            cx.listener(|this, _, _, cx| {
                                this.shortcuts_open = false;
                                cx.notify();
                            }),
                        ))
                        .child(div().h(px(1.)).bg(rgb(theme::rule())))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("shortcuts-scroll")
                                        .track_scroll(&self.shortcuts_scroll)
                                        .w_full()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .pr(u(14.))
                                        .flex()
                                        .flex_col()
                                        .gap(u(7.))
                                        .child(ui::section_label("NAVIGATION", None))
                                        .children(nav_rows.into_iter().map(render_row))
                                        .child(div().pt(u(8.)).child(ui::section_label("READER", None)))
                                        .children(reader_rows.into_iter().map(render_row)),
                                )
                                .child(crate::scrollbar("shortcuts-list", self.shortcuts_scroll.clone())),
                        ),
                ),
        )
    }

}

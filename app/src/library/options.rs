use super::*;
use crate::store::{CardOptions, CategoryView};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Filters([i8; Filter::ALL.len()]);

impl Filters {
    pub(super) fn parse(value: &str) -> Self {
        let mut out = Self::default();
        for token in value.split(',') {
            let f = Filter::from_key(token.trim_start_matches('-'));
            if f != Filter::All {
                out.0[f as usize] = if token.starts_with('-') { -1 } else { 1 };
            }
        }
        out
    }

    pub(super) fn active(self) -> impl Iterator<Item = (Filter, bool)> {
        Filter::ALL.into_iter().filter_map(move |f| {
            let state = self.0[f as usize];
            (state != 0).then_some((f, state > 0))
        })
    }

    pub(super) fn state(self, f: Filter) -> i8 {
        if f == Filter::All { i8::from(self == Self::default()) } else { self.0[f as usize] }
    }

    pub(super) fn clear_one(&mut self, f: Filter) {
        if f != Filter::All {
            self.0[f as usize] = 0;
        }
    }

    pub(super) fn cycle(&mut self, f: Filter) -> String {
        if f == Filter::All {
            *self = Self::default();
        } else {
            self.0[f as usize] = match self.state(f) { 0 => 1, 1 => -1, _ => 0 };
        }
        self.active().map(|(f, yes)| format!("{}{}", if yes { "" } else { "-" }, f.key())).collect::<Vec<_>>().join(",")
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Group { Categories, Sources, Status, Ungrouped }

impl Group {
    const ALL: [Self; 4] = [Self::Categories, Self::Sources, Self::Status, Self::Ungrouped];

    fn label(self) -> &'static str {
        match self {
            Self::Categories => "Categories",
            Self::Sources => "Sources",
            Self::Status => "Status",
            Self::Ungrouped => "Ungrouped",
        }
    }

    pub(super) fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|g| g.label() == key).unwrap_or(Self::Categories)
    }

    fn key_with_status(self, s: &Series, status: Option<i64>) -> &str {
        if self == Self::Sources { return &s.source }
        match status {
            Some(1) => "Ongoing",
            Some(2) => "Completed",
            Some(3) => "Licensed",
            Some(4) => "Publishing finished",
            Some(5) => "Canceled",
            Some(6) => "Hiatus",
            _ => "Unknown",
        }
    }

    pub(super) fn matches_with_status(self, selected: &str, s: &Series, status: Option<i64>) -> bool {
        selected.is_empty() || self.key_with_status(s, status) == selected
    }
}

impl Library {
    /// Compact square `Group: Categories ▾` dropdown (`Lab v2` Toolbar `A+3-R`).
    pub(super) fn group_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.group_open;
        let r = crate::design::resolved();
        let button = div()
            .id("group-btn")
            .h(u(crate::ui::CHIP_H))
            .px(u(10.))
            .rounded(u(r.radii.btn))
            .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r))
            })
            .bg(rgb(theme::surface()))
            .flex()
            .items_center()
            .gap(u(5.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .text_size(u(12.))
            .child(div().text_color(rgb(theme::muted())).child("Group:"))
            .child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(self.group.label()))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(11.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.group_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.group_open = !this.group_open && !just_closed;
                this.sort_open = false;
                this.display_open = false;
                this.filter_open = false;
                this.tools_open = false;
                cx.notify();
            }));
        let current = self.group;
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("group-menu")
                .mt(u(6.))
                .w(u(156.))
                .p(u(5.))
                .rounded(u(r.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r,
        )
        .children(Group::ALL.map(|g| {
            let on = g == current;
            div()
                .id(SharedString::from(format!("grp-opt-{}", g.label())))
                .px(u(10.))
                .py(u(7.))
                .rounded(u(r.radii.btn))
                .flex()
                .items_center()
                .justify_between()
                .text_size(u(12.5))
                .cursor_pointer()
                .text_color(rgb(if on { theme::accent_text() } else { theme::body() }))
                .when(on, |d| d.bg(rgb(theme::hover())).font_weight(FontWeight::MEDIUM))
                .hover(|d| d.bg(rgb(theme::hover())).text_color(rgb(if on { theme::accent_text() } else { theme::text() })))
                .child(g.label())
                .when(on, |d| d.child(gpui::svg().path("icons/check.svg").size(u(11.)).text_color(rgb(theme::accent_text()))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.group = g;
                    this.group_open = false;
                    this.shelf_dirty = true;
                    this.built_view = None;
                    this.group_key.clear();
                    this.category = None;
                    this.dynamic_cat = None;
                    this.held = None;
                    this.relayout = true;
                    this.cat_scroll.set_offset(Default::default());
                    this.groups_scroll.set_offset(Default::default());
                    this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.group = g.label().into()));
                    cx.notify();
                }))
        }))
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.group_open = false;
            this.group_closed = Some(Instant::now());
            cx.notify();
        }));
        div()
            .flex_none()
            .relative()
            .child(button)
            .when(open, |d| {
                let panel = gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(panel);
                d.child(div().absolute().left_0().top(u(crate::ui::CHIP_H + 4.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

    /// Horizontal sub-row of `Sources` or `Status` group chips when active.
    pub(super) fn group_choices_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.group, Group::Sources | Group::Status) {
            return None;
        }
        let mut counts: HashMap<(&str, &str), usize> = HashMap::new();
        let store = self.store.read(cx);
        for s in &self.series[..self.library_len] {
            if self.is_hidden(s, cx) { continue }
            let status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
            let key = self.group.key_with_status(s, status);
            let label = if self.group == Group::Sources { s.source_name.as_str() } else { key };
            *counts.entry((label, key)).or_insert(0usize) += 1;
        }
        let mut sorted: Vec<((&str, &str), usize)> = counts.into_iter().collect();
        sorted.sort_by(|a, b| crate::chapter_num::natural_cmp(a.0.0, b.0.0).then_with(|| a.0.1.cmp(b.0.1)));
        let total: usize = sorted.iter().map(|(_, n)| *n).sum();
        let hide_counts = store.prefs().library_options.hide_cat_counts;
        let buttons = std::iter::once((("All", ""), total)).chain(sorted)
            .enumerate().map(|(i, ((label, key), n))| {
                let key = key.to_owned();
                crate::ui::scope_tab_underline(("group-choice", i), None, label, (!hide_counts).then_some(n), self.group_key == key)
                    .flex_none().on_click(cx.listener(move |this, _, _, cx| {
                        this.group_key = key.clone();
                        this.shelf_dirty = true;
                        this.built_view = None;
                        this.relayout = true;
                        cx.notify();
                    }))
            });
        let show_groups_arrow = self.groups_scroll.max_offset().x > px(4.);
        let show_groups_prev = show_groups_arrow && self.groups_scroll.offset().x < px(-4.);
        Some(
            div()
                .relative()
                .w_full()
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .child(
                    div()
                        .id("groups")
                        .w_full()
                        .flex()
                        .gap(u(4.))
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.groups_scroll)
                        .when(show_groups_prev, |d| d.pl(u(40.)))
                        .when(show_groups_arrow, |d| d.pr(u(44.)))
                        .children(buttons),
                )
                .when(show_groups_prev, |d| {
                    d.child(
                        div()
                            .id("groups-prev")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(u(40.))
                            .pl(u(6.))
                            .flex()
                            .items_center()
                            .justify_start()
                            .bg(gpui::linear_gradient(
                                270.,
                                gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0x00), 0.),
                                gpui::linear_color_stop(rgb(theme::bg()), 0.48),
                            ))
                            .cursor_pointer()
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .size(u(12.))
                                    .text_color(rgb(theme::body()))
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))),
                            )
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Scroll sources left".into())).into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let cur = f32::from(this.groups_scroll.offset().x);
                                let next = (cur + 220.).min(0.);
                                this.groups_scroll.set_offset(point(px(next), px(0.)));
                                cx.notify();
                            })),
                    )
                })
                .when(show_groups_arrow, |d| {
                    d.child(
                        div()
                            .id("groups-next")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(u(42.))
                            .pr(u(6.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .bg(gpui::linear_gradient(
                                90.,
                                gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0x00), 0.),
                                gpui::linear_color_stop(rgb(theme::bg()), 0.48),
                            ))
                            .cursor_pointer()
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .size(u(12.))
                                    .text_color(rgb(theme::body()))
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                            )
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Scroll sources".into())).into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let cur = f32::from(this.groups_scroll.offset().x);
                                let max_x = f32::from(this.groups_scroll.max_offset().x);
                                let next = (cur - 220.).max(-max_x);
                                this.groups_scroll.set_offset(point(px(next), px(0.)));
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn is_hidden(&self, s: &Series, cx: &App) -> bool {
        !self.show_hidden_cats && self.store.read(cx).is_in_hidden_category(s)
    }

    pub(super) fn restore_view(&mut self, cx: &App) {
        let p = self.store.read(cx).prefs();
        let id = if p.library_options.separate_views {
            self.dynamic_cat.map(|dc| -dc).or(self.category)
        } else {
            None
        };
        if self.view_id == id { return }
        self.view_id = id;
        let view = id.and_then(|id| p.library_options.categories.get(&id));
        self.sort = Sort::from_key(view.map_or(&p.library_sort, |v| &v.sort));
        self.reversed = view.map_or(p.library_reversed, |v| v.reversed);
        self.display = Display::from_key(view.map_or(&p.library_display, |v| &v.display));
        self.card_size = CardSize::from_key(view.map_or(&p.library_card_size, |v| &v.size));
        self.cards = view.map_or(&p.library_options.cards, |v| &v.cards).clone();
        self.filter = Filters::parse(view.map_or(&p.library_filter, |v| &v.filter));
        self.filter_or = view.map_or(p.library_options.filter_or, |v| v.filter_or);
        self.tracker_statuses = view.map_or(&p.library_options.tracker_statuses, |v| &v.tracker_statuses).clone();
        self.held = None;
        self.built_view = None;
        self.relayout = true;
    }

    pub(super) fn filter_key(&self) -> String {
        self.filter.active().map(|(f, yes)| format!("{}{}", if yes { "" } else { "-" }, f.key())).collect::<Vec<_>>().join(",")
    }

    pub(super) fn save_view(&mut self, cx: &mut Context<Self>) {
        let view = CategoryView {
            sort: self.sort.key().into(), reversed: self.reversed,
            display: self.display.key().into(), size: self.card_size.key().into(),
            cards: self.cards.clone(),
            filter: self.filter_key(),
            filter_or: self.filter_or,
            tracker_statuses: self.tracker_statuses.clone(),
        };
        let view_id = self.view_id;
        self.store.update(cx, |s, cx| s.edit_view(cx, |p| {
            if let Some(id) = view_id {
                p.library_options.categories.insert(id, view);
            } else {
                p.library_sort = view.sort;
                p.library_reversed = view.reversed;
                p.library_display = view.display;
                p.library_card_size = view.size;
                p.library_options.cards = view.cards;
                p.library_filter = view.filter;
                p.library_options.filter_or = view.filter_or;
                p.library_options.tracker_statuses = view.tracker_statuses;
            }
        }));
        self.held = None;
        self.built_view = None;
        self.relayout = true;
        cx.notify();
    }

    pub(super) fn reset_filters(&mut self, cx: &mut Context<Self>) {
        self.filter = Filters::parse("");
        self.filter_or = false;
        self.tracker_statuses.clear();
        self.dynamic_cat = None;
        self.show_dupes = false;
        if self.store.read(cx).prefs().library_options.separate_views {
            self.view_id = None;
        }
        self.query.clear();
        self.ac_matches.clear();
        self.ac_index = 0;
        self.held = None;
        self.search.update(cx, |i, cx| {
            i.clear_on_escape = true;
            i.clear(cx);
        });
        self.save_view(cx);
    }

    pub(super) fn apply_preset(&mut self, preset: &crate::store::LibraryPreset, cx: &mut Context<Self>) {
        self.sort = Sort::from_key(&preset.sort);
        self.reversed = preset.reversed;
        self.display = Display::from_key(&preset.display);
        self.card_size = CardSize::from_key(&preset.size);
        self.cards = preset.cards.clone();
        self.filter = Filters::parse(&preset.filter);
        self.filter_or = preset.filter_or;
        self.tracker_statuses = preset.tracker_statuses.clone();
        self.dynamic_cat = None;
        self.category = None;
        self.group_key.clear();
        self.show_dupes = false;
        if self.store.read(cx).prefs().library_options.separate_views {
            self.view_id = None;
        }
        self.held = None;
        self.query = preset.query.trim().to_string();
        let text = preset.query.clone();
        self.ac_matches.clear();
        self.ac_index = 0;
        self.search.update(cx, |i, cx| {
            i.clear_on_escape = true;
            i.set_text(text, cx);
        });
        if self.sort == Sort::Random {
            self.shuffle = now_ms();
        }
        self.save_view(cx);
    }

    pub(super) fn columns(&mut self, count: usize, cx: &mut Context<Self>) {
        if self.cards.columns != count {
            self.cards.columns = count;
            self.save_view(cx);
        }
    }

    pub(super) fn auto_col_count(&self) -> usize {
        let gap = self.cards.gap_px();
        if self.card_size == CardSize::Large {
            grid(self.width, PAD, gap, self.card_size.width()).0
        } else {
            grid_capped(self.width, PAD, gap, self.card_size.width(), 198.).0
        }
    }

    pub(super) fn display_changed_count(&self, cx: &App) -> usize {
        let p = self.store.read(cx).prefs();
        let c = &self.cards;
        let lo = &p.library_options;
        usize::from(self.display != Display::Comfortable)
            + usize::from(self.card_size != CardSize::Normal)
            + usize::from(c.columns != 0)
            + usize::from(c.title_lines != 0 && c.title_lines != 2)
            + usize::from(!c.aspect.is_empty())
            + usize::from(!c.gap.is_empty())
            + usize::from(!c.card_style.is_empty())
            + usize::from(!c.badge_pos.is_empty())
            + usize::from(c.show_progress_bar)
            + usize::from(c.hide_caught_up_pill)
            + usize::from(c.dim_done)
            + usize::from(c.show_tracked_badge)
            + usize::from(c.show_local_badge)
            + usize::from(c.resume_button)
            + usize::from(c.hide_subtitle)
            + usize::from(lo.hide_cr_shelf)
            + usize::from(lo.hide_cat_counts)
            + usize::from(p.show_empty_categories)
            + usize::from(p.hide_unread_badge)
            + usize::from(p.download_badge)
            + usize::from(p.show_source_badge)
            + usize::from(p.show_lang_badge)
            + usize::from(p.show_status_badge)
            + usize::from(p.library_count_mode == "total")
            + usize::from(!p.scanlator_display.is_empty())
            + usize::from(p.card_glow_off)
            + usize::from(p.card_glow_source == "accent")
    }

    pub(super) fn reset_display_options(&mut self, cx: &mut Context<Self>) {
        self.display = Display::Comfortable;
        self.card_size = CardSize::Normal;
        self.cards = CardOptions::default();
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.hide_unread_badge = false;
                p.download_badge = false;
                p.show_source_badge = false;
                p.show_lang_badge = false;
                p.show_status_badge = false;
                p.library_count_mode.clear();
                p.scanlator_display.clear();
                p.show_empty_categories = false;
                p.card_glow_off = false;
                p.card_glow_source.clear();
                p.library_options.hide_cr_shelf = false;
                p.library_options.hide_cat_counts = false;
            });
        });
        self.save_view(cx);
    }

    pub(super) fn display_layout_icon(d: Display, color: u32) -> AnyElement {
        let box_el = |w: f32, h: f32, r: f32| div().w(u(w)).h(u(h)).rounded(u(r)).bg(rgb(color));
        let inner = match d {
            Display::Comfortable => div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(div().flex().gap(u(2.)).child(box_el(6., 6., 1.5)).child(box_el(6., 6., 1.5)))
                .child(div().flex().gap(u(2.)).child(box_el(6., 6., 1.5)).child(box_el(6., 6., 1.5))),
            Display::Compact => div()
                .flex()
                .flex_col()
                .gap(u(1.5))
                .child(div().flex().gap(u(1.5)).child(box_el(4., 5., 1.)).child(box_el(4., 5., 1.)).child(box_el(4., 5., 1.)))
                .child(div().flex().gap(u(1.5)).child(box_el(4., 5., 1.)).child(box_el(4., 5., 1.)).child(box_el(4., 5., 1.))),
            Display::Cover => div().child(box_el(13., 14., 2.)),
            Display::Panorama => div().flex().flex_col().gap(u(2.)).child(box_el(16., 6., 1.5)).child(box_el(16., 6., 1.5)),
            Display::List => div()
                .flex()
                .flex_col()
                .gap(u(2.5))
                .child(box_el(15., 2., 1.))
                .child(box_el(15., 2., 1.))
                .child(box_el(15., 2., 1.)),
        };
        div().h(u(16.)).flex().items_center().justify_center().child(inner).into_any_element()
    }
}

use crate::store::SeriesOverride;

#[derive(Debug, Clone, PartialEq, Eq)]
enum QTok {
    LParen,
    RParen,
    And,
    Or,
    Not,
    /// `(folded_term, is_closed_quoted_phrase)`.
    Term(String, bool),
}

/// Tokenizes boolean operators (`&&`, `||`, `AND`, `OR`, `!`, `(`, `)`), quoted phrases, and `-negated` terms.
fn tokenize_bool_query(input: &str) -> Vec<QTok> {
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            out.push(QTok::LParen);
            i += 1;
            continue;
        }
        if c == ')' {
            out.push(QTok::RParen);
            i += 1;
            continue;
        }
        if c == '&' && chars.get(i + 1) == Some(&'&') {
            out.push(QTok::And);
            i += 2;
            continue;
        }
        if c == '|' && chars.get(i + 1) == Some(&'|') {
            out.push(QTok::Or);
            i += 2;
            continue;
        }
        if c == '!' && chars.get(i + 1) != Some(&'=') {
            out.push(QTok::Not);
            i += 1;
            continue;
        }
        let mut neg = false;
        if c == '-' && chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
            let next = chars[i + 1];
            if matches!(next, '(' | ')' | '!' | '&' | '|') {
                out.push(QTok::Not);
                i += 1;
                continue;
            }
            neg = true;
            i += 1;
        }
        let mut buf = String::new();
        let mut saw_closed_quote = false;
        let mut saw_unclosed_quote = false;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '(' && chars[i] != ')' {
            if chars[i] == '&' && chars.get(i + 1) == Some(&'&') {
                break;
            }
            if chars[i] == '|' && chars.get(i + 1) == Some(&'|') {
                break;
            }
            if chars[i] == '"' {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && let Some(&next @ ('"' | '\\')) = chars.get(i + 1) {
                        buf.push(next);
                        i += 2;
                    } else {
                        buf.push(chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    saw_closed_quote = true;
                    i += 1;
                } else {
                    saw_unclosed_quote = true;
                }
            } else {
                buf.push(chars[i]);
                i += 1;
            }
        }
        if !buf.is_empty() || saw_closed_quote {
            let quoted_exact = saw_closed_quote && !saw_unclosed_quote;
            if neg {
                out.push(QTok::Not);
                out.push(QTok::Term(crate::text_norm::fold_for_search(&buf), quoted_exact));
            } else if !saw_closed_quote && !saw_unclosed_quote && buf.eq_ignore_ascii_case("AND") {
                out.push(QTok::And);
            } else if !saw_closed_quote && !saw_unclosed_quote && buf.eq_ignore_ascii_case("OR") {
                out.push(QTok::Or);
            } else {
                out.push(QTok::Term(crate::text_norm::fold_for_search(&buf), quoted_exact));
            }
        }
    }
    out
}

/// Validates syntax for saved smart queries (unclosed quotes, unbalanced parens, dangling operators).
pub(super) fn validate_smart_query(input: &str) -> Result<(), String> {
    let mut in_quote = false;
    let mut esc = false;
    let mut depth = 0isize;
    for c in input.chars() {
        if in_quote {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_quote = false;
            }
            continue;
        }
        match c {
            '"' => in_quote = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err("Unmatched closing parenthesis ')'.".into());
                }
            }
            _ => {}
        }
    }
    if in_quote {
        return Err("Unclosed quote '\"'.".into());
    }
    if depth != 0 {
        return Err("Unclosed parenthesis '('.".into());
    }
    let toks = tokenize_bool_query(input);
    if !input.trim().is_empty() && !toks.iter().any(|t| matches!(t, QTok::Term(s, _) if !s.is_empty())) {
        return Err("Query contains no search terms.".into());
    }
    if toks.iter().any(|t| matches!(t, QTok::Term(s, _) if s.is_empty())) {
        return Err("Empty quoted term is not allowed.".into());
    }
    if toks.windows(2).any(|w| matches!(w, [QTok::LParen, QTok::RParen])) {
        return Err("Empty parentheses '()' are not allowed.".into());
    }
    if toks.windows(2).any(|w| matches!(w, [QTok::And | QTok::Or, QTok::And | QTok::Or | QTok::RParen] | [QTok::Not, QTok::And | QTok::Or | QTok::RParen] | [QTok::LParen, QTok::And | QTok::Or])) {
        return Err("Query contains misplaced operator.".into());
    }
    if matches!(toks.first(), Some(QTok::And | QTok::Or)) {
        return Err("Query cannot start with AND / OR.".into());
    }
    if matches!(toks.last(), Some(QTok::And | QTok::Or | QTok::Not)) {
        return Err("Query ends with an incomplete operator.".into());
    }
    for tok in &toks {
        if let QTok::Term(term, _) = tok {
            for prefix in ["title:", "src:", "genre:", "author:", "artist:", "status:", "id:", "tracked:"] {
                if let Some(val) = term.strip_prefix(prefix) {
                    if val.trim().is_empty() {
                        return Err(format!("Prefix '{prefix}' requires a value."));
                    }
                    if prefix == "tracked:" && !matches!(val, "yes" | "true" | "1" | "no" | "false" | "0") {
                        return Err("Prefix 'tracked:' accepts yes/no, true/false, or 1/0.".into());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Bounded Levenshtein edit distance over character slices using caller-owned scratch buffers.
fn edit_chars_within_buf(ac: &[char], bc: &[char], max_d: usize, prev: &mut Vec<usize>, curr: &mut Vec<usize>) -> bool {
    if ac.len().abs_diff(bc.len()) > max_d {
        return false;
    }
    prev.clear();
    prev.extend(0..=bc.len());
    curr.resize(bc.len() + 1, 0);
    for (i, &ca) in ac.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let v = (prev[j] + cost).min(prev[j + 1] + 1).min(curr[j] + 1);
            curr[j + 1] = v;
            row_min = row_min.min(v);
        }
        if row_min > max_d {
            return false;
        }
        std::mem::swap(prev, curr);
    }
    prev[bc.len()] <= max_d
}

/// Checks whether any substring window of a CJK token matches `needle` within `max_d` edits.
/// Uses `min_w = needle.len()` for 1-edit queries to avoid matching unrelated shorter prefixes/suffixes.
fn cjk_window_within(hay: &[char], needle: &[char], max_d: usize, prev: &mut Vec<usize>, curr: &mut Vec<usize>) -> bool {
    if needle.is_empty() || max_d == 0 || hay.len() > 512 || hay.len() <= needle.len() {
        return false;
    }
    let min_w = if max_d == 1 { needle.len() } else { needle.len().saturating_sub(1).max(2) };
    let max_w = (needle.len() + max_d).min(hay.len());
    for w in min_w..=max_w {
        for start in 0..=hay.len() - w {
            if edit_chars_within_buf(&hay[start..start + w], needle, max_d, prev, curr) {
                return true;
            }
        }
    }
    false
}

/// Matches a pre-folded title string against a pre-folded query string.
fn fuzzy_title_hit_folded(title_f: &str, needle_f: &str) -> bool {
    if needle_f.is_empty() {
        return false;
    }
    if title_f.contains(needle_f) {
        return true;
    }
    let n_key: String = needle_f.chars().filter(|&c| crate::text_norm::is_search_key_char(c)).collect();
    let n_key_len = n_key.chars().count();
    let n_key_cjk_count = n_key.chars().filter(|&c| crate::text_norm::is_cjk_char(c)).count();
    let n_key_cjk_dom = n_key_cjk_count >= 2 && n_key_cjk_count * 2 >= n_key_len;
    if n_key_len >= 6 || (n_key_cjk_dom && n_key_len >= 2) {
        let t_key: String = title_f.chars().filter(|&c| crate::text_norm::is_search_key_char(c)).collect();
        if t_key.contains(&n_key) {
            return true;
        }
    }
    let words: Vec<(&str, Vec<char>)> = title_f
        .split(|c: char| !crate::text_norm::is_search_key_char(c))
        .filter(|w| !w.is_empty())
        .map(|w| (w, w.chars().collect()))
        .collect();
    let query_words: Vec<&str> = needle_f
        .split(|c: char| !crate::text_norm::is_search_key_char(c))
        .filter(|w| !w.is_empty())
        .collect();
    if query_words.is_empty() || words.is_empty() {
        return false;
    }
    let mut prev = Vec::new();
    let mut curr = Vec::new();
    query_words.iter().all(|qw| {
        let qc: Vec<char> = qw.chars().collect();
        let len = qc.len();
        let cjk_count = qc.iter().copied().filter(|&c| crate::text_norm::is_cjk_char(c)).count();
        let cjk_dom = cjk_count >= 2 && cjk_count * 2 >= len;
        let max_d = if cjk_dom {
            if len >= 6 { 2 } else if len >= 3 { 1 } else { 0 }
        } else if len >= 7 {
            2
        } else if len >= 4 {
            1
        } else {
            0
        };
        words.iter().any(|(tw_s, tw_c)| {
            if tw_s.contains(qw) {
                return true;
            }
            if max_d > 0 && edit_chars_within_buf(tw_c, &qc, max_d, &mut prev, &mut curr) {
                return true;
            }
            cjk_dom
                && max_d > 0
                && tw_c.iter().copied().any(crate::text_norm::is_cjk_char)
                && cjk_window_within(tw_c, &qc, max_d, &mut prev, &mut curr)
        })
    })
}

/// Unicode-normalized, word-order, CJK-aware, and typo-tolerant match against a title string.
pub(crate) fn fuzzy_title_hit(title: &str, needle: &str) -> bool {
    let title_f = crate::text_norm::fold_for_search(title);
    let needle_f = crate::text_norm::fold_for_search(needle);
    fuzzy_title_hit_folded(&title_f, &needle_f)
}

fn eval_term(s: &Series, ov: Option<&SeriesOverride>, tok: &str, allow_fuzzy: bool) -> bool {
    let titles = || {
        let raw_title = crate::text_norm::fold_for_search(s.title());
        let title = ov
            .map(|o| o.title.trim())
            .filter(|t| !t.is_empty())
            .map(crate::text_norm::fold_for_search)
            .unwrap_or_else(|| raw_title.clone());
        (title, raw_title)
    };
    if let Some(val) = tok.strip_prefix("title:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        let (title, raw_title) = titles();
        return if allow_fuzzy {
            fuzzy_title_hit_folded(&title, &val_f)
                || (raw_title != title && fuzzy_title_hit_folded(&raw_title, &val_f))
        } else {
            title.contains(&val_f) || (raw_title != title && raw_title.contains(&val_f))
        };
    }
    if let Some(val) = tok.strip_prefix("src:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        return if val_f == "local" {
            s.source == crate::local::SOURCE_ID
        } else {
            let src_name = crate::text_norm::fold_for_search(&s.source_name);
            let src_id = crate::text_norm::fold_for_search(&s.source);
            // Exact ID match prevents short queries like `src:1` from matching most 64-bit source IDs.
            src_id == val_f || src_name.contains(&val_f)
        };
    }
    if let Some(val) = tok.strip_prefix("id:") {
        if val.is_empty() {
            return false;
        }
        return s.tracks.iter().any(|t| {
            (t.media_id > 0 && t.media_id.to_string() == val)
                || (t.library_id > 0 && t.library_id.to_string() == val)
        });
    }
    if let Some(val) = tok.strip_prefix("tracked:") {
        let val_f = crate::text_norm::fold_for_search(val);
        return match val_f.as_str() {
            "yes" | "true" | "1" => !s.tracks.is_empty(),
            "no" | "false" | "0" => s.tracks.is_empty(),
            _ => false,
        };
    }
    if let Some(val) = tok.strip_prefix("artist:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        let artist = crate::text_norm::fold_for_search(
            ov.map(|o| o.artist.trim())
                .filter(|t| !t.is_empty())
                .or_else(|| s.manga["artist"].as_str())
                .unwrap_or(""),
        );
        return artist.contains(&val_f);
    }
    if let Some(val) = tok.strip_prefix("author:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        let author = crate::text_norm::fold_for_search(
            ov.map(|o| o.author.trim())
                .filter(|t| !t.is_empty())
                .or_else(|| s.manga["author"].as_str())
                .unwrap_or(""),
        );
        let artist = crate::text_norm::fold_for_search(
            ov.map(|o| o.artist.trim())
                .filter(|t| !t.is_empty())
                .or_else(|| s.manga["artist"].as_str())
                .unwrap_or(""),
        );
        return author.contains(&val_f) || artist.contains(&val_f);
    }
    if let Some(val) = tok.strip_prefix("genre:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        let ov_genre = ov.map(|o| o.genre.trim());
        return series_genres(s, ov_genre).iter().any(|g| g.contains(&val_f));
    }
    if let Some(val) = tok.strip_prefix("status:") {
        let val_f = crate::text_norm::fold_for_search(val);
        if val_f.is_empty() {
            return false;
        }
        let st_num = s.effective_status(ov);
        let labels: &[&str] = match st_num {
            Some(1) => &["ongoing"],
            Some(2) => &["completed"],
            Some(3) => &["licensed"],
            Some(4) => &["publishing finished"],
            Some(5) => &["cancelled", "canceled"],
            Some(6) => &["hiatus"],
            _ => &["unknown"],
        };
        return labels.iter().any(|l| l.contains(&val_f));
    }
    let tok_f = crate::text_norm::fold_for_search(tok);
    if tok_f.is_empty() {
        return false;
    }
    let (title, raw_title) = titles();
    let src_name = crate::text_norm::fold_for_search(&s.source_name);
    if allow_fuzzy {
        fuzzy_title_hit_folded(&title, &tok_f)
            || (raw_title != title && fuzzy_title_hit_folded(&raw_title, &tok_f))
            || src_name.contains(&tok_f)
    } else {
        title.contains(&tok_f)
            || (raw_title != title && raw_title.contains(&tok_f))
            || src_name.contains(&tok_f)
    }
}

struct BoolParser<'a> {
    toks: &'a [QTok],
    pos: usize,
    series: &'a Series,
    ov: Option<&'a SeriesOverride>,
}

impl BoolParser<'_> {
    fn parse_or(&mut self, allow_fuzzy: bool) -> Option<bool> {
        let mut v = self.parse_and(allow_fuzzy);
        while self.toks.get(self.pos) == Some(&QTok::Or) {
            self.pos += 1;
            if let Some(rhs) = self.parse_and(allow_fuzzy) {
                v = Some(v.unwrap_or(false) || rhs);
            }
        }
        v
    }

    fn parse_and(&mut self, allow_fuzzy: bool) -> Option<bool> {
        let mut v = self.parse_unary(allow_fuzzy);
        loop {
            match self.toks.get(self.pos) {
                Some(QTok::And) => {
                    self.pos += 1;
                    if let Some(rhs) = self.parse_unary(allow_fuzzy) {
                        v = Some(v.unwrap_or(true) && rhs);
                    }
                }
                Some(QTok::Not | QTok::LParen | QTok::Term(_, _)) => {
                    if let Some(rhs) = self.parse_unary(allow_fuzzy) {
                        v = Some(v.unwrap_or(true) && rhs);
                    }
                }
                _ => break,
            }
        }
        v
    }

    fn parse_unary(&mut self, allow_fuzzy: bool) -> Option<bool> {
        match self.toks.get(self.pos) {
            Some(QTok::Not) => {
                self.pos += 1;
                Some(!self.parse_unary(false).unwrap_or(true))
            }
            Some(QTok::LParen) => {
                self.pos += 1;
                let v = self.parse_or(allow_fuzzy);
                if self.toks.get(self.pos) == Some(&QTok::RParen) {
                    self.pos += 1;
                }
                v
            }
            Some(QTok::Term(t, quoted)) => {
                self.pos += 1;
                Some(eval_term(self.series, self.ov, t, allow_fuzzy && !*quoted))
            }
            _ => None,
        }
    }
}

/// Matches smart tokens, boolean operators (`&&`, `||`, `AND`, `OR`, `!`, `-`, `()`),
/// `title:`, `src:`, `id:`, `author:`, `artist:`, `genre:`, `status:`, `tracked:`, `"phrase"`,
/// and fuzzy typo/word-order search.
pub(super) fn matches_smart_query_ov(s: &Series, ov: Option<&SeriesOverride>, raw_query: &str) -> bool {
    if raw_query.trim().is_empty() {
        return true;
    }
    let toks = tokenize_bool_query(raw_query);
    if toks.is_empty() {
        return false;
    }
    let mut parser = BoolParser { toks: &toks, pos: 0, series: s, ov };
    let mut acc: Option<bool> = None;
    while parser.pos < parser.toks.len() {
        if parser.toks[parser.pos] == QTok::RParen {
            parser.pos += 1;
            continue;
        }
        if let Some(next) = parser.parse_or(true) {
            acc = Some(acc.unwrap_or(true) && next);
        } else {
            parser.pos += 1;
        }
    }
    acc.unwrap_or(false)
}

#[cfg(test)]
pub(super) fn matches_smart_query(s: &Series, override_genre: Option<&str>, raw_query: &str) -> bool {
    let ov = override_genre.map(|g| SeriesOverride { genre: g.to_owned(), ..SeriesOverride::default() });
    matches_smart_query_ov(s, ov.as_ref(), raw_query)
}

/// Quote-aware split yielding `(prefix_before_last_token, last_token)` so quoted values with
/// spaces (e.g. `src:"Manga D` or `genre:"Sci F`) stay intact during autocomplete.
fn split_last_token(raw: &str) -> (&str, &str) {
    let mut in_quote = false;
    let mut esc = false;
    let mut split = 0usize;
    let mut chars = raw.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if in_quote {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_quote = false;
            }
            continue;
        }
        if c == '"' {
            in_quote = true;
        } else if c.is_whitespace() || c == '(' {
            split = idx + c.len_utf8();
        } else if matches!(c, '&' | '|') && chars.peek().is_some_and(|&(_, nc)| nc == c) {
            chars.next();
            split = idx + 2;
        }
    }
    (&raw[..split], &raw[split..])
}

fn format_ac_value(prefix: &str, value: &str, force_quote: bool) -> String {
    let needs_quote = force_quote
        || value.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '(' | ')'))
        || value.contains("&&")
        || value.contains("||");
    if needs_quote {
        let mut escaped = String::with_capacity(value.len());
        for c in value.chars() {
            if matches!(c, '"' | '\\') {
                escaped.push('\\');
            }
            escaped.push(c);
        }
        format!("{prefix}\"{escaped}\"")
    } else {
        format!("{prefix}{value}")
    }
}

/// True when `v` is already a closed quoted literal (`"..."` with unescaped closing quote).
fn is_closed_quoted_value(v: &str) -> bool {
    let Some(rest) = v.strip_prefix('"') else { return false };
    let mut esc = false;
    let mut last_idx = None;
    for (i, c) in rest.char_indices() {
        if esc {
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == '"' {
            last_idx = Some(i);
            break;
        }
    }
    last_idx.is_some_and(|i| i + 1 == rest.len())
}

/// Returns up to 12 matching autocomplete suggestions for the Library search box (supporting
/// quoted values with spaces, `artist:`, `"publishing finished"`, and multi-match Tab cycling).
pub(super) fn autocomplete_candidates(raw: &str, sources: &[String], genres: &[String]) -> Vec<String> {
    let (prefix_part, last) = split_last_token(raw);
    let mut body = last;
    while let Some(rest) = body.strip_prefix('-').or_else(|| body.strip_prefix('!')) {
        body = rest;
    }
    let neg = &last[..last.len() - body.len()];
    if body.is_empty() {
        return vec![];
    }
    let lower = crate::text_norm::fold_for_search(body);
    fn strip_quotes(v: &str) -> (bool, String) {
        if let Some(rest) = v.strip_prefix('"') {
            let mut out = String::with_capacity(rest.len());
            let mut chars = rest.chars();
            while let Some(c) = chars.next() {
                if c == '\\' && let Some(next @ ('"' | '\\')) = chars.next() {
                    out.push(next);
                } else {
                    out.push(c);
                }
            }
            (true, out)
        } else {
            (false, v.to_owned())
        }
    }
    let mut matches: Vec<String> = if let Some(raw_val) = lower.strip_prefix("status:") {
        if is_closed_quoted_value(raw_val) { return vec![]; }
        let (quoted, val) = strip_quotes(raw_val);
        ["ongoing", "completed", "licensed", "publishing finished", "cancelled", "hiatus"]
            .into_iter()
            .filter(|st| st.starts_with(val.as_str()) && (val.is_empty() || *st != val))
            .map(|st| format_ac_value("status:", st, quoted))
            .collect()
    } else if let Some(raw_val) = lower.strip_prefix("tracked:") {
        if is_closed_quoted_value(raw_val) { return vec![]; }
        let (quoted, val) = strip_quotes(raw_val);
        ["yes", "no"]
            .into_iter()
            .filter(|t| t.starts_with(val.as_str()) && (val.is_empty() || *t != val))
            .map(|t| format_ac_value("tracked:", t, quoted))
            .collect()
    } else if let Some(raw_val) = lower.strip_prefix("src:") {
        if is_closed_quoted_value(raw_val) { return vec![]; }
        let (quoted, val) = strip_quotes(raw_val);
        std::iter::once("local")
            .chain(sources.iter().map(String::as_str).filter(|s| !s.eq_ignore_ascii_case("local")))
            .filter(|s| {
                let sf = crate::text_norm::fold_for_search(s);
                sf.starts_with(val.as_str()) && (val.is_empty() || sf != val)
            })
            .map(|s| format_ac_value("src:", s, quoted))
            .collect()
    } else if let Some(raw_val) = lower.strip_prefix("genre:") {
        if is_closed_quoted_value(raw_val) { return vec![]; }
        let (quoted, val) = strip_quotes(raw_val);
        genres
            .iter()
            .filter(|g| {
                let gf = crate::text_norm::fold_for_search(g);
                gf.starts_with(val.as_str()) && (val.is_empty() || gf != val)
            })
            .map(|g| format_ac_value("genre:", g, quoted))
            .collect()
    } else {
        ["title:", "src:", "genre:", "author:", "artist:", "status:", "tracked:", "id:"]
            .into_iter()
            .filter(|p| p.starts_with(&lower) && *p != lower)
            .map(str::to_owned)
            .collect()
    };
    matches.truncate(12);
    matches.into_iter().map(|r| format!("{prefix_part}{neg}{r}")).collect()
}

/// First autocomplete completion for the Library search box (kept for direct unit tests).
#[cfg(test)]
pub(super) fn autocomplete_library_query(raw: &str, sources: &[String], genres: &[String]) -> Option<String> {
    autocomplete_candidates(raw, sources, genres).into_iter().next()
}

#[test]
fn boolean_fuzzy_and_autocomplete_work() {
    let s = Series {
        source: crate::local::SOURCE_ID.into(),
        source_name: "Local source".into(),
        manga: serde_json::json!({
            "title": "Solo Leveling: Ragnarok",
            "author": "Daul",
            "status": 1,
            "genre": "Action, Fantasy"
        }),
        in_library: true,
        added_at: 0,
        chapters: Arc::new(vec![]),
        progress: None,
        hidden_scanlators: vec![],
        scanlators_chosen: false,
        sync: None,
        sync1: None,
        marks: Default::default(),
        bookmarks: Default::default(),
        categories: vec![],
        tracks: vec![],
        independent_chapters: false,
        history_cleared_at: 0,
        chapter_progress: Default::default(),
        reader: None,
        auto_download: None,
        chapter_count: 0,
        unread_count: 0,
        chapters_loaded: true,
        db_key: None,
    };
    assert!(matches_smart_query_ov(&s, None, "(genre:romance || genre:action) && !status:completed"));
    assert!(!matches_smart_query_ov(&s, None, "(genre:romance || genre:comedy) && title:solo"));
    assert!(matches_smart_query_ov(&s, None, "ragnarok solo"));
    assert!(matches_smart_query_ov(&s, None, "levling"));
    let ov = SeriesOverride { title: "Custom Horizon".into(), status: Some(2), artist: "Jin".into(), ..SeriesOverride::default() };
    assert!(matches_smart_query_ov(&s, Some(&ov), "title:horizon status:completed author:jin"));
    assert!(matches_smart_query_ov(&s, Some(&ov), "artist:jin"));
    assert!(!matches_smart_query_ov(&s, Some(&ov), "artist:daul"));
    assert_eq!(autocomplete_library_query("ge", &[], &[]), Some("genre:".into()));
    assert_eq!(autocomplete_library_query("art", &[], &[]), Some("artist:".into()));
    assert_eq!(autocomplete_library_query("status:co", &[], &[]), Some("status:completed".into()));
    assert_eq!(autocomplete_library_query("genre:ac", &[], &["Action".into()]), Some("genre:Action".into()));
    assert_eq!(autocomplete_library_query("action src:lo", &[], &[]), Some("action src:local".into()));
    assert_eq!(autocomplete_library_query("action\u{3000}ge", &[], &[]), Some("action\u{3000}genre:".into()));
    assert_eq!(autocomplete_library_query("action\u{00A0}status:co", &[], &[]), Some("action\u{00A0}status:completed".into()));
    assert_eq!(autocomplete_library_query("漢字\u{3000}", &[], &[]), None);

    // L6.1.3a parser edge-case regressions.
    assert!(!matches_smart_query_ov(&s, None, "nonexistent ||"));
    assert!(matches_smart_query_ov(&s, None, "solo ||"));
    assert!(!matches_smart_query_ov(&s, None, "||"));
    assert!(!matches_smart_query_ov(&s, None, "&&"));
    assert!(!matches_smart_query_ov(&s, None, "!"));
    assert!(!matches_smart_query_ov(&s, None, "()"));
    assert!(!matches_smart_query_ov(&s, None, "\"\""));
    assert!(!matches_smart_query_ov(&s, None, "\""));
    assert!(matches_smart_query_ov(&s, None, "\"solo leveling"));
    assert!(!matches_smart_query_ov(&s, None, "\"levling\""));
    assert!(matches_smart_query_ov(&s, None, "title:\"solo leveling\""));
    // `!(a || b)` must keep strict exact matching inside parens (no fuzzy re-enable).
    assert!(matches_smart_query_ov(&s, None, "!(levling || naruto)"));
    assert!(!matches_smart_query_ov(&s, None, "!(leveling || naruto)"));
    // Empty prefixes and unknown `tracked:` values must not match all.
    assert!(!matches_smart_query_ov(&s, None, "title:"));
    assert!(!matches_smart_query_ov(&s, None, "src:"));
    assert!(!matches_smart_query_ov(&s, None, "genre:"));
    assert!(!matches_smart_query_ov(&s, None, "author:"));
    assert!(!matches_smart_query_ov(&s, None, "artist:"));
    assert!(!matches_smart_query_ov(&s, None, "status:"));
    assert!(!matches_smart_query_ov(&s, None, "id:"));
    assert!(!matches_smart_query_ov(&s, None, "tracked:"));
    assert!(!matches_smart_query_ov(&s, None, "tracked:foo"));
    // Status 4 matches both `publishing` and `finished`.
    let pub_fin = Series::new("2499283573021220255".into(), "MangaDex".into(), json!({ "title": "X", "status": 4 }));
    assert!(matches_smart_query_ov(&pub_fin, None, "status:publishing"));
    assert!(matches_smart_query_ov(&pub_fin, None, "status:finished"));
    assert!(matches_smart_query_ov(&pub_fin, None, "status:\"publishing finished\""));
    // `src:` matches exact source ID or substring name, never partial numeric IDs.
    assert!(matches_smart_query_ov(&pub_fin, None, "src:2499283573021220255"));
    assert!(!matches_smart_query_ov(&pub_fin, None, "src:2499"));
    assert!(matches_smart_query_ov(&pub_fin, None, "src:dex"));
    // Quoted autocomplete & multi-match candidates.
    assert_eq!(
        autocomplete_library_query("genre:\"Sci F", &[], &["Sci Fi".into()]),
        Some("genre:\"Sci Fi\"".into())
    );
    assert_eq!(
        autocomplete_candidates("src:\"Man", &["MangaDex".into(), "Manga Plus".into()], &[]),
        vec!["src:\"MangaDex\"".to_string(), "src:\"Manga Plus\"".to_string()]
    );
    assert_eq!(
        autocomplete_candidates("status:p", &[], &[]),
        vec!["status:\"publishing finished\"".to_string()]
    );
    assert_eq!(autocomplete_candidates("status:", &[], &[]).len(), 6);
    assert!(validate_smart_query("genre:action && !status:completed").is_ok());
    assert!(validate_smart_query("title:\"unclosed").is_err());
    assert!(validate_smart_query("(genre:action").is_err());
    assert!(validate_smart_query("genre:action ||").is_err());
    assert!(validate_smart_query("()").is_err());

    // L6.1.3a 2-auditor hardening regressions.
    assert!(!matches_smart_query_ov(&s, None, "-(solo || naruto)"));
    assert!(matches_smart_query_ov(&s, None, "-(naruto || bleach)"));
    assert!(!matches_smart_query_ov(&s, None, "! solo"));
    assert!(!matches_smart_query_ov(&s, None, "! && solo"));
    assert!(!matches_smart_query_ov(&s, None, "! || nonexistent"));
    assert!(matches_smart_query_ov(&s, None, "! || solo"));
    assert!(validate_smart_query("! || solo").is_err());
    assert!(!matches_smart_query_ov(&s, None, "solo && !()"));
    assert!(!matches_smart_query_ov(&s, None, "solo ) nonexistent"));
    assert!(!matches_smart_query_ov(&s, None, "nonexistent ) || solo"));
    assert!(matches_smart_query_ov(&s, None, "!\"\" solo"));
    assert!(!matches_smart_query_ov(&s, None, "!\"\" nonexistent"));
    assert!(!matches_smart_query_ov(&s, None, "solo \"\""));
    assert!(validate_smart_query("!\"\" solo").is_err());
    assert!(validate_smart_query("! foo").is_ok());
    assert!(matches_smart_query_ov(&s, None, "! naruto"));
    assert!(validate_smart_query("!").is_err());
    assert!(validate_smart_query("a && !").is_err());
    assert!(validate_smart_query("\"a\\\\\" &&").is_err());
    assert_eq!(tokenize_bool_query("title:\"a\\\\\" && bar").len(), 3);
    let mut untracked_lib = s.clone();
    untracked_lib.tracks.push(crate::store::Track { tracker: 1, media_id: 99, library_id: 0, ..Default::default() });
    assert!(!matches_smart_query_ov(&untracked_lib, None, "id:0"));
    assert!(matches_smart_query_ov(&untracked_lib, None, "id:99"));
    assert!(!matches_smart_query_ov(&Series::new("s".into(), "S".into(), json!({"status": 5})), None, "status:\"d c\""));
    assert!(matches_smart_query_ov(&Series::new("s".into(), "S".into(), json!({"status": 5})), None, "status:canceled"));
    assert_eq!(autocomplete_candidates("genre:\"a b\"", &[], &["a b".into(), "a b c".into()]), Vec::<String>::new());
    assert_eq!(format_ac_value("src:", "Scans \"A\"\\", false), "src:\"Scans \\\"A\\\"\\\\\"");
    assert_eq!(
        autocomplete_candidates("src:\"Scans \\\"A", &["Scans \"A\"\\".into()], &[]),
        vec!["src:\"Scans \\\"A\\\"\\\\\"".to_string()]
    );
    assert!(validate_smart_query("title:").is_err());
    assert!(validate_smart_query("title:\"\"").is_err());
    assert!(validate_smart_query("tracked:foo").is_err());
    assert!(validate_smart_query("tracked:YES").is_ok());
    assert_eq!(autocomplete_candidates("solo&&ge", &[], &[]), vec!["solo&&genre:".to_string()]);
    assert_eq!(autocomplete_candidates("src:lo", &["local".into(), "Localize".into()], &[]), vec!["src:local".to_string(), "src:Localize".to_string()]);
}

/// Extracts Unicode-folded genres from `SeriesOverride.genre` (when non-empty) or `s.manga["genre"]`.
pub(super) fn series_genres(s: &Series, override_genre: Option<&str>) -> Vec<String> {
    if let Some(raw) = override_genre.map(str::trim).filter(|g| !g.is_empty()) {
        return raw
            .split(',')
            .map(|x| crate::text_norm::fold_for_search(x.trim()))
            .filter(|x| !x.is_empty())
            .collect();
    }
    match &s.manga["genre"] {
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|g| g.as_str().map(|x| crate::text_norm::fold_for_search(x.trim())))
            .filter(|x| !x.is_empty())
            .collect(),
        serde_json::Value::String(raw) => raw
            .split(',')
            .map(|x| crate::text_norm::fold_for_search(x.trim()))
            .filter(|x| !x.is_empty())
            .collect(),
        _ => vec![],
    }
}

/// Higher weight for series matching earlier tags in `prefs.tag_sort_tags`.
pub(super) fn tag_priority_score(s: &Series, override_genre: Option<&str>, tags: &[String]) -> usize {
    if tags.is_empty() {
        return 0;
    }
    let genres = series_genres(s, override_genre);
    let n = tags.len();
    tags.iter()
        .enumerate()
        .filter(|(_, tag)| genres.iter().any(|g| g.contains(tag.as_str())))
        .map(|(i, _)| n - i)
        .sum()
}

#[test]
fn smart_query_and_tag_priority_work_with_comma_separated_strings() {
    let s = Series {
        source: crate::local::SOURCE_ID.into(),
        source_name: "Local source".into(),
        manga: serde_json::json!({
            "title": "Omniscient Reader",
            "author": "Sing Shong",
            "status": 1,
            "genre": "Action, Manhwa, Fantasy"
        }),
        in_library: true,
        added_at: 0,
        chapters: Arc::new(vec![]),
        progress: None,
        hidden_scanlators: vec![],
        scanlators_chosen: false,
        sync: None,
        sync1: None,
        marks: Default::default(),
        bookmarks: Default::default(),
        categories: vec![],
        tracks: vec![],
        independent_chapters: false,
        history_cleared_at: 0,
        chapter_progress: Default::default(),
        reader: None,
        auto_download: None,
        chapter_count: 0,
        unread_count: 0,
        chapters_loaded: true,
        db_key: None,
    };
    assert!(matches_smart_query(&s, None, "genre:manhwa status:ongoing"));
    assert!(!matches_smart_query(&s, None, "genre:romance"));
    assert!(matches_smart_query(&s, Some("Romance, Drama"), "genre:romance"));
    assert!(!matches_smart_query(&s, Some("Romance, Drama"), "genre:manhwa"));
    let tags = vec!["manhwa".into(), "fantasy".into()];
    assert_eq!(tag_priority_score(&s, None, &tags), 3);
    assert_eq!(tag_priority_score(&s, Some("Fantasy"), &tags), 1);
}

#[test]
fn smart_query_and_tag_priority_work() {
    let s = Series {
        source: crate::local::SOURCE_ID.into(),
        source_name: "Local source".into(),
        manga: serde_json::json!({
            "title": "Solo Leveling",
            "author": "Chugong",
            "status": 2,
            "genre": ["Action", "Manhwa", "Fantasy"]
        }),
        in_library: true,
        added_at: 0,
        chapters: Arc::new(vec![]),
        progress: None,
        hidden_scanlators: vec![],
        scanlators_chosen: false,
        sync: None,
        sync1: None,
        marks: Default::default(),
        bookmarks: Default::default(),
        categories: vec![],
        tracks: vec![],
        independent_chapters: false,
        history_cleared_at: 0,
        chapter_progress: Default::default(),
        reader: None,
        auto_download: None,
        chapter_count: 0,
        unread_count: 0,
        chapters_loaded: true,
        db_key: None,
    };
    assert!(matches_smart_query(&s, None, "src:local \"solo leveling\""));
    assert!(matches_smart_query(&s, None, "author:chugong status:completed genre:manhwa tracked:no"));
    assert!(!matches_smart_query(&s, None, "-genre:manhwa solo"));
    assert!(!matches_smart_query(&s, None, "tracked:yes"));
    assert!(!matches_smart_query(&s, None, "status:ongoing"));
    assert_eq!(tag_priority_score(&s, None, &["manhwa".into(), "drama".into(), "action".into()]), 4);
}

#[test]
fn multiple_filters_cycle_and_restore_legacy_keys() {
    let mut filters = Filters::parse("unread");
    assert_eq!(filters.cycle(Filter::Tracked), "unread,tracked");
    let saved = filters.cycle(Filter::Tracked);
    assert_eq!(Filters::parse(&saved), filters);
    assert_eq!(filters.state(Filter::Tracked), -1);
    assert_eq!(filters.cycle(Filter::Tracked), "unread");
    assert_eq!(filters.cycle(Filter::All), "");
}

#[test]
fn grouping_uses_source_ids_and_distinguishes_series_status() {
    let s = Series::new("source-1".into(), "Example".into(), json!({"status": 6}));
    assert!(Group::Status.matches_with_status("Hiatus", &s, s.manga["status"].as_i64()));
    assert!(!Group::Status.matches_with_status("Ongoing", &s, s.manga["status"].as_i64()));
    assert!(Group::Status.matches_with_status("Ongoing", &s, Some(1)));
    assert!(!Group::Sources.matches_with_status("Example", &s, s.manga["status"].as_i64()));
    assert!(Group::Sources.matches_with_status("source-1", &s, s.manga["status"].as_i64()));
    for group in Group::ALL { assert!(group.matches_with_status("", &s, s.manga["status"].as_i64())); }
}

#[test]
fn smart_query_matches_both_override_and_raw_title() {
    let s = Series::new("src".into(), "Src".into(), json!({ "url": "/x", "title": "Original Raw Name" }));
    let ov = SeriesOverride { title: "Renamed English Title".into(), author: "   ".into(), ..Default::default() };
    assert!(matches_smart_query_ov(&s, Some(&ov), "title:renamed"));
    assert!(matches_smart_query_ov(&s, Some(&ov), "title:original"));
    assert!(matches_smart_query_ov(&s, Some(&ov), "raw name"));
}

#[test]
fn fuzzy_title_hit_handles_cjk_and_unicode_folding() {
    // CJK typos and window matching inside longer spaceless tokens.
    assert!(fuzzy_title_hit("鬼滅の刃", "鬼滅刃"));
    assert!(fuzzy_title_hit("鬼滅の刃 外伝", "鬼滅刃"));
    assert!(fuzzy_title_hit("とある科学の超電磁砲T", "超電滋砲"));
    assert!(fuzzy_title_hit("進撃の巨人", "進撃 巨人"));
    assert!(!fuzzy_title_hit("鬼滅の刃", "あいう"));

    // Kana, Hangul NFD/NFC, Arabic, full-width, and Latin diacritics.
    assert!(fuzzy_title_hit("ナルト疾風伝", "ﾅﾙﾄ"));
    assert!(fuzzy_title_hit("ドラゴンボール", "どらごん"));
    assert!(fuzzy_title_hit("한글 만화", "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}"));
    assert!(fuzzy_title_hit("الفارس الأسود", "الفارس الاسود"));
    assert!(fuzzy_title_hit("Café!", "cafe"));
    assert!(fuzzy_title_hit("Ｓｏｌｏ　Ｌｅｖｅｌｉｎｇ", "sololeveling"));
    assert!(fuzzy_title_hit("One Piece", "piece one"));
    assert!(!fuzzy_title_hit("One Piece", "xyz"));

    // False-positive regressions caught in L6.1.2 audit.
    assert!(!fuzzy_title_hit("異世界魔王と召喚少女", "異世界食堂"));
    assert!(!fuzzy_title_hit("Absolute Duo", "鬼ab"));
    assert!(!fuzzy_title_hit("Weathering With You", "theのa"));
    assert!(!fuzzy_title_hit("鬼10", "鬼12"));
    assert!(!fuzzy_title_hit("One Piece", "nep"));
    assert!(!fuzzy_title_hit("One Piece", "\u{200B}"));
    assert!(fuzzy_title_hit("ΦΩΣ", "φως"));
    assert!(fuzzy_title_hit("あ\u{3099}いう えお", "あ\u{3099}いえ"));
    assert!(!fuzzy_title_hit("あいう えお", "あ\u{3099}いえ"));
    assert!(fuzzy_title_hit("が", "か\u{309B}"));
    assert_eq!(autocomplete_library_query("genre:café", &[], &["cafe".into()]), None);
    assert_eq!(autocomplete_library_query("src:cafe", &["Café Scans".into()], &[]), Some("src:\"Café Scans\"".into()));
    let s = Series::new("src".into(), "Src".into(), json!({ "url": "/x", "title": "ΦΩΣ" }));
    assert!(matches_smart_query_ov(&s, None, "ΦΩΣ"));
    assert!(!matches_smart_query_ov(&s, None, "!title:ΦΩΣ"));
    assert!(!matches_smart_query_ov(&s, None, "\u{200B}"));
    assert!(matches_smart_query_ov(&s, None, "tracked:ｎｏ"));
    let mut tracked_s = s.clone();
    tracked_s.tracks.push(crate::store::Track::default());
    assert!(!matches_smart_query_ov(&tracked_s, None, "tracked:ｎｏ"));
    assert!(matches_smart_query_ov(&Series::new("src".into(), "Src".into(), json!({ "status": 1 })), None, "status:ｏｎｇｏｉｎｇ"));
}

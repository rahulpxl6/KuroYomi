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

    pub(super) fn cycle(&mut self, f: Filter) -> String {
        if f == Filter::All {
            *self = Self::default();
        } else {
            self.0[f as usize] = match self.state(f) { 0 => 1, 1 => -1, _ => 0 };
        }
        self.active().map(|(f, yes)| format!("{}{}", if yes { "" } else { "-" }, f.key())).collect::<Vec<_>>().join(",")
    }

    pub(super) fn label(self, f: Filter) -> String {
        match self.state(f) {
            -1 => format!("− {}", f.label()),
            1 if f != Filter::All => format!("+ {}", f.label()),
            _ => f.label().into(),
        }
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

    fn key(self, s: &Series) -> &str {
        if self == Self::Sources { return &s.source }
        match s.manga["status"].as_i64() {
            Some(1) => "Ongoing",
            Some(2) => "Completed",
            Some(3) => "Licensed",
            Some(4) => "Publishing finished",
            Some(5) => "Cancelled",
            Some(6) => "Hiatus",
            _ => "Unknown",
        }
    }

    pub(super) fn matches(self, selected: &str, s: &Series) -> bool {
        selected.is_empty() || self.key(s) == selected
    }
}

impl Library {
    pub(super) fn group_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_wrap().items_center().gap(u(6.))
            .child(Self::section_title("GROUP"))
            .children(Group::ALL.map(|g| crate::ui::scope_tab(g.label(), g.label(), None, self.group == g)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.group = g;
                    this.shelf_dirty = true;
                    this.built_view = None;
                    this.group_key.clear();
                    this.category = None;
                    this.relayout = true;
                    this.cat_scroll.set_offset(Default::default());
                    this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.group = g.label().into()));
                    cx.notify();
                }))));
        if matches!(self.group, Group::Sources | Group::Status) {
            let mut counts = std::collections::BTreeMap::new();
            for s in &self.series[..self.library_len] {
                if self.is_hidden(s, cx) { continue }
                let key = self.group.key(s);
                let label = if self.group == Group::Sources { s.source_name.as_str() } else { key };
                *counts.entry((label, key)).or_insert(0usize) += 1;
            }
            let buttons = std::iter::once((("All", ""), counts.values().sum())).chain(counts)
                .enumerate().map(|(i, ((label, key), n))| {
                    let key = key.to_owned();
                    crate::ui::scope_tab(("group-choice", i), label, Some(n), self.group_key == key)
                        .flex_none().on_click(cx.listener(move |this, _, _, cx| {
                            this.group_key = key.clone();
                            this.shelf_dirty = true;
                            this.built_view = None;
                            this.relayout = true;
                            cx.notify();
                        }))
                });
            row = row.child(div().id("groups").w_full().flex().gap(u(4.)).overflow_x_scroll()
                .restrict_scroll_to_axis().track_scroll(&self.cat_scroll).children(buttons));
        }
        row.into_any_element()
    }

    pub(super) fn is_hidden(&self, s: &Series, cx: &App) -> bool {
        let hidden = &self.store.read(cx).prefs().hidden_categories;
        !self.show_hidden_cats && !s.categories.is_empty() && s.categories.iter().all(|id| hidden.contains(id))
    }

    pub(super) fn restore_view(&mut self, cx: &App) {
        let p = self.store.read(cx).prefs();
        let id = self.category.filter(|_| p.library_options.separate_views);
        if self.view_id == id { return }
        self.view_id = id;
        let view = id.and_then(|id| p.library_options.categories.get(&id));
        self.sort = Sort::from_key(view.map_or(&p.library_sort, |v| &v.sort));
        self.reversed = view.map_or(p.library_reversed, |v| v.reversed);
        self.display = Display::from_key(view.map_or(&p.library_display, |v| &v.display));
        self.card_size = CardSize::from_key(view.map_or(&p.library_card_size, |v| &v.size));
        self.cards = view.map_or(&p.library_options.cards, |v| &v.cards).clone();
        self.relayout = true;
    }

    pub(super) fn save_view(&mut self, cx: &mut Context<Self>) {
        let view = CategoryView {
            sort: self.sort.key().into(), reversed: self.reversed,
            display: self.display.key().into(), size: self.card_size.key().into(),
            cards: self.cards.clone(),
        };
        self.store.update(cx, |s, cx| s.edit_view(cx, |p| {
            if let Some(id) = self.view_id {
                p.library_options.categories.insert(id, view);
            } else {
                p.library_sort = view.sort;
                p.library_reversed = view.reversed;
                p.library_display = view.display;
                p.library_card_size = view.size;
                p.library_options.cards = view.cards;
            }
        }));
        self.relayout = true;
        cx.notify();
    }

    fn columns(&mut self, count: usize, cx: &mut Context<Self>) {
        if self.cards.columns != count {
            self.cards.columns = count;
            self.save_view(cx);
        }
    }

    pub(super) fn card_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.cards.columns.min(10);
        let separate = self.store.read(cx).prefs().library_options.separate_views;
        let toggle = |name: &'static str, on, edit: fn(&mut CardOptions)| {
            chip(name, name, on).on_click(cx.listener(move |this, _, _, cx| {
                edit(&mut this.cards);
                this.save_view(cx);
            }))
        };
        div().flex().flex_col().gap(u(6.))
            .when(self.display != Display::List, |d| d
                .child(div().flex().justify_between().items_center()
                    .child(div().text_size(u(12.)).child("Items per row"))
                    .child(chip("auto-cols", "Auto", count == 0).on_click(cx.listener(|this, _, _, cx| this.columns(0, cx)))))
                .child(div().flex().rounded(u(6.)).overflow_hidden().bg(rgb(theme::hover()))
                    .children((1..=10).map(|n| div().id(("columns", n)).flex_1().h(u(26.)).cursor_pointer()
                        .flex().justify_center().items_center().text_size(u(11.))
                        .when(n <= count, |d| d.bg(rgb(theme::accent())).text_color(rgb(theme::on(theme::accent()))))
                        .child(n.to_string())
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| this.columns(n, cx)))
                        .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                            if ev.dragging() { this.columns(n, cx) }
                        })))))
                .child(toggle("Continue reading", self.cards.resume_button, |o| o.resume_button = !o.resume_button)))
            .child(toggle("Hide subtitle", self.cards.hide_subtitle, |o| o.hide_subtitle = !o.hide_subtitle))
            .child(chip("separate-views", "Per-category sort & display", separate)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.separate_views = !separate));
                    cx.notify();
                })))
            .into_any_element()
    }
}

/// Splits a query preserving `"quoted phrases"` as single tokens.
fn split_query_tokens(input: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut chars = input.trim().chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let neg = if c == '-' { chars.next(); true } else { false };
        let mut buf = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            for ch in chars.by_ref() {
                if ch == '"' { break }
                buf.push(ch);
            }
        } else {
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() { break }
                buf.push(ch);
                chars.next();
            }
        }
        if !buf.is_empty() {
            out.push((neg, buf.to_lowercase()));
        }
    }
    out
}

/// Matches plain text plus Komikku/Mihon smart tokens (`src:`, `id:`, `author:`, `genre:`, `status:`, `tracked:`, `-exclude`, `"phrase"`).
pub(super) fn matches_smart_query(s: &Series, override_genre: Option<&str>, raw_query: &str) -> bool {
    let tokens = split_query_tokens(raw_query);
    if tokens.is_empty() {
        return true;
    }
    let title = s.title().to_lowercase();
    let src_name = s.source_name.to_lowercase();
    for (neg, tok) in tokens {
        let hit = if let Some(val) = tok.strip_prefix("src:") {
            if val == "local" {
                s.source == crate::local::SOURCE_ID
            } else {
                src_name.contains(val) || s.source.to_lowercase().contains(val)
            }
        } else if let Some(val) = tok.strip_prefix("id:") {
            s.tracks.iter().any(|t| t.media_id.to_string() == val || t.library_id.to_string() == val)
        } else if let Some(val) = tok.strip_prefix("tracked:") {
            let has = !s.tracks.is_empty();
            if val == "no" || val == "false" { !has } else { has }
        } else if let Some(val) = tok.strip_prefix("author:") {
            let author = s.manga["author"].as_str().unwrap_or("").to_lowercase();
            let artist = s.manga["artist"].as_str().unwrap_or("").to_lowercase();
            author.contains(val) || artist.contains(val)
        } else if let Some(val) = tok.strip_prefix("genre:") {
            series_genres(s, override_genre).iter().any(|g| g.contains(val))
        } else if let Some(val) = tok.strip_prefix("status:") {
            let st = match s.manga["status"].as_i64() {
                Some(1) => "ongoing",
                Some(2) => "completed",
                Some(3) => "licensed",
                Some(4) => "finished",
                Some(5) => "cancelled",
                Some(6) => "hiatus",
                _ => "unknown",
            };
            st.contains(val)
        } else {
            title.contains(&tok) || src_name.contains(&tok)
        };
        if neg == hit {
            return false;
        }
    }
    true
}

/// Extracts lowercase genres from `SeriesOverride.genre` (when non-empty) or `s.manga["genre"]`.
pub(super) fn series_genres(s: &Series, override_genre: Option<&str>) -> Vec<String> {
    if let Some(raw) = override_genre.map(str::trim).filter(|g| !g.is_empty()) {
        return raw
            .split(',')
            .map(|x| x.trim().to_lowercase())
            .filter(|x| !x.is_empty())
            .collect();
    }
    match &s.manga["genre"] {
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|g| g.as_str().map(|x| x.trim().to_lowercase()))
            .filter(|x| !x.is_empty())
            .collect(),
        serde_json::Value::String(raw) => raw
            .split(',')
            .map(|x| x.trim().to_lowercase())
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
    assert!(Group::Status.matches("Hiatus", &s));
    assert!(!Group::Status.matches("Ongoing", &s));
    assert!(!Group::Sources.matches("Example", &s));
    assert!(Group::Sources.matches("source-1", &s));
    for group in Group::ALL { assert!(group.matches("", &s)); }
}

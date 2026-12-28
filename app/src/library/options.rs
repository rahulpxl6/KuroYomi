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
            Some(5) => "Cancelled",
            Some(6) => "Hiatus",
            _ => "Unknown",
        }
    }

    pub(super) fn matches_with_status(self, selected: &str, s: &Series, status: Option<i64>) -> bool {
        selected.is_empty() || self.key_with_status(s, status) == selected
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
            let store = self.store.read(cx);
            for s in &self.series[..self.library_len] {
                if self.is_hidden(s, cx) { continue }
                let status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                let key = self.group.key_with_status(s, status);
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
        !self.show_hidden_cats && self.store.read(cx).is_in_hidden_category(s)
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
            crate::ui::filter_chip_compact(name, name, on).on_click(cx.listener(move |this, _, _, cx| {
                edit(&mut this.cards);
                this.save_view(cx);
            }))
        };
        div().flex().flex_col().gap(u(6.))
            .when(self.display != Display::List, |d| d
                .child(div().flex().justify_between().items_center()
                    .child(div().text_size(u(12.)).child("Items per row"))
                    .child(crate::ui::filter_chip_compact("auto-cols", "Auto", count == 0).on_click(cx.listener(|this, _, _, cx| this.columns(0, cx)))))
                .child(div().flex().rounded(u(crate::design::resolved().radii.btn)).overflow_hidden().bg(rgb(theme::hover()))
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
            .child(crate::ui::filter_chip_compact("separate-views", "Per-category sort & display", separate)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.separate_views = !separate));
                    cx.notify();
                })))
            .into_any_element()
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
    Term(String),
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
        if c == '!' && chars.get(i + 1).is_some_and(|n| !n.is_whitespace() && *n != '=') {
            out.push(QTok::Not);
            i += 1;
            continue;
        }
        let mut neg = false;
        if c == '-' && chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
            neg = true;
            i += 1;
        }
        let mut buf = String::new();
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
                    buf.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else {
                buf.push(chars[i]);
                i += 1;
            }
        }
        if !buf.is_empty() {
            if neg {
                out.push(QTok::Not);
                out.push(QTok::Term(buf.to_lowercase()));
            } else if buf.eq_ignore_ascii_case("AND") {
                out.push(QTok::And);
            } else if buf.eq_ignore_ascii_case("OR") {
                out.push(QTok::Or);
            } else {
                out.push(QTok::Term(buf.to_lowercase()));
            }
        }
    }
    out
}

/// Bounded Levenshtein edit distance; returns `true` if `a` and `b` are within `max_d`.
fn edit_within(a: &str, b: &str, max_d: usize) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len().abs_diff(bc.len()) > max_d {
        return false;
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut curr = vec![0; bc.len() + 1];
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
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bc.len()] <= max_d
}

/// Fuzzy word-order and typo-tolerant match against a title string.
fn fuzzy_title_hit(title_lower: &str, needle: &str) -> bool {
    if title_lower.contains(needle) {
        return true;
    }
    let words: Vec<&str> = title_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let query_words: Vec<&str> = needle
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if query_words.is_empty() || words.is_empty() {
        return false;
    }
    query_words.iter().all(|qw| {
        let len = qw.chars().count();
        let max_d = if len >= 7 { 2 } else if len >= 4 { 1 } else { 0 };
        words.iter().any(|tw| tw.contains(qw) || (max_d > 0 && edit_within(tw, qw, max_d)))
    })
}

fn eval_term(s: &Series, ov: Option<&SeriesOverride>, tok: &str, allow_fuzzy: bool) -> bool {
    let raw_title = s.title().to_lowercase();
    let title = ov
        .map(|o| o.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| s.title())
        .to_lowercase();
    let src_name = s.source_name.to_lowercase();
    if let Some(val) = tok.strip_prefix("title:") {
        return if allow_fuzzy {
            fuzzy_title_hit(&title, val) || (raw_title != title && fuzzy_title_hit(&raw_title, val))
        } else {
            title.contains(val) || (raw_title != title && raw_title.contains(val))
        };
    }
    if let Some(val) = tok.strip_prefix("src:") {
        return if val == "local" {
            s.source == crate::local::SOURCE_ID
        } else {
            src_name.contains(val) || s.source.to_lowercase().contains(val)
        };
    }
    if let Some(val) = tok.strip_prefix("id:") {
        return s.tracks.iter().any(|t| t.media_id.to_string() == val || t.library_id.to_string() == val);
    }
    if let Some(val) = tok.strip_prefix("tracked:") {
        let has = !s.tracks.is_empty();
        return if val == "no" || val == "false" { !has } else { has };
    }
    if let Some(val) = tok.strip_prefix("author:") {
        let author = ov
            .map(|o| o.author.trim())
            .filter(|t| !t.is_empty())
            .or_else(|| s.manga["author"].as_str())
            .unwrap_or("")
            .to_lowercase();
        let artist = ov
            .map(|o| o.artist.trim())
            .filter(|t| !t.is_empty())
            .or_else(|| s.manga["artist"].as_str())
            .unwrap_or("")
            .to_lowercase();
        return author.contains(val) || artist.contains(val);
    }
    if let Some(val) = tok.strip_prefix("genre:") {
        let ov_genre = ov.map(|o| o.genre.trim());
        return series_genres(s, ov_genre).iter().any(|g| g.contains(val));
    }
    if let Some(val) = tok.strip_prefix("status:") {
        let st_num = s.effective_status(ov);
        let st = match st_num {
            Some(1) => "ongoing",
            Some(2) => "completed",
            Some(3) => "licensed",
            Some(4) => "finished",
            Some(5) => "cancelled",
            Some(6) => "hiatus",
            _ => "unknown",
        };
        return st.contains(val);
    }
    if allow_fuzzy {
        fuzzy_title_hit(&title, tok)
            || (raw_title != title && fuzzy_title_hit(&raw_title, tok))
            || src_name.contains(tok)
    } else {
        title.contains(tok)
            || (raw_title != title && raw_title.contains(tok))
            || src_name.contains(tok)
    }
}

struct BoolParser<'a> {
    toks: &'a [QTok],
    pos: usize,
    series: &'a Series,
    ov: Option<&'a SeriesOverride>,
}

impl BoolParser<'_> {
    fn parse_or(&mut self) -> bool {
        let mut v = self.parse_and();
        while self.toks.get(self.pos) == Some(&QTok::Or) {
            self.pos += 1;
            let rhs = self.parse_and();
            v = v || rhs;
        }
        v
    }

    fn parse_and(&mut self) -> bool {
        let mut v = self.parse_unary(true);
        loop {
            match self.toks.get(self.pos) {
                Some(QTok::And) => {
                    self.pos += 1;
                    let rhs = self.parse_unary(true);
                    v = v && rhs;
                }
                Some(QTok::Not | QTok::LParen | QTok::Term(_)) => {
                    let rhs = self.parse_unary(true);
                    v = v && rhs;
                }
                _ => break,
            }
        }
        v
    }

    fn parse_unary(&mut self, allow_fuzzy: bool) -> bool {
        match self.toks.get(self.pos) {
            Some(QTok::Not) => {
                self.pos += 1;
                !self.parse_unary(false)
            }
            Some(QTok::LParen) => {
                self.pos += 1;
                let v = self.parse_or();
                if self.toks.get(self.pos) == Some(&QTok::RParen) {
                    self.pos += 1;
                }
                v
            }
            Some(QTok::Term(t)) => {
                self.pos += 1;
                eval_term(self.series, self.ov, t, allow_fuzzy)
            }
            _ => true,
        }
    }
}

/// Matches smart tokens, boolean operators (`&&`, `||`, `AND`, `OR`, `!`, `-`, `()`),
/// `title:`, `src:`, `id:`, `author:`, `genre:`, `status:`, `tracked:`, `"phrase"`, and fuzzy typo/word-order search.
pub(super) fn matches_smart_query_ov(s: &Series, ov: Option<&SeriesOverride>, raw_query: &str) -> bool {
    let toks = tokenize_bool_query(raw_query);
    if toks.is_empty() {
        return true;
    }
    let mut parser = BoolParser { toks: &toks, pos: 0, series: s, ov };
    parser.parse_or()
}

#[cfg(test)]
pub(super) fn matches_smart_query(s: &Series, override_genre: Option<&str>, raw_query: &str) -> bool {
    let ov = override_genre.map(|g| SeriesOverride { genre: g.to_owned(), ..SeriesOverride::default() });
    matches_smart_query_ov(s, ov.as_ref(), raw_query)
}

/// Tab autocomplete for the Library search box (prefixes and values for `src:`, `genre:`, `status:`, `tracked:`).
pub(super) fn autocomplete_library_query(raw: &str, sources: &[String], genres: &[String]) -> Option<String> {
    let (prefix_part, last) = match raw.char_indices().rfind(|&(_, c)| c.is_whitespace() || c == '(') {
        Some((idx, c)) => {
            let split = idx + c.len_utf8();
            (&raw[..split], &raw[split..])
        }
        None => ("", raw),
    };
    let (neg, body) = if let Some(rest) = last.strip_prefix('-').or_else(|| last.strip_prefix('!')) {
        (&last[..1], rest)
    } else {
        ("", last)
    };
    if body.is_empty() {
        return None;
    }
    let lower = body.to_lowercase();
    let replacement = if let Some(val) = lower.strip_prefix("status:") {
        ["ongoing", "completed", "licensed", "finished", "cancelled", "hiatus"]
            .into_iter()
            .find(|st| st.starts_with(val) && *st != val)
            .map(|st| format!("status:{st}"))
    } else if let Some(val) = lower.strip_prefix("tracked:") {
        ["yes", "no"]
            .into_iter()
            .find(|t| t.starts_with(val) && *t != val)
            .map(|t| format!("tracked:{t}"))
    } else if let Some(val) = lower.strip_prefix("src:") {
        std::iter::once("local")
            .chain(sources.iter().map(String::as_str))
            .find(|s| s.to_lowercase().starts_with(val) && !s.eq_ignore_ascii_case(val))
            .map(|s| {
                if s.contains(' ') { format!("src:\"{s}\"") } else { format!("src:{s}") }
            })
    } else if let Some(val) = lower.strip_prefix("genre:") {
        genres
            .iter()
            .find(|g| g.to_lowercase().starts_with(val) && !g.eq_ignore_ascii_case(val))
            .map(|g| {
                if g.contains(' ') { format!("genre:\"{g}\"") } else { format!("genre:{g}") }
            })
    } else {
        ["title:", "src:", "genre:", "author:", "status:", "tracked:", "id:"]
            .into_iter()
            .find(|p| p.starts_with(&lower) && *p != lower)
            .map(str::to_owned)
    }?;
    Some(format!("{prefix_part}{neg}{replacement}"))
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
    assert_eq!(autocomplete_library_query("ge", &[], &[]), Some("genre:".into()));
    assert_eq!(autocomplete_library_query("status:co", &[], &[]), Some("status:completed".into()));
    assert_eq!(autocomplete_library_query("genre:ac", &[], &["Action".into()]), Some("genre:Action".into()));
    assert_eq!(autocomplete_library_query("action src:lo", &[], &[]), Some("action src:local".into()));
    assert_eq!(autocomplete_library_query("action\u{3000}ge", &[], &[]), Some("action\u{3000}genre:".into()));
    assert_eq!(autocomplete_library_query("action\u{00A0}status:co", &[], &[]), Some("action\u{00A0}status:completed".into()));
    assert_eq!(autocomplete_library_query("漢字\u{3000}", &[], &[]), None);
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

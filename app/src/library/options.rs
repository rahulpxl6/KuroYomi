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
            let buttons = std::iter::once((("All", ""), total)).chain(sorted)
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
                out.push(QTok::Term(crate::text_norm::fold_for_search(&buf)));
            } else if buf.eq_ignore_ascii_case("AND") {
                out.push(QTok::And);
            } else if buf.eq_ignore_ascii_case("OR") {
                out.push(QTok::Or);
            } else {
                out.push(QTok::Term(crate::text_norm::fold_for_search(&buf)));
            }
        }
    }
    out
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
            src_name.contains(&val_f) || src_id.contains(&val_f)
        };
    }
    if let Some(val) = tok.strip_prefix("id:") {
        return s.tracks.iter().any(|t| t.media_id.to_string() == val || t.library_id.to_string() == val);
    }
    if let Some(val) = tok.strip_prefix("tracked:") {
        let val_f = crate::text_norm::fold_for_search(val);
        let has = !s.tracks.is_empty();
        return if val_f == "no" || val_f == "false" { !has } else { has };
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
        let st = match st_num {
            Some(1) => "ongoing",
            Some(2) => "completed",
            Some(3) => "licensed",
            Some(4) => "finished",
            Some(5) => "cancelled",
            Some(6) => "hiatus",
            _ => "unknown",
        };
        return st.contains(&val_f);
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
    let lower = crate::text_norm::fold_for_search(body);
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
            .find(|s| {
                let sf = crate::text_norm::fold_for_search(s);
                sf.starts_with(val) && sf != val
            })
            .map(|s| {
                if s.contains(' ') { format!("src:\"{s}\"") } else { format!("src:{s}") }
            })
    } else if let Some(val) = lower.strip_prefix("genre:") {
        genres
            .iter()
            .find(|g| {
                let gf = crate::text_norm::fold_for_search(g);
                gf.starts_with(val) && gf != val
            })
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

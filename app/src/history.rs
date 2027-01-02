//! Recently read series grouped by date, with inline search, grid/list layout, and safe clear confirmation.

use crate::browse::OpenManga;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::library::Resume;
use crate::registry::Registry;
use crate::segmented::Segmented;
use crate::store::{Series, Store, now_ms};
use crate::{theme, u};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ListAlignment, ListState, MouseButton, MouseDownEvent, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, list, prelude::FluentBuilder, rgb,
};
use std::sync::Arc;
use std::collections::HashSet;
use crate::{design, ui};
use crate::ui::CONFIRM_FOR;
use std::time::Instant;

const PAD: f32 = crate::ui::PAGE_PAD;
const GAP: f32 = 16.;
const PANO_GAP: f32 = 12.;
const PANO_CARD_H: f32 = 106.;
const TIMELINE_CARD_H: f32 = 78.;
const TIMELINE_GAP: f32 = 10.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Day(usize),
    Row(usize, usize),
    Line(usize),
    LoadMore,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Filters {
    manga: bool,
    chapter: bool,
    outside: bool,
}

impl Filters {
    fn matches(self, saved: Option<&Series>, unfinished: bool, page: usize, pages: usize) -> bool {
        (!self.outside || saved.is_none_or(|s| !s.in_library))
            && (!self.manga || unfinished)
            && (!self.chapter || (pages > 0 && page.saturating_add(1) < pages))
    }
}

fn row_height_estimate(effective_list: bool, pano: bool, timeline: bool, narrow_list: bool, card_w: f32, r: &design::ResolvedDesign) -> f32 {
    let framed = matches!(r.families.cards, design::Variant::B | design::Variant::D);
    let scrim = r.families.cards == design::Variant::C;
    if timeline {
        TIMELINE_CARD_H + TIMELINE_GAP
    } else if effective_list {
        if narrow_list {
            86.
        } else if r.row_card_style {
            74.
        } else {
            68.
        }
    } else if pano {
        PANO_CARD_H + PANO_GAP
    } else {
        let pad = if framed { (6. * r.density_pad_scale).round() } else { 0. };
        let cover_w = ui::series_card_cover_w(card_w, r);
        let footer = if scrim {
            2. * pad
        } else if framed {
            2. * pad + 82.
        } else {
            88.
        };
        cover_w * CARD_H / CARD_W + footer + GAP
    }
}

fn page_label(page: usize, pages: usize) -> Option<String> {
    (pages > 0).then(|| format!("Page {}/{}", page + 1, pages))
}

#[cfg(test)]
fn format_when_cell(page: usize, pages: usize, when: &str) -> String {
    if pages > 0 {
        format!("Page {}/{} • {when}", page + 1, pages)
    } else {
        when.to_string()
    }
}

fn selection_checkbox(picked: bool, overlay: bool) -> gpui::Div {
    let cb = ui::checkbox(picked, ui::ControlState::Normal);
    if overlay {
        div()
            .flex_none()
            .p(u(3.))
            .rounded(u(design::resolved().radii.btn))
            .bg(theme::scrim(0xCC))
            .flex()
            .items_center()
            .justify_center()
            .child(cb)
    } else {
        div().flex_none().flex().items_center().justify_center().child(cb)
    }
}

pub struct History {
    list: ListState,
    list_layout: Option<(usize, bool, bool, usize, i32, u32, u64)>,
    list_card_w: f32,
    had_load_more: bool,
    pending_load_more_splice: bool,
    zoom_seen: f32,
    store: Entity<Store>,
    registry: Entity<Registry>,
    cache: Entity<ImageCache>,
    covers: Covers,
    search: Entity<TextInput>,
    query: String,
    layout: Segmented,
    view_mode: Segmented,
    rows: Vec<Series>,
    row_vis: Vec<Arc<Vec<serde_json::Value>>>,
    row_days: Vec<String>,
    events: Vec<crate::store::ReadEvent>,
    ev_days: Vec<String>,
    has_more_events: bool,
    timeline_limit: usize,
    use_events: bool,
    shown: Vec<usize>,
    items: Vec<Item>,
    cols: usize,
    card_w: f32,
    content_w: f32,
    last_filter_key: Option<(String, Filters, bool, Option<String>)>,
    series_scroll: Option<gpui::ListOffset>,
    timeline_scroll: Option<gpui::ListOffset>,
    pending_scroll_restore: Option<gpui::ListOffset>,
    confirm_clear: Option<Instant>,
    confirm_task: Option<gpui::Task<()>>,
    load_task: Option<gpui::Task<()>>,
    data_gen: u64,
    store_gen_seen: (u64, u64, u64, u64, u64, u64),
    built: Option<(u64, String, Filters, bool, Option<String>)>,
    loaded: Option<u64>,
    loading: bool,
    filters: Filters,
    day_filter: Option<String>,
    unfinished: HashSet<(String, String)>,
    selecting: bool,
    selected: HashSet<usize>,
    delete_error: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Resume> for History {}
impl EventEmitter<OpenManga> for History {}

impl History {
    pub fn new(store: Entity<Store>, registry: Entity<Registry>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search history…", cx));
        let prefs = store.read(cx).prefs();
        let layout_idx = if prefs.history_list { 2 } else if prefs.history_panorama { 1 } else { 0 };
        let layout = Segmented::icons(&["Grid", "Panorama", "List"], &["icons/grid.svg", "icons/panorama.svg", "icons/rows.svg"], layout_idx);
        let view_mode = Segmented::new(&["Series", "Timeline"], 0);
        let store_gen_seen = {
            let s = store.read(cx);
            (s.library_gen(), s.history_gen(), s.progress_gen(), s.overrides_gen(), s.prefs_gen(), s.history_undo_gen())
        };
        let subs = vec![
            cx.observe(&store, |this, store, cx| {
                let s = store.read(cx);
                let g = (s.library_gen(), s.history_gen(), s.progress_gen(), s.overrides_gen(), s.prefs_gen(), s.history_undo_gen());
                if g != this.store_gen_seen {
                    let data_changed = (g.0, g.1, g.2, g.3) != (this.store_gen_seen.0, this.store_gen_seen.1, this.store_gen_seen.2, this.store_gen_seen.3);
                    this.store_gen_seen = g;
                    if data_changed {
                        this.data_gen += 1;
                    }
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&search, |this, input, cx| {
                let q = input.read(cx).text.trim().to_lowercase();
                if q != this.query {
                    this.query = q;
                    cx.notify();
                }
            }),
        ];
        History {
            list: ListState::new(0, ListAlignment::Top, u(600.)),
            list_layout: None,
            list_card_w: 0.,
            had_load_more: false,
            pending_load_more_splice: false,
            zoom_seen: 0.,
            store,
            registry,
            cache,
            covers: Covers::default(),
            search,
            query: String::new(),
            layout,
            view_mode,
            rows: vec![],
            row_vis: vec![],
            row_days: vec![],
            events: vec![],
            ev_days: vec![],
            has_more_events: false,
            timeline_limit: 200,
            use_events: false,
            shown: vec![],
            items: vec![],
            cols: 1,
            card_w: CARD_W,
            content_w: 1000.,
            last_filter_key: None,
            series_scroll: None,
            timeline_scroll: None,
            pending_scroll_restore: None,
            confirm_clear: None,
            confirm_task: None,
            load_task: None,
            data_gen: 0,
            store_gen_seen,
            built: None,
            loaded: None,
            loading: false,
            filters: Filters::default(),
            day_filter: None,
            unfinished: HashSet::new(),
            selecting: false,
            selected: HashSet::new(),
            delete_error: false,
            _subs: subs,
        }
    }

    pub fn set_day_filter(&mut self, day: Option<String>, cx: &mut Context<Self>) {
        self.day_filter = day;
        if self.day_filter.is_some() {
            self.view_mode.pick(1);
            self.use_events = true;
            if self.timeline_limit < 10_000 {
                self.timeline_limit = 10_000;
                self.loaded = None;
            }
        }
        self.selecting = false;
        self.selected.clear();
        self.built = None;
        self.list_layout = None;
        self.list.reset_with_uniform_height(0, u(80.));
        cx.notify();
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.confirm_clear.take().is_some() {
            self.confirm_task = None;
            cx.notify();
            return true;
        }
        if self.selecting {
            self.selecting = false;
            self.selected.clear();
            self.delete_error = false;
            cx.notify();
            return true;
        }
        false
    }

    fn toggle(&mut self, i: usize, cx: &mut Context<Self>) {
        self.confirm_clear = None;
        self.confirm_task = None;
        if !self.selected.insert(i) { self.selected.remove(&i); }
        cx.notify();
    }

    fn delete_selection(&mut self, cx: &mut Context<Self>) {
        let mut keys = HashSet::new();
        let mut ids = Vec::new();
        if self.use_events {
            let remaining: HashSet<_> = self.events.iter().enumerate()
                .filter(|(i, _)| !self.selected.contains(i))
                .map(|(_, e)| (&e.source, &e.url)).collect();
            for &i in &self.selected {
                let Some(e) = self.events.get(i) else { continue };
                if e.id != 0 { ids.push(e.id) }
                // A final matching progress record would otherwise reappear as imported history.
                if !remaining.contains(&(&e.source, &e.url)) && self.store.read(cx).get(&e.source, &e.url)
                    .and_then(|s| s.progress.as_ref()).is_some_and(|p| p.at == e.at && p.chapter_url == e.chapter_url)
                {
                    keys.insert((e.source.clone(), e.url.clone()));
                }
            }
        } else {
            for &i in &self.selected {
                let Some(s) = self.rows.get(i) else { continue };
                keys.insert((s.source.clone(), s.url().to_owned()));
            }
        }
        self.delete_error = !self.store.update(cx, |s, cx| s.remove_history_selection(&ids, self.use_events, &keys, cx));
        self.selecting = self.delete_error;
        if !self.delete_error {
            self.selected.clear();
        }
        self.confirm_clear = None;
        self.confirm_task = None;
        cx.notify();
    }

    fn delete_single_event(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(e) = self.events.get(i).cloned() else { return };
        let mut ids = Vec::new();
        if e.id != 0 { ids.push(e.id) }
        let mut keys = HashSet::new();
        let still_present = self.events.iter().enumerate().any(|(idx, o)| idx != i && o.source == e.source && o.url == e.url);
        if !still_present && self.store.read(cx).get(&e.source, &e.url)
            .and_then(|s| s.progress.as_ref()).is_some_and(|p| p.at == e.at && p.chapter_url == e.chapter_url)
        {
            keys.insert((e.source, e.url));
        }
        self.delete_error = !self.store.update(cx, |s, cx| s.remove_history_selection(&ids, true, &keys, cx));
        self.confirm_clear = None;
        self.confirm_task = None;
        cx.notify();
    }

    fn tools(&mut self, total: usize, cx: &mut Context<Self>) -> AnyElement {
        let narrow = self.content_w < 700.;
        let filters = [
            ("In-progress", self.filters.manga),
            ("Unread pages", self.filters.chapter),
            ("Not in library", self.filters.outside),
        ];
        div()
            .px(u(PAD))
            .pb(u(12.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(self.view_mode.render("history-view-mode", cx.listener(|this, i: &usize, _, cx| {
                                let prev_offset = this.list.logical_scroll_top();
                                if this.use_events {
                                    this.timeline_scroll = Some(prev_offset);
                                } else {
                                    this.series_scroll = Some(prev_offset);
                                }
                                this.view_mode.pick(*i);
                                this.selecting = false;
                                this.selected.clear();
                                this.delete_error = false;
                                this.use_events = *i == 1;
                                this.built = None;
                                this.list_layout = None;
                                this.list.reset_with_uniform_height(0, u(80.));
                                this.pending_scroll_restore = if this.use_events { this.timeline_scroll } else { this.series_scroll };
                                cx.notify();
                            })))
                            .when(total > 0, |d| {
                                d.when(!narrow, |d| d.child(div().w(gpui::px(1.)).h(u(18.)).flex_none().bg(rgb(theme::border()))))
                                    .child(self.layout.render("history-layout", cx.listener(|this, i: &usize, _, cx| {
                                        this.layout.pick(*i);
                                        let (list_mode, pano_mode) = (*i == 2, *i == 1);
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                                            p.history_list = list_mode;
                                            p.history_panorama = pano_mode;
                                        }));
                                        this.list_layout = None;
                                        this.list.reset_with_uniform_height(0, u(80.));
                                        cx.notify();
                                    })))
                            })
                            .when(total > 0, |d| {
                                d.when(!narrow, |d| d.child(div().w(gpui::px(1.)).h(u(18.)).flex_none().bg(rgb(theme::border()))))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(u(5.))
                                            .children(filters.into_iter().enumerate().map(|(i, (label, on))| {
                                                ui::filter_chip(label, label, on).h(u(28.)).on_click(cx.listener(move |this, _, _, cx| {
                                                    match i {
                                                        0 => this.filters.manga = !on,
                                                        1 => this.filters.chapter = !on,
                                                        _ => this.filters.outside = !on,
                                                    }
                                                    cx.notify();
                                                }))
                                            }))
                                            .when_some(self.day_filter.clone().filter(|_| self.use_events), |d, day| {
                                                d.child(
                                                    ui::filter_chip("hist-day-chip", format!("{day} ×"), true)
                                                        .h(u(28.))
                                                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Clear date filter from Statistics heatmap".into())).into())
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_day_filter(None, cx);
                                                        })),
                                                )
                                            }),
                                    )
                            }),
                    )
                    .when(total > 0, |d| {
                        d.child(div().w(u(200.)).max_w_full().flex_none().child(self.search.clone()))
                    }),
            )
            .when(self.selecting || self.delete_error, |d| {
                let n_sel = self.selected.len();
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .when(self.selecting, |d| {
                            d.child(ui::status_pill(format!("{n_sel} selected"), if n_sel > 0 { ui::StatusTone::Accent } else { ui::StatusTone::Neutral }))
                                .child(crate::ui::action_button_compact("hist-all", "Select shown", crate::ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected = this.shown.iter().copied().collect();
                                        this.confirm_clear = None;
                                        this.confirm_task = None;
                                        cx.notify();
                                    })))
                                .child(crate::ui::action_button_compact("hist-invert", "Invert", crate::ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let shown = this.shown.clone();
                                        for i in shown {
                                            if !this.selected.remove(&i) {
                                                this.selected.insert(i);
                                            }
                                        }
                                        this.confirm_clear = None;
                                        this.confirm_task = None;
                                        cx.notify();
                                    })))
                        })
                        .when(self.delete_error, |d| {
                            d.child(div().text_size(u(12.5)).text_color(rgb(theme::danger_text())).child("Could not remove history. Try again."))
                        }),
                )
            })
            .into_any_element()
    }

    fn refresh(&mut self, mut events: Vec<crate::store::ReadEvent>, cx: &mut Context<Self>) {
        // Fetched `timeline_limit + 1` rows so exact multiples never show a spurious Load More button.
        self.has_more_events = events.len() > self.timeline_limit;
        events.truncate(self.timeline_limit);
        // Ensure lazily unloaded history and ReadEvent-only series have chapters before computing Resume/caught-up state.
        let ev_keys: Vec<(String, String)> = events.iter().map(|e| (e.source.clone(), e.url.clone())).collect();
        self.store.update(cx, |store, _| {
            let mut need: Vec<(String, String)> = store
                .history()
                .into_iter()
                .filter(|s| !s.chapters_loaded && store.is_visible(crate::store::Area::History, s, false))
                .map(|s| (s.source.clone(), s.url().to_string()))
                .collect();
            for (src, url) in ev_keys {
                if let Some(s) = store.get(&src, &url)
                    && !s.chapters_loaded
                    && store.is_visible(crate::store::Area::History, s, false)
                {
                    need.push((src, url));
                }
            }
            need.sort();
            need.dedup();
            store.ensure_chapters_for_keys(&need);
        });
        let store = self.store.read(cx);
        let mut merged_events: Vec<_> = events
            .into_iter()
            .filter(|e| match store.get(&e.source, &e.url) {
                Some(s) => store.is_visible(crate::store::Area::History, s, false),
                None => !store.hides(crate::store::Area::History, &e.source),
            })
            .collect();
        // Snapshot selected item identities before swapping rows/events so background refreshes never shift Delete targets.
        let prev_sel_series: HashSet<(String, String)> = if self.selecting && !self.use_events {
            self.selected
                .iter()
                .filter_map(|&i| self.rows.get(i).map(|s| (s.source.clone(), s.url().to_string())))
                .collect()
        } else {
            HashSet::new()
        };
        let prev_sel_events: HashSet<(i64, String, String, i64)> = if self.selecting && self.use_events {
            self.selected
                .iter()
                .filter_map(|&i| self.events.get(i).map(|e| (e.id, e.source.clone(), e.url.clone(), e.at)))
                .collect()
        } else {
            HashSet::new()
        };
        let mut seen_series: std::collections::HashSet<(String, String)> =
            merged_events.iter().map(|e| (e.source.clone(), e.url.clone())).collect();
        let mut unfinished = HashSet::new();
        let mut rows = Vec::new();
        let mut row_vis = Vec::new();
        for s in store
            .history()
            .into_iter()
            .filter(|s| store.is_visible(crate::store::Area::History, s, false))
        {
            let s = s.clone();
            // Keep imported Mihon history visible in Timeline too when not yet in read_events.
            if let Some(p) = &s.progress
                && seen_series.insert((s.source.clone(), s.url().to_string()))
            {
                merged_events.push(crate::store::ReadEvent {
                    id: 0,
                    source: s.source.clone(),
                    url: s.url().to_string(),
                    chapter_url: p.chapter_url.clone(),
                    chapter_name: p.chapter_name.clone(),
                    page: p.page,
                    pages: p.pages,
                    at: p.at,
                });
            }
            if !s.caught_up() {
                unfinished.insert((s.source.clone(), s.url().to_owned()));
            }
            row_vis.push(Arc::new(s.visible()));
            // Preserve full `s.chapters` so `reading_index()` keeps merged collision keys intact.
            rows.push(s);
        }
        self.rows = rows;
        self.row_vis = row_vis;
        for ev in &merged_events {
            let key = (ev.source.clone(), ev.url.clone());
            if !unfinished.contains(&key)
                && let Some(s) = store.get(&ev.source, &ev.url)
                && !s.caught_up()
            {
                unfinished.insert(key);
            }
        }
        merged_events.sort_by_key(|e| std::cmp::Reverse(e.at));
        self.row_days = self
            .rows
            .iter()
            .map(|s| crate::time::ymd(s.progress.as_ref().map_or(0, |p| p.at).max(0)))
            .collect();
        self.ev_days = merged_events.iter().map(|e| crate::time::ymd(e.at.max(0))).collect();
        self.events = merged_events;
        if self.selecting {
            self.selected = if self.use_events {
                self.events
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| prev_sel_events.contains(&(e.id, e.source.clone(), e.url.clone(), e.at)))
                    .map(|(i, _)| i)
                    .collect()
            } else {
                self.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| prev_sel_series.contains(&(s.source.clone(), s.url().to_string())))
                    .map(|(i, _)| i)
                    .collect()
            };
        }
        self.unfinished = unfinished;
        self.loaded = Some(self.data_gen);
        // Force `shown` and `items` rebuild after Load More / refresh so newly loaded entries render immediately.
        self.built = None;
    }

    fn day_of(&self, ix: usize) -> &str {
        if self.use_events {
            self.ev_days.get(ix).map_or("", String::as_str)
        } else {
            self.row_days.get(ix).map_or("", String::as_str)
        }
    }

    fn format_when_short(&self, ms: i64, _now: i64, cx: &gpui::App) -> String {
        if ms <= 0 {
            return "Unknown date".into();
        }
        let p = self.store.read(cx).prefs();
        crate::time::format_date(ms, p.use_relative_timestamps(), &p.date_format)
    }

    fn format_when(&self, ms: i64, _now: i64, cx: &gpui::App) -> String {
        if ms <= 0 {
            return "Unknown date".into();
        }
        let p = self.store.read(cx).prefs();
        let rel = p.use_relative_timestamps();
        let base = crate::time::format_date(ms, rel, &p.date_format);
        if base == "just now" {
            base
        } else if p.time_format == "12h" || p.time_format == "24h" {
            if rel {
                format!("{base} • {}", crate::time::format_clock(ms, &p.time_format))
            } else {
                format!("{base} {}", crate::time::format_clock(ms, &p.time_format))
            }
        } else {
            base
        }
    }

    fn cover_key_for(&self, source: &str, url: &str, thumb: Option<&str>, cx: &gpui::App) -> Option<String> {
        let store = self.store.read(cx);
        if let Some(path) = store.override_cover(source, url) {
            Some(format!("ovcover:{}:{}", store.overrides_gen(), path.display()))
        } else {
            thumb.map(str::to_string)
        }
    }

    fn day_heading(ms: i64, now: i64) -> String {
        if ms <= 0 {
            return "UNKNOWN DATE".into();
        }
        let day = crate::time::local_day(ms);
        let today = crate::time::local_day(now);
        if day == today {
            "TODAY".into()
        } else if day == today - 1 {
            "YESTERDAY".into()
        } else {
            crate::library::day_label(ms)
        }
    }

    fn open_series(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.selecting { return self.toggle(i, cx) }
        if self.use_events {
            let Some(ev) = self.events.get(i) else { return };
            let (source, manga) = match self.store.read(cx).get(&ev.source, &ev.url) {
                Some(s) => (self.registry.read(cx).source_or_saved(&s.source, &s.source_name), s.manga.clone()),
                None => return,
            };
            cx.emit(OpenManga { source, manga });
            return;
        }
        let s = &self.rows[i];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        cx.emit(OpenManga { source, manga: s.manga.clone() });
    }

    fn resume(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.selecting { return self.toggle(i, cx) }
        if self.use_events {
            let Some(ev) = self.events.get(i) else { return };
            let Some(s) = self.store.read(cx).get(&ev.source, &ev.url).cloned() else { return };
            let vis = s.visible();
            let Some(source) = self.registry.read(cx).source(&s.source) else {
                return self.open_series(i, cx);
            };
            let Some(idx) = vis
                .iter()
                .position(|c| s.chapter_key_for_list(&s.chapters, c) == ev.chapter_url.as_str())
            else {
                return self.open_series(i, cx);
            };
            cx.emit(Resume { source, manga: s.manga, chapters: Arc::new(vis), index: idx, page: ev.page });
            return;
        }
        let s = &self.rows[i];
        let Some(source) = self.registry.read(cx).source(&s.source) else {
            return self.open_series(i, cx);
        };
        let vis = self.row_vis.get(i).cloned().unwrap_or_else(|| Arc::new(s.visible()));
        let Some(p) = s.progress.as_ref() else {
            return self.open_series(i, cx);
        };
        let Some(index) = vis.iter().position(|c| s.chapter_key_for_list(&s.chapters, c) == p.chapter_url.as_str()) else {
            return self.open_series(i, cx);
        };
        cx.emit(Resume { source, manga: s.manga.clone(), chapters: vis, index, page: p.page });
    }

    fn card(&mut self, i: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        if self.use_events {
            return self.timeline_card(i, now, cx);
        }
        let (image, cover_rgb) = {
            let s = &self.rows[i];
            let thumb = s.manga["thumbnailUrl"].as_str().map(str::to_string);
            let key = self.cover_key_for(&s.source, s.url(), thumb.as_deref(), cx);
            let rgb_opt = key.as_deref().and_then(crate::covers::dominant_rgb);
            let img = if let Some(path) = self.store.read(cx).override_cover(&s.source, s.url()) {
                let ov_key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&ov_key), |h: &mut History| &mut h.covers, cx)
            } else {
                let source = self.registry.read(cx).source(&s.source);
                self.covers.get(&self.cache, source.map(Fetch::Cover), thumb.as_deref(), |h: &mut History| &mut h.covers, cx)
            };
            (img, rgb_opt)
        };
        let (glow_rest, glow_hover) = {
            let p = self.store.read(cx).prefs();
            let rest = ui::card_glow_bg(cover_rgb, false, false, p);
            let hov = rest.is_none().then(|| ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            (rest, hov)
        };
        let s = &self.rows[i];
        let Some(p) = s.progress.clone() else { return div().into_any_element() };
        let w = self.card_w;
        let r = design::resolved();
        let framed = matches!(r.families.cards, design::Variant::B | design::Variant::D);
        let divider_card = r.families.cards == design::Variant::A;
        let scrim = r.families.cards == design::Variant::C;
        let cover_w = ui::series_card_cover_w(w, &r);
        let cover_h = cover_w * CARD_H / CARD_W;
        let art_rad = if framed || divider_card { r.radii.ctrl } else { r.radii.card };
        let picked_card = self.selecting && self.selected.contains(&i);
        let disp_title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let title_tip = disp_title.clone();
        let ch_tip = p.chapter_name.clone();
        let full_when = self.format_when(p.at, now, cx);
        let short_when = self.format_when_short(p.at, now, cx);
        let pg_lbl = page_label(p.page, p.pages).unwrap_or_else(|| format!("Page {}", p.page + 1));
        let meta_tip = format!("{pg_lbl} • {full_when}");
        let scrim_pg = pg_lbl.clone();
        let scrim_when = short_when.clone();
        let scrim_tip = meta_tip.clone();
        let card_grp: gpui::SharedString = gpui::SharedString::from(format!("hist-card-{i}"));
        let glow_layer = glow_rest.map(|bg| div().absolute().inset_0().bg(bg)).or_else(|| {
            glow_hover.map(|bg| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(card_grp.clone(), |st| st.opacity(1.))
                    .bg(bg)
            })
        });
        let scrim_el = scrim.then(|| {
            div()
                .absolute()
                .inset_0()
                .child(crate::ui::cover_scrim_overlay())
                .flex()
                .flex_col()
                .justify_end()
                .gap(u(2.))
                .p(u(8.))
                .child(
                    div()
                        .id(("history-scrim-title", i))
                        .self_start()
                        .max_w_full()
                        .line_height(u(16.))
                        .text_size(u(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(rgb(crate::ui::COVER_SCRIM_TEXT))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                        .child(disp_title.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_series(i, cx);
                            cx.stop_propagation();
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(u(10.5))
                        .text_color(theme::with_alpha(crate::ui::COVER_SCRIM_TEXT, 0xD8))
                        .child(p.chapter_name.clone()),
                )
                .child(
                    div()
                        .id(("history-scrim-meta", i))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(6.))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(scrim_tip.clone().into())).into())
                        .child(div().min_w_0().truncate().text_size(u(10.5)).text_color(theme::with_alpha(crate::ui::COVER_SCRIM_TEXT, 0xEE)).child(scrim_pg))
                        .child(div().flex_none().font_family(crate::fonts::mono()).text_size(u(10.)).text_color(theme::with_alpha(crate::ui::COVER_SCRIM_TEXT, 0xCC)).child(scrim_when)),
                )
        });
        let title_tip_below = disp_title.clone();
        let card_el = ui::series_card_frame(("history", i), &r)
            .relative()
            .overflow_hidden()
            .when(picked_card && framed, |d| d.bg(theme::wash_rgba(theme::accent())))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                let s = &this.rows[i];
                let source = this.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                crate::menu::show(source, s.manga.clone(), None, ev.position, cx);
            }))
            .group(card_grp.clone())
            .w(u(w))
            .cursor_pointer()
            .children(glow_layer)
            .when(framed && !picked_card, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
            .child(
                div()
                    .relative()
                    .rounded(u(art_rad))
                    .overflow_hidden()
                    .child(cover(image, &disp_title, cover_w, cover_h, 0))
                    .children(scrim_el)
                    .when(picked_card && !framed, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(u(art_rad))
                                .bg(theme::with_alpha(theme::accent(), if r.edge_style == design::EdgeStyle::SolidFill { 0x36 } else { 0x22 }))
                                .when(r.edge_style != design::EdgeStyle::SolidFill, |d| {
                                    d.border_2().border_color(if r.allows_colored_outer_ring {
                                        theme::with_alpha(theme::accent(), (r.max_accent_border_alpha * 255.).round() as u8)
                                    } else {
                                        theme::rim_strong()
                                    })
                                }),
                        )
                    })
                    .when(self.selecting, |d| {
                        let picked = self.selected.contains(&i);
                        d.child(selection_checkbox(picked, true).absolute().top(u(6.)).left(u(6.)))
                    })
                    .when(!self.selecting, |d| {
                        d.child(
                            crate::remove_history_button(("history-rm", i), card_grp.clone(), true)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.confirm_clear = None;
                                    this.confirm_task = None;
                                    this.delete_error = false;
                                    let (source, url) = {
                                        let s = &this.rows[i];
                                        (s.source.clone(), s.url().to_string())
                                    };
                                    this.store.update(cx, |store, cx| {
                                        store.remove_from_history(&source, &url, cx)
                                    });
                                })),
                        )
                    }),
            )
            .when(!scrim, |d| {
                d.child(
                    div()
                        .id(("history-title", i))
                        .relative()
                        .h(u(36.))
                        .self_start()
                        .max_w_full()
                        .px(u(if framed { 2. } else { 0. }))
                        .text_size(u(13.))
                        .line_height(u(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip_below.clone().into())).into())
                        .child(disp_title)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_series(i, cx);
                            cx.stop_propagation();
                        })),
                )
                .child(
                    div()
                        .id(("history-ch", i))
                        .relative()
                        .px(u(if framed { 2. } else { 0. }))
                        .text_size(u(12.))
                        .text_color(rgb(theme::muted()))
                        .truncate()
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(ch_tip.clone().into())).into())
                        .child(p.chapter_name.clone()),
                )
                .child(
                    div()
                        .id(("history-meta", i))
                        .relative()
                        .w_full()
                        .px(u(if framed { 2. } else { 0. }))
                        .when(divider_card && r.edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.pt(u(4.)).border_t_1().border_color(rgb(theme::rule()))
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(6.))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone().into())).into())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(u(11.))
                                .text_color(rgb(if picked_card { theme::text() } else { theme::body() }))
                                .child(pg_lbl),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(crate::fonts::mono())
                                .text_size(u(10.5))
                                .text_color(rgb(if picked_card { theme::body() } else { theme::faint() }))
                                .child(short_when),
                        ),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.resume(i, cx)));
        card_el.into_any_element()
    }

    fn timeline_card(&mut self, i: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(ev) = self.events.get(i).cloned() else { return div().into_any_element() };
        let (title, source_name, thumb, manga_opt) = match self.store.read(cx).get(&ev.source, &ev.url) {
            Some(s) => (
                self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string(),
                s.source_name.clone(),
                s.manga["thumbnailUrl"].as_str().map(str::to_string),
                Some(s.manga.clone()),
            ),
            None => (ev.url.clone(), ev.source.clone(), None, None),
        };
        let cover_rgb = self
            .cover_key_for(&ev.source, &ev.url, thumb.as_deref(), cx)
            .as_deref()
            .and_then(crate::covers::dominant_rgb);
        let image = if let Some(path) = self.store.read(cx).override_cover(&ev.source, &ev.url) {
            let key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
            self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |h: &mut History| &mut h.covers, cx)
        } else {
            let source = self.registry.read(cx).source(&ev.source);
            self.covers.get(&self.cache, source.map(Fetch::Cover), thumb.as_deref(), |h: &mut History| &mut h.covers, cx)
        };
        let (glow_rest, glow_hover) = {
            let p = self.store.read(cx).prefs();
            let rest = ui::card_glow_bg(cover_rgb, false, false, p);
            let hov = rest.is_none().then(|| ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            (rest, hov)
        };
        let short_when = self.format_when_short(ev.at, now, cx);
        let full_when = self.format_when(ev.at, now, cx);
        let ch_line = match page_label(ev.page, ev.pages) {
            Some(pg) => format!("{} • {pg}", ev.chapter_name),
            None => ev.chapter_name.clone(),
        };
        let meta_line = format!("{source_name} • {short_when}");
        let meta_tip = format!("{source_name} • {full_when}");
        let title_tip = title.clone();
        let r = design::resolved();
        let rail = if ev.pages > 0 && ev.page + 1 < ev.pages { ui::RowRail::Active } else { ui::RowRail::None };
        let picked = self.selecting && self.selected.contains(&i);
        let card_grp: gpui::SharedString = gpui::SharedString::from(format!("hist-ev-{i}"));
        let card_base = ui::apply_surface_rim(
            ui::apply_row_rail(
                div()
                    .id(("history-ev", i))
                    .group(card_grp.clone())
                    .relative()
                    .h(u(TIMELINE_CARD_H))
                    .w_full()
                    .px(u(12.))
                    .py(u(10.))
                    .rounded(u(r.radii.card))
                    .overflow_hidden()
                    .bg(if picked { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .cursor_pointer(),
                rail,
                &r,
            ),
            &r,
            r.radii.card,
        );
        card_base
            .when_some(glow_rest, |d, bg| d.child(div().absolute().inset_0().bg(bg)))
            .when(glow_rest.is_none(), |d| {
                d.when_some(glow_hover, |d, bg| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(0.)
                            .group_hover(card_grp.clone(), |st| st.opacity(1.))
                            .bg(bg),
                    )
                })
            })
            .when_some(manga_opt, |d, m| {
                let s = self.registry.read(cx).source_or_saved(&ev.source, &source_name);
                d.on_mouse_down(MouseButton::Right, move |me, _, cx| crate::menu::show(s.clone(), m.clone(), None, me.position, cx))
            })
            .when(self.selecting, |d| d.child(selection_checkbox(picked, false)))
            .child(div().relative().flex_none().rounded(u(r.radii.ctrl)).overflow_hidden().child(cover(image, "", 40., 56., 0)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(
                        div()
                            .id(("history-ev-title", i))
                            .self_start()
                            .max_w_full()
                            .text_size(u(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                            .child(title)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_series(i, cx);
                                cx.stop_propagation();
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(u(12.))
                            .text_color(rgb(theme::body()))
                            .child(ch_line),
                    )
                    .child(
                        div()
                            .id(("history-ev-meta", i))
                            .min_w_0()
                            .truncate()
                            .font_family(crate::fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::faint()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone().into())).into())
                            .child(meta_line),
                    ),
            )
            .when(!self.selecting, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(u(8.))
                        .right(u(8.))
                        .child(
                            crate::remove_history_button(("history-ev-rm", i), card_grp, true).on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_single_event(i, cx);
                            })),
                        ),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.resume(i, cx)))
            .into_any_element()
    }

    fn line(&mut self, i: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        if self.use_events {
            return self.timeline_card(i, now, cx);
        }
        let image = {
            let s = &self.rows[i];
            if let Some(path) = self.store.read(cx).override_cover(&s.source, s.url()) {
                let key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |h: &mut History| &mut h.covers, cx)
            } else {
                let source = self.registry.read(cx).source(&s.source);
                let url = s.manga["thumbnailUrl"].as_str().map(str::to_string);
                self.covers.get(&self.cache, source.map(Fetch::Cover), url.as_deref(), |h: &mut History| &mut h.covers, cx)
            }
        };
        let s = &self.rows[i];
        let Some(p) = s.progress.clone() else { return div().into_any_element() };
        let pct = if p.pages > 0 { (((p.page + 1) as f32 / p.pages as f32).min(1.) * 100.).round() as usize } else { 0 };
        let pct_f = if p.pages > 0 { ((p.page + 1) as f32 / p.pages as f32).min(1.) } else { 0. };
        let title_str = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let title_tip = title_str.clone();
        let chapter_tip = p.chapter_name.clone();
        let source_tip = s.source_name.clone();
        let short_when = self.format_when_short(p.at, now, cx);
        let full_when = self.format_when(p.at, now, cx);
        let pg_lbl = page_label(p.page, p.pages).unwrap_or_else(|| format!("Page {}", p.page + 1));
        let narrow = self.content_w < 740.;
        let r = design::resolved();
        let dim_done = self.store.read(cx).prefs().library_options.cards.dim_done
            && !self.unfinished.contains(&(s.source.clone(), s.url().to_owned()));
        let rail = if p.pages > 0 && p.page + 1 < p.pages { ui::RowRail::Active } else { ui::RowRail::None };
        let card_row = r.row_card_style;
        let row_grp: gpui::SharedString = gpui::SharedString::from(format!("hist-line-{i}"));
        let picked = self.selecting && self.selected.contains(&i);
        let row_base = div()
            .id(("history-line", i))
            .group(row_grp.clone())
            .relative()
            .when(self.selecting, |d| {
                d.bg(if picked {
                    theme::wash_rgba(theme::accent())
                } else {
                    rgb(theme::surface())
                })
                .child(selection_checkbox(picked, false))
            })
            .overflow_hidden()
            .when(card_row, |d| {
                d.mb(u(6.))
                    .rounded(u(r.radii.card))
                    .when(!self.selecting, |d| d.bg(rgb(theme::surface())))
            })
            .when(!card_row, |d| {
                d.when(!self.selecting, |d| d.bg(rgb(theme::surface())))
                    .when(r.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.border_b_1().border_color(rgb(if r.row_hairline_rule { theme::rule() } else { theme::border() }))
                    })
            })
            .px(u(14.))
            .py(u(9.))
            .flex()
            .items_center()
            .gap(u(14.))
            .cursor_pointer()
            .when(!picked, |d| d.hover(|d| d.bg(rgb(theme::hover()))))
            .when(dim_done, |d| d.opacity(0.72));
        let row_el = if card_row {
            ui::apply_surface_rim(ui::apply_row_rail(row_base, rail, &r), &r, r.radii.card)
        } else {
            ui::apply_row_rail(row_base, rail, &r)
        };
        div()
            .w_full()
            .px(u(PAD))
            .child(
                row_el
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let s = &this.rows[i];
                        let source = this.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                        crate::menu::show(source, s.manga.clone(), None, ev.position, cx);
                    }))
                    .child(div().flex_none().rounded(u(r.radii.ctrl)).overflow_hidden().child(cover(image, "", 34., 48., 0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(120.))
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(
                                div()
                                    .id(("history-line-title", i))
                                    .self_start()
                                    .max_w_full()
                                    .text_size(u(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                                    .child(title_str)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_series(i, cx);
                                        cx.stop_propagation();
                                    })),
                            )
                            .child(
                                div()
                                    .id(("history-line-ch", i))
                                    .min_w_0()
                                    .max_w_full()
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .truncate()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(chapter_tip.clone().into())).into())
                                    .child(if narrow {
                                        format!("{} • {}", p.chapter_name, s.source_name)
                                    } else {
                                        p.chapter_name.clone()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w(u(if narrow { 112. } else { 150. }))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(6.))
                                    .child(div().text_size(u(10.5)).text_color(rgb(theme::muted())).truncate().child(pg_lbl))
                                    .when(p.pages > 0, |d| {
                                        d.child(div().flex_none().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(format!("{pct}%")))
                                    }),
                            )
                            .when(p.pages > 0, |d| d.child(ui::progress_bar(pct_f, theme::accent()))),
                    )
                    .when(!narrow, |d| {
                        d.child(
                            div()
                                .id(("history-line-src", i))
                                .flex_none()
                                .w(u(112.))
                                .truncate()
                                .text_size(u(12.))
                                .text_color(rgb(theme::body()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(source_tip.clone().into())).into())
                                .child(s.source_name.clone()),
                        )
                    })
                    .child(
                        div()
                            .id(("history-line-when", i))
                            .flex_none()
                            .w(u(72.))
                            .truncate()
                            .text_right()
                            .font_family(crate::fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::faint()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(full_when.clone().into())).into())
                            .child(short_when),
                    )
                    .when(!self.selecting, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(u(10.))
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .child(
                                    crate::remove_history_button(("history-line-rm", i), row_grp, true)
                                        .size(u(26.))
                                        .rounded(u(r.radii.btn))
                                        .hover(|st| st.bg(rgb(theme::hover())))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.confirm_clear = None;
                                            this.confirm_task = None;
                                            this.delete_error = false;
                                            let (source, url) = {
                                                let s = &this.rows[i];
                                                (s.source.clone(), s.url().to_string())
                                            };
                                            this.store.update(cx, |store, cx| store.remove_from_history(&source, &url, cx));
                                        })),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.resume(i, cx))),
            )
            .into_any_element()
    }

    fn panorama_card(&mut self, i: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let (image, cover_rgb) = {
            let s = &self.rows[i];
            let thumb = s.manga["thumbnailUrl"].as_str().map(str::to_string);
            let key = self.cover_key_for(&s.source, s.url(), thumb.as_deref(), cx);
            let rgb_opt = key.as_deref().and_then(crate::covers::dominant_rgb);
            let img = if let Some(path) = self.store.read(cx).override_cover(&s.source, s.url()) {
                let ov_key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&ov_key), |h: &mut History| &mut h.covers, cx)
            } else {
                let source = self.registry.read(cx).source(&s.source);
                self.covers.get(&self.cache, source.map(Fetch::Cover), thumb.as_deref(), |h: &mut History| &mut h.covers, cx)
            };
            (img, rgb_opt)
        };
        let (glow_rest, glow_hover, dim_done) = {
            let p = self.store.read(cx).prefs();
            let rest = ui::card_glow_bg(cover_rgb, false, false, p);
            let hov = rest.is_none().then(|| ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            let s_cur = &self.rows[i];
            let dim = p.library_options.cards.dim_done
                && !self.unfinished.contains(&(s_cur.source.clone(), s_cur.url().to_owned()));
            (rest, hov, dim)
        };
        let s = &self.rows[i];
        let Some(p) = s.progress.clone() else { return div().into_any_element() };
        let w = self.card_w;
        let pct = if p.pages > 0 { ((p.page + 1) as f32 / p.pages as f32).min(1.) } else { 0. };
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let title_tip = title.clone();
        let full_when = self.format_when(p.at, now, cx);
        let short_when = self.format_when_short(p.at, now, cx);
        let pg_lbl = page_label(p.page, p.pages).unwrap_or_else(|| format!("Page {}", p.page + 1));
        let ch_line = format!("{} • {}", p.chapter_name, s.source_name);
        let picked = self.selecting && self.selected.contains(&i);
        let r_d = design::resolved();
        let card_grp: gpui::SharedString = gpui::SharedString::from(format!("hist-pano-{i}"));
        let pano_el = div()
            .id(("history-pano", i))
            .group(card_grp.clone())
            .relative()
            .w(u(w))
            .h(u(PANO_CARD_H))
            .p(u(11.))
            .rounded(u(r_d.radii.card))
            .overflow_hidden()
            .bg(if picked { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
            .flex()
            .items_stretch()
            .gap(u(12.))
            .cursor_pointer();
        ui::apply_surface_rim(pano_el, &r_d, r_d.radii.card)
            .when(!picked, |d| {
                d.when_some(glow_rest, |d, bg| d.child(div().absolute().inset_0().bg(bg)))
                    .when(glow_rest.is_none(), |d| {
                        d.when_some(glow_hover, |d, bg| {
                            d.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .opacity(0.)
                                    .group_hover(card_grp.clone(), |st| st.opacity(1.))
                                    .bg(bg),
                            )
                        })
                    })
            })
            .when(picked && r_d.edge_style != design::EdgeStyle::SolidFill, |d| {
                d.border_color(if r_d.allows_colored_outer_ring {
                    theme::with_alpha(theme::accent(), (r_d.max_accent_border_alpha * 255.).round() as u8)
                } else {
                    theme::rim_strong()
                })
            })
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                let s = &this.rows[i];
                let source = this.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                crate::menu::show(source, s.manga.clone(), None, ev.position, cx);
            }))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .rounded(u(r_d.radii.ctrl))
                    .overflow_hidden()
                    .when(dim_done, |d| d.opacity(0.55))
                    .child(cover(image, &title, 56., 82., 0))
                    .when(self.selecting, |d| {
                        d.child(selection_checkbox(picked, true).absolute().top(u(4.)).left(u(4.)))
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(3.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(u(6.))
                            .child(
                                div()
                                    .id(("history-pano-title", i))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(u(13.5))
                                    .line_height(u(16.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                                    .child(title)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_series(i, cx);
                                        cx.stop_propagation();
                                    })),
                            )
                            .when(!self.selecting, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(u(0.))
                                        .right(u(0.))
                                        .child(
                                            crate::remove_history_button(("history-pano-rm", i), card_grp, true)
                                                .size(u(22.))
                                                .rounded(u(r_d.radii.btn))
                                                .hover(|st| st.bg(rgb(theme::hover())))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.confirm_clear = None;
                                                    this.confirm_task = None;
                                                    this.delete_error = false;
                                                    let (source, url) = {
                                                        let s = &this.rows[i];
                                                        (s.source.clone(), s.url().to_string())
                                                    };
                                                    this.store.update(cx, |store, cx| store.remove_from_history(&source, &url, cx));
                                                })),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(("history-pano-ch", i))
                            .truncate()
                            .text_size(u(11.5))
                            .text_color(rgb(theme::muted()))
                            .child(ch_line),
                    )
                    .child(
                        div()
                            .mt_auto()
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .when(p.pages > 0, |d| {
                                d.child(ui::progress_bar(pct, theme::accent()))
                            })
                            .child(
                                div()
                                    .id(("history-pano-meta", i))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(6.))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(full_when.clone().into())).into())
                                    .child(div().text_size(u(10.5)).text_color(rgb(theme::body())).truncate().child(pg_lbl))
                                    .child(div().flex_none().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(short_when)),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.resume(i, cx)))
            .into_any_element()
    }

    fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let now = now_ms();
        match self.items.get(ix).copied() {
            Some(Item::Day(first_pos)) => {
                let si = self.shown[first_pos];
                let ms = if self.use_events {
                    self.events.get(si).map_or(0, |e| e.at)
                } else {
                    self.rows[si].progress.as_ref().map_or(0, |p| p.at)
                };
                let label = Self::day_heading(ms, now);
                div()
                    .px(u(PAD))
                    .pt(u(if ix == 0 { 16. } else { 26. }))
                    .pb(u(10.))
                    .font_family(crate::fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(theme::faint()))
                    .child(label)
                    .into_any_element()
            }
            Some(Item::Row(start, end)) => {
                let pano = !self.use_events && self.store.read(cx).prefs().history_panorama && !self.store.read(cx).prefs().history_list;
                let timeline = self.use_events;
                let row_gap = if timeline { TIMELINE_GAP } else if pano { PANO_GAP } else { GAP };
                let cards: Vec<AnyElement> = (start..end)
                    .map(|k| {
                        let el = if timeline {
                            self.timeline_card(self.shown[k], now, cx)
                        } else if pano {
                            self.panorama_card(self.shown[k], now, cx)
                        } else {
                            self.card(self.shown[k], now, cx)
                        };
                        div().w(u(self.card_w)).flex_none().child(el).into_any_element()
                    })
                    .collect();
                div().flex().gap(u(row_gap)).px(u(PAD)).pb(u(row_gap)).children(cards).into_any_element()
            }
            Some(Item::Line(pos)) => self.line(self.shown[pos], now, cx),
            Some(Item::LoadMore) => div()
                .w_full()
                .px(u(PAD))
                .py(u(16.))
                .flex()
                .justify_center()
                .child(ui::action_button(
                    "hist-load-more",
                    if self.loading { "Loading…" } else { "Load more entries" },
                    ui::ButtonTone::Secondary,
                ).on_click(cx.listener(|this, _, _, cx| {
                    if this.loading {
                        return;
                    }
                    this.timeline_limit += 300;
                    this.loading = true;
                    let generation = this.data_gen;
                    let limit = this.timeline_limit.saturating_add(1);
                    let events = this.store.read(cx).read_events(limit, cx);
                    this.load_task = Some(cx.spawn(async move |this, cx| {
                        let events = events.await;
                        let _ = this.update(cx, |this, cx| {
                            this.loading = false;
                            this.load_task = None;
                            if generation == this.data_gen {
                                this.pending_load_more_splice = true;
                                this.refresh(events, cx);
                            } else {
                                this.pending_load_more_splice = false;
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                })))
                .into_any_element(),
            None => div().into_any_element(),
        }
    }
}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.zoom_seen != crate::zoom() {
            self.zoom_seen = crate::zoom();
            self.list.remeasure();
        }
        if self.confirm_clear.is_some_and(|t| t.elapsed() > CONFIRM_FOR) {
            self.confirm_clear = None;
            self.confirm_task = None;
        }
        let (undo_series, undo_events) = self.store.read(cx).history_undo_counts();
        let undo_count = undo_series.max(undo_events);
        let (as_list, as_pano) = {
            let p = self.store.read(cx).prefs();
            (p.history_list, p.history_panorama)
        };
        self.layout.pick(if as_list { 2 } else if as_pano { 1 } else { 0 });
        self.use_events = self.view_mode.selected == 1;
        let key = (self.data_gen, self.query.clone(), self.filters, self.use_events, self.day_filter.clone());
        if self.loaded != Some(self.data_gen) {
            if !self.loading {
                self.loading = true;
                let generation = self.data_gen;
                let limit = self.timeline_limit.saturating_add(1);
                let events = self.store.read(cx).read_events(limit, cx);
                self.load_task = Some(cx.spawn(async move |this, cx| {
                    let events = events.await;
                    let _ = this.update(cx, |this, cx| {
                        this.loading = false;
                        this.load_task = None;
                        if generation == this.data_gen {
                            this.pending_load_more_splice = false;
                            this.refresh(events, cx);
                        }
                        cx.notify();
                    });
                }));
            }
            if self.loaded.is_none() {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::empty_state("icons/refresh.svg", "Loading history…", "Reading your recent chapters and timeline.", None));
            }
        }
        if self.built.as_ref() != Some(&key) {
            let filter_key = (self.query.clone(), self.filters, self.use_events, self.day_filter.clone());
            if self.last_filter_key.as_ref() != Some(&filter_key) {
                self.selected.clear();
                self.confirm_clear = None;
                self.confirm_task = None;
                self.last_filter_key = Some(filter_key);
            }
            let store = self.store.read(cx);
            let q = &self.query;
            self.shown = if self.use_events {
                (0..self.events.len())
                    .filter(|&i| {
                        let e = &self.events[i];
                        let saved = store.get(&e.source, &e.url);
                        let unfinished = !self.filters.manga || self.unfinished.contains(&(e.source.clone(), e.url.clone()));
                        if !self.filters.matches(saved, unfinished, e.page, e.pages) { return false }
                        if let Some(day) = &self.day_filter && crate::time::ymd(e.at) != *day { return false }
                        if q.is_empty() { return true }
                        let title = saved.map(|s| store.display_title(&s.source, s.url(), s.title())).unwrap_or(&e.url);
                        crate::library::fuzzy_title_hit(title, q)
                            || saved.is_some_and(|s| crate::library::fuzzy_title_hit(s.title(), q) || s.source_name.to_lowercase().contains(q))
                            || e.chapter_name.to_lowercase().contains(q)
                            || e.source.to_lowercase().contains(q)
                    })
                    .collect()
            } else {
                (0..self.rows.len())
                    .filter(|&i| {
                        let s = &self.rows[i];
                        let Some(p) = &s.progress else { return false };
                        let unfinished = !self.filters.manga || self.unfinished.contains(&(s.source.clone(), s.url().to_owned()));
                        if !self.filters.matches(Some(s), unfinished, p.page, p.pages) { return false }
                        if q.is_empty() { return true }
                        let ch = s.progress.as_ref().map_or("", |p| p.chapter_name.as_str());
                        let disp = store.display_title(&s.source, s.url(), s.title());
                        crate::library::fuzzy_title_hit(disp, q) || crate::library::fuzzy_title_hit(s.title(), q) || s.source_name.to_lowercase().contains(q) || ch.to_lowercase().contains(q)
                    })
                    .collect()
            };
            self.built = Some(key);
            let max_len = if self.use_events { self.events.len() } else { self.rows.len() };
            self.selected.retain(|&i| i < max_len);
        }
        let pano = !as_list && as_pano && !self.use_events;
        let cw = crate::content_width(window);
        self.content_w = cw / crate::zoom().max(0.5);
        let avail = (self.content_w - 2. * PAD).max(200.);
        let (cols, raw_card_w) = if self.use_events {
            let t_cols = if as_list || self.content_w < 900. { 1 } else { 2 };
            let t_w = (avail - TIMELINE_GAP * (t_cols - 1) as f32) / t_cols as f32;
            (t_cols, t_w)
        } else if pano {
            let p_cols = (((avail + PANO_GAP) / 442.).floor() as usize).max(1);
            let p_w = ((avail - PANO_GAP * (p_cols - 1) as f32) / p_cols as f32).max(200.);
            (p_cols, p_w)
        } else {
            crate::covers::grid_capped(cw, PAD, GAP, CARD_W, 198.)
        };
        self.cols = cols;
        self.card_w = if cols == 1 && !self.use_events && !pano {
            raw_card_w.min((CARD_W * 1.65).round())
        } else {
            raw_card_w
        };
        let effective_list = as_list && !self.use_events;
        let narrow_list = effective_list && self.content_w < 740.;
        let mut items = Vec::new();
        let mut pos = 0;
        while pos < self.shown.len() {
            let day = self.day_of(self.shown[pos]);
            let end = pos + self.shown[pos..].iter().take_while(|&&si| self.day_of(si) == day).count();
            items.push(Item::Day(pos));
            if effective_list {
                items.extend((pos..end).map(Item::Line));
            } else {
                let mut r = pos;
                while r < end {
                    items.push(Item::Row(r, (r + self.cols).min(end)));
                    r += self.cols;
                }
            }
            pos = end;
        }
        let has_more = self.use_events && self.has_more_events;
        if has_more {
            items.push(Item::LoadMore);
        }
        let r_design = design::resolved();
        let design_sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            r_design.families.cards.hash(&mut h);
            r_design.families.rows.hash(&mut h);
            r_design.edge_style.hash(&mut h);
            r_design.density_pad_scale.to_bits().hash(&mut h);
            r_design.radius_scale.to_bits().hash(&mut h);
            r_design.row_card_style.hash(&mut h);
            self.use_events.hash(&mut h);
            narrow_list.hash(&mut h);
            h.finish()
        };
        let layout_key = (items.len(), effective_list, pano, self.cols, self.card_w.round() as i32, crate::zoom().to_bits(), design_sig);
        let allow_splice = std::mem::take(&mut self.pending_load_more_splice);
        if self.list_layout != Some(layout_key) || items.len() != self.list.item_count() {
            if allow_splice
                && let Some((old_len, old_list, old_pano, old_cols, old_cw, old_z, old_dsig)) = self.list_layout
                && old_list == effective_list
                && old_pano == pano
                && old_cols == self.cols
                && old_cw == self.card_w.round() as i32
                && old_z == crate::zoom().to_bits()
                && old_dsig == design_sig
                && self.use_events
                && self.had_load_more
                && old_len > 0
                && items.len() >= old_len.saturating_sub(1)
                && self.list.item_count() == old_len
            {
                let prev_end = old_len.saturating_sub(1);
                let new_count = items.len().saturating_sub(prev_end);
                self.list.splice(prev_end..old_len, new_count);
            } else {
                let prev_top = self.list.logical_scroll_top();
                let keep_scroll = self.list_layout.is_some_and(|(_, ol, op, oc, _, _, od)| {
                    ol == effective_list && op == pano && oc == self.cols && od == design_sig
                });
                let h = u(row_height_estimate(effective_list, pano, self.use_events, narrow_list, self.card_w, &r_design));
                self.list.reset_with_uniform_height(items.len(), h);
                if let Some(saved) = self.pending_scroll_restore.take() {
                    let clamped = gpui::ListOffset {
                        item_ix: saved.item_ix.min(items.len().saturating_sub(1)),
                        offset_in_item: saved.offset_in_item,
                    };
                    self.list.scroll_to(clamped);
                } else if keep_scroll && prev_top.item_ix < items.len() {
                    self.list.scroll_to(prev_top);
                }
            }
            self.list_layout = Some(layout_key);
            self.had_load_more = has_more;
            self.list_card_w = self.card_w;
        } else if !effective_list && (self.card_w - self.list_card_w).abs() > 2. {
            self.list.remeasure();
            self.list_card_w = self.card_w;
        } else if self.items != items {
            self.list.remeasure();
        }
        self.items = items;
        let total = if self.use_events { self.events.len() } else { self.rows.len() };
        if total == 0 {
            self.selecting = false;
            self.selected.clear();
        }
        let count = self.shown.len();
        let unit = if self.use_events {
            if total == 1 { "entry" } else { "entries" }
        } else {
            "series"
        };
        let note = if count != total || !self.query.is_empty() {
            format!("{} of {} {unit}", crate::stats::fmt_num(count as u64), crate::stats::fmt_num(total as u64))
        } else {
            format!("{} {unit}", crate::stats::fmt_num(total as u64))
        };
        let confirming = self.confirm_clear.is_some();
        let this = cx.entity();
        let mut actions: Vec<AnyElement> = Vec::new();
        if total > 0 {
            actions.push(
                ui::action_button(
                    "hist-select",
                    if self.selecting { "Done" } else { "Select" },
                    if self.selecting { ui::ButtonTone::AccentText } else { ui::ButtonTone::Secondary },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.selected.clear();
                    this.confirm_clear = None;
                    this.confirm_task = None;
                    this.selecting = !this.selecting;
                    if !this.selecting {
                        this.delete_error = false;
                    }
                    cx.notify();
                }))
                .into_any_element(),
            );
            if !self.selecting || !self.selected.is_empty() {
                actions.push(
                    crate::ui::confirm_button(
                        "clear-history",
                        if self.selecting { "Delete selected" } else { "Clear all" },
                        if self.selecting { crate::ui::confirm_label("delete") } else { crate::ui::confirm_label("clear") },
                        confirming,
                    )
                    .when(!self.selecting, |b| b.tooltip(|_, cx| cx.new(|_| crate::Tip("Clears all visible reading history and timeline entries.".into())).into()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.confirm_clear.take().is_some_and(|t| t.elapsed() <= CONFIRM_FOR) {
                            if this.selecting { return this.delete_selection(cx) }
                            if !this.store.update(cx, |s, cx| s.clear_history(cx)) {
                                this.delete_error = true;
                                cx.notify();
                            } else {
                                this.delete_error = false;
                            }
                        } else {
                            let armed = Instant::now();
                            this.confirm_clear = Some(armed);
                            this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(CONFIRM_FOR).await;
                                let _ = this.update(cx, |this, cx| {
                                    if this.confirm_clear == Some(armed) {
                                        this.confirm_clear = None;
                                        this.confirm_task = None;
                                        cx.notify();
                                    }
                                });
                            }));
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
                );
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(PAD))
                    .pt(u(ui::TOP_PAD))
                    .pb(u(10.))
                    .child(ui::page_header_bar("History", None, Some(note.into()), actions)),
            )
            .child(self.tools(total, cx))
            .when(self.store.read(cx).history_restore_error(), |d| {
                d.child(
                    div()
                        .px(u(PAD))
                        .mb(u(8.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(8.))
                        .child(div().text_size(u(12.5)).text_color(rgb(theme::danger_text())).child("Could not restore Timeline entries on Undo."))
                        .child(
                            ui::action_button_compact("hist-restore-err-dismiss", "Dismiss", ui::ButtonTone::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |s, cx| {
                                        s.clear_history_restore_error();
                                        cx.notify();
                                    });
                                })),
                        ),
                )
            })
            .when(undo_count > 0, |d| {
                let seq = self.store.read(cx).history_undo_gen();
                d.child(div().px(u(PAD)).mb(u(8.)).child(crate::history_undo_banner(
                    "hist",
                    self.store.clone(),
                    undo_series,
                    undo_events,
                    seq,
                )))
            })
            .children((count == 0).then(|| {
                let (icon, heading, body, cta): (&'static str, &'static str, &'static str, Option<AnyElement>) = if total == 0 && has_more {
                    (
                        "icons/rows.svg",
                        "No visible entries on this page",
                        "Load older entries below to inspect earlier reading history.",
                        Some(
                            ui::action_button("hist-empty-more", if self.loading { "Loading…" } else { "Load older entries" }, ui::ButtonTone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.loading {
                                        return;
                                    }
                                    this.timeline_limit += 300;
                                    this.loading = true;
                                    let generation = this.data_gen;
                                    let limit = this.timeline_limit.saturating_add(1);
                                    let events = this.store.read(cx).read_events(limit, cx);
                                    this.load_task = Some(cx.spawn(async move |this, cx| {
                                        let events = events.await;
                                        let _ = this.update(cx, |this, cx| {
                                            this.loading = false;
                                            this.load_task = None;
                                            if generation == this.data_gen {
                                                this.pending_load_more_splice = true;
                                                this.refresh(events, cx);
                                            } else {
                                                this.pending_load_more_splice = false;
                                            }
                                            cx.notify();
                                        });
                                    }));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    )
                } else if total == 0 {
                    (
                        "icons/rows.svg",
                        "Nothing read yet",
                        "Chapters you open and read will appear here by day.",
                        None,
                    )
                } else {
                    (
                        "icons/search.svg",
                        "Nothing matches",
                        "No history entries match your search or filters.",
                        Some(
                            ui::action_button("hist-empty-reset", "Reset filters", ui::ButtonTone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filters = Filters::default();
                                    this.set_day_filter(None, cx);
                                    this.query.clear();
                                    this.search.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    )
                };
                div()
                    .px(u(PAD))
                    .child(ui::empty_state(icon, heading, body, cta))
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list(self.list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.item(ix, cx))).size_full())
                    .child(crate::scrollbar("history-list", self.list.clone())),
            )
    }
}

#[test]
fn combined_history_filters_match_only_partial_chapters() {
    let filter = Filters { manga: true, chapter: true, outside: true };
    assert!(filter.matches(None, true, 0, 5));
    assert!(!filter.matches(None, true, 4, 5));
    assert!(!filter.matches(None, false, 1, 5));
    assert!(!filter.matches(None, true, 0, 0));
}

#[test]
fn history_row_height_and_when_format_cover_all_modes() {
    let r = design::resolved();
    assert_eq!(row_height_estimate(false, false, true, false, 400., &r), TIMELINE_CARD_H + TIMELINE_GAP);
    let expected_list = if r.row_card_style { 74. } else { 68. };
    assert_eq!(row_height_estimate(true, false, false, false, 200., &r), expected_list);
    assert_eq!(row_height_estimate(true, false, false, true, 200., &r), 86.);
    assert_eq!(row_height_estimate(false, true, false, false, 320., &r), PANO_CARD_H + PANO_GAP);
    let h_grid = row_height_estimate(false, false, false, false, 180., &r);
    assert!(h_grid > 180.);
    assert_eq!(page_label(0, 0), None);
    assert_eq!(page_label(4, 20).as_deref(), Some("Page 5/20"));
    assert_eq!(format_when_cell(0, 0, "today"), "today");
    assert_eq!(format_when_cell(4, 20, "today"), "Page 5/20 • today");
}

//! The library screen: continue reading, saved series with rich filters/display modes/bulk actions, and Updates.

mod options;
mod panels;
pub mod forecast;
mod bulk;
mod cards;
mod modals;
mod model;
mod types;
mod updater;
pub use types::{BulkMigrate, GoBrowse, GoLibrarySettings, Notice, OpenMangaChapters, Resume};
pub(crate) use cards::{page_shelf, shelf_arrow};
pub(crate) use model::day_label;
use cards::{card_layout_metrics, list_cover_h};
use modals::duplicate_indices_union;
use model::has_archive_ext;
use types::*;
pub(crate) use options::fuzzy_title_hit;
use options::{Filters, Group, autocomplete_candidates, matches_smart_query_ov, series_genres, tag_priority_score};
use crate::store::LibraryOptions;
use crate::browse::OpenManga;
use crate::covers::{CARD_W, Covers, Fetch, cover, cover_with_downloads, download_icon, grid, grid_capped};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::Source;
use crate::segmented::Segmented;
use crate::store::{Series, Store, now_ms};
use crate::{theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, EventEmitter,
    FontWeight, InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Task, Window, div, list, point, prelude::FluentBuilder, px, relative, rgb,
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

type FlipMap = HashMap<SeriesKey, (f32, f32)>;

pub struct Library {
    panels: panels::Panels,
    errors: UpdateErrors,
    error_rows: Arc<Vec<usize>>,
    errors_dirty: bool,
    error_scroll: gpui::UniformListScrollHandle,
    upd_picker_scroll: ScrollHandle,
    skipped_scroll: ScrollHandle,
    updates_variant_seen: Option<crate::design::Variant>,
    pub updates_page: bool,
    page_seen: bool,
    store: Entity<Store>,
    registry: Entity<Registry>,
    cache: Entity<ImageCache>,
    covers: Covers,
    list: ListState,
    tall: Pixels,
    zoom_seen: f32,
    items: Vec<Item>,
    held: Option<Held>,
    rest: Option<ListOffset>,
    settle: u8,
    cols: usize,
    card_w: f32,
    width: f32,
    flip_prev: FlipMap,
    flip_anim: Option<(Instant, FlipMap)>,
    series: Vec<Series>,
    library_len: usize,
    updates: Vec<(usize, usize)>,
    drops: Vec<Drop>,
    grouped_drops: Vec<(usize, Vec<usize>, i64, String)>,
    filtered_drop_chapters: HashMap<usize, Vec<usize>>,
    day_stats: HashMap<String, (usize, usize, usize)>,
    expanded_drops: HashSet<String>,
    updates_limit: usize,
    updates_total_available: usize,
    updates_filter: UpdatesFilter,
    updates_view: UpdatesView,
    updates_view_switch: Segmented,
    updates_cols: usize,
    drop_w: f32,
    checking: Option<(usize, usize)>,
    cancel_update: Arc<std::sync::atomic::AtomicBool>,
    update_menu_open: bool,
    update_menu_closed: Option<Instant>,
    upd_filters_open: bool,
    upd_filters_closed: Option<Instant>,
    locked: bool,
    launch_checked: bool,
    last_auto_attempt: Option<Instant>,
    skipped: Vec<Failing>,
    skipped_open: bool,
    skipped_closed: Option<Instant>,
    smart_skipped: usize,
    errors_path: std::path::PathBuf,
    errors_save_rev: Arc<std::sync::atomic::AtomicU64>,
    errors_save_lock: Arc<std::sync::Mutex<()>>,
    disk_refresh_all: bool,
    preserve_updates_scroll: bool,
    filter: Filters,
    filter_or: bool,
    tracker_statuses: Vec<i64>,
    presets_open: bool,
    preset_name: Entity<TextInput>,
    preset_err: String,
    group: Group,
    group_key: String,
    cards: crate::store::CardOptions,
    view_id: Option<i64>,
    shuffle: i64,
    sort: Sort,
    reversed: bool,
    display: Display,
    card_size: CardSize,
    search: Entity<TextInput>,
    query: String,
    ac_matches: Vec<String>,
    ac_index: usize,
    ac_scroll: ScrollHandle,
    relayout: bool,
    shelves: Vec<crate::store::Category>,
    category: Option<i64>,
    dynamic_cat: Option<i64>,
    smart_open: bool,
    smart_edit_id: Option<i64>,
    smart_scroll: ScrollHandle,
    presets_scroll: ScrollHandle,
    smart_name: Entity<TextInput>,
    smart_query: Entity<TextInput>,
    smart_err: String,
    show_hidden_cats: bool,
    pin_open: bool,
    pin_input: Entity<TextInput>,
    pin_err: String,
    show_dupes: bool,
    dupes_open: bool,
    dupes_keep: HashMap<String, (String, String)>,
    dupes_scroll: ScrollHandle,
    dupes_note: String,
    dupes_limit: usize,
    dupes_filter: u8,
    confirm_item: Option<String>,
    confirm_item_task: Option<Task<()>>,
    tools_open: bool,
    tools_closed: Option<Instant>,
    display_scroll: ScrollHandle,
    vp_h: f32,
    last_scroll: ListOffset,
    filter_scroll: ScrollHandle,
    dial: Entity<crate::dial::Dial>,
    dial_labels: Option<(Vec<String>, usize)>,
    cat_scroll: ScrollHandle,
    groups_scroll: ScrollHandle,
    sort_open: bool,
    sort_closed: Option<Instant>,
    display_open: bool,
    display_closed: Option<Instant>,
    display_tab: u8,
    group_open: bool,
    group_closed: Option<Instant>,
    filter_open: bool,
    filter_closed: Option<Instant>,
    bulk_mode: bool,
    selected: BTreeSet<(String, String)>,
    last_selected: Option<(String, String)>,
    bulk_cat_open: bool,
    bulk_more_open: bool,
    bulk_cat_scroll: ScrollHandle,
    bulk_confirm: Option<&'static str>,
    bulk_confirm_task: Option<Task<()>>,
    kept: usize,
    shown: Vec<usize>,
    shelf: Vec<usize>,
    shelf_dirty: bool,
    today_count: usize,
    shelf_scroll: ScrollHandle,
    shelf_anim: Option<Task<()>>,
    shelf_shape: (bool, bool, u32),
    undo_count: usize,
    data_gen: u64,
    store_gen_seen: (u64, u64, u64),
    shelf_gen_seen: u64,
    stats: Vec<crate::store::Stats>,
    built_data: Option<(u64, bool, bool)>,
    on_disk: HashMap<(String, String), (HashSet<String>, usize)>,
    disk_scan: Option<Task<()>>,
    disk_dirty: bool,
    read_flags: HashMap<usize, Vec<bool>>,
    disk_seen: u64,
    built_view: Option<ViewKey>,
    fresh_total: usize,
    library_new_total: usize,
    dupe_count: usize,
    dupe_group_count: usize,
    dupe_groups_all: Vec<Vec<usize>>,
    dupe_indices: HashSet<usize>,
    local_cbz_indices: HashSet<usize>,
    tab_counts: (usize, HashMap<i64, usize>, Vec<usize>),
    _subs: Vec<Subscription>,
}


impl EventEmitter<OpenManga> for Library {}
impl EventEmitter<Resume> for Library {}
impl EventEmitter<GoBrowse> for Library {}
impl EventEmitter<GoLibrarySettings> for Library {}
impl EventEmitter<OpenMangaChapters> for Library {}
impl EventEmitter<BulkMigrate> for Library {}
impl EventEmitter<Notice> for Library {}


impl Library {
    pub fn new(store: Entity<Store>, registry: Entity<Registry>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let dial = gpui::AppContext::new(cx, crate::dial::Dial::new);
        let downloads = crate::downloads::get(cx);
        let search = cx.new(|cx| {
            let mut t = TextInput::new("Filter library…", cx);
            t.accept_tab = true;
            t
        });
        let subs = vec![
            cx.observe(&downloads, |this, _, cx| {
                if this.disk_seen != this.store.read(cx).downloads_gen() {
                    cx.notify();
                }
            }),
            cx.subscribe(&dial, |this, _, p: &crate::dial::Picked, cx| {
                this.category = if p.0 == 0 { None } else { this.shelves.get(p.0 - 1).map(|c| c.id) };
                this.dynamic_cat = None;
                this.shelf_dirty = true;
                this.shelf_anim = None;
                this.shelf_scroll.set_offset(Default::default());
                this.held = None;
                this.relayout = true;
                cx.notify();
            }),
            cx.observe(&store, |this, store, cx| {
                let s = store.read(cx);
                let g = (s.library_gen(), s.overrides_gen(), s.progress_gen());
                let hg = s.history_gen();
                if g != this.store_gen_seen {
                    this.store_gen_seen = g;
                    this.shelf_gen_seen = hg;
                    this.data_gen += 1;
                } else if hg != this.shelf_gen_seen {
                    this.shelf_gen_seen = hg;
                    this.shelf_dirty = true;
                }
                cx.notify();
            }),
            cx.observe(&registry, |this, reg, cx| {
                this.invalidate_downloads();
                if this.filter.state(Filter::Orphaned) != 0 {
                    this.built_view = None;
                    this.relayout = true;
                }
                if reg.read(cx).ready {
                    this.maybe_launch_check(cx);
                }
                cx.notify();
            }),
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit)
                    && !this.ac_matches.is_empty()
                    && let Some(cand) = this.ac_matches.get(this.ac_index).cloned()
                {
                    input.update(cx, |i, cx| {
                        i.clear_on_escape = true;
                        i.set_text(cand, cx);
                    });
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    cx.notify();
                    return;
                }
                if matches!(ev, InputEvent::Blur | InputEvent::Submit) && !this.ac_matches.is_empty() {
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    input.update(cx, |i, _| i.clear_on_escape = true);
                }
                cx.notify();
            }),
            cx.subscribe(&search, |this, _, ev: &crate::input::ArrowKey, cx| {
                if !this.ac_matches.is_empty() {
                    let len = this.ac_matches.len() as isize;
                    this.ac_index = (this.ac_index as isize + ev.0 as isize).rem_euclid(len) as usize;
                    this.ac_scroll.scroll_to_item(this.ac_index);
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, input, _: &crate::input::TabComplete, cx| {
                let raw = input.read(cx).text.clone();
                if this.ac_matches.len() > 1 && this.ac_matches.get(this.ac_index).is_some_and(|m| m == &raw) {
                    this.ac_index = (this.ac_index + 1) % this.ac_matches.len();
                    let next = this.ac_matches[this.ac_index].clone();
                    input.update(cx, |i, cx| i.set_text(next, cx));
                    this.ac_scroll.scroll_to_item(this.ac_index);
                    cx.notify();
                    return;
                }
                let (sources, genres) = {
                    let mut srcs = Vec::new();
                    let mut gset = HashSet::new();
                    let store = this.store.read(cx);
                    for s in &this.series[..this.library_len] {
                        if !srcs.contains(&s.source_name) {
                            srcs.push(s.source_name.clone());
                        }
                        let ov_g = store.override_for(&s.source, s.url()).map(|o| o.genre.as_str());
                        for g in series_genres(s, ov_g) {
                            gset.insert(g);
                        }
                    }
                    srcs.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
                    let mut genres: Vec<String> = gset.into_iter().collect();
                    genres.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
                    (srcs, genres)
                };
                let cands = autocomplete_candidates(&raw, &sources, &genres);
                if cands.len() == 1 {
                    let only = cands[0].clone();
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    input.update(cx, |i, cx| {
                        i.clear_on_escape = true;
                        if only != raw {
                            i.set_text(only, cx);
                        }
                    });
                } else if let Some(first) = cands.first().cloned() {
                    this.ac_matches = cands;
                    this.ac_index = 0;
                    input.update(cx, |i, cx| {
                        i.clear_on_escape = false;
                        i.set_text(first, cx);
                    });
                    this.ac_scroll.scroll_to_item(0);
                } else {
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    input.update(cx, |i, _| i.clear_on_escape = true);
                }
                cx.notify();
            }),
            cx.observe(&search, |this, input, cx| {
                let raw = input.read(cx).text.clone();
                let mut ac_cleared = false;
                if !this.ac_matches.is_empty() && this.ac_matches.get(this.ac_index).is_some_and(|m| m != &raw) {
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    input.update(cx, |i, _| i.clear_on_escape = true);
                    ac_cleared = true;
                }
                let q = raw.trim().to_string();
                if q != this.query {
                    this.query = q;
                    this.relayout = true;
                    cx.notify();
                } else if ac_cleared {
                    cx.notify();
                }
            }),
        ];
        let prefs = store.read(cx).prefs();
        let display = if cfg!(debug_assertions) && std::env::var("NANO_LIBRARY").as_deref() == Ok("list") {
            Display::List
        } else {
            Display::from_key(&prefs.library_display)
        };
        let filter = Filters::parse(&prefs.library_filter);
        let filter_or = prefs.library_options.filter_or;
        let tracker_statuses = prefs.library_options.tracker_statuses.clone();
        let sort = Sort::from_key(&prefs.library_sort);
        let reversed = prefs.library_reversed;
        let card_size = CardSize::from_key(&prefs.library_card_size);
        let updates_view = UpdatesView::from_key(&prefs.updates_view);
        let start_on = prefs.start_on.parse().ok();
        let group = if start_on.is_some() { Group::Categories } else { Group::parse(&prefs.library_options.group) };
        let cards = prefs.library_options.cards.clone();
        let pin_input = cx.new(|cx| {
            let mut i = TextInput::new("Enter privacy PIN", cx);
            i.set_secret(true);
            i.set_sensitive(true);
            i.icon = false;
            i
        });
        cx.subscribe(&pin_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.submit_pin(cx);
            }
        }).detach();
        let smart_name = cx.new(|cx| {
            let mut i = TextInput::new("e.g. Ongoing Manhwa", cx);
            i.icon = false;
            i
        });
        let smart_query = cx.new(|cx| {
            let mut i = TextInput::new("e.g. genre:action && status:ongoing", cx);
            i.icon = false;
            i
        });
        let preset_name = cx.new(|cx| {
            let mut i = TextInput::new("e.g. Weekend Manhwa", cx);
            i.icon = false;
            i
        });
        for inp in [&smart_name, &smart_query] {
            cx.subscribe(inp, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.save_smart_category(cx);
                }
            }).detach();
        }
        cx.observe(&smart_query, |_, _, cx| cx.notify()).detach();
        cx.observe(&smart_name, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&preset_name, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.save_view_preset(cx);
            }
        }).detach();
        let errors_path = store.read(cx).dir().join("update_errors.json");
        let saved_errors = load_update_errors(&errors_path);
        Library {
            shelves: vec![],
            category: start_on,
            dynamic_cat: None,
            smart_open: false,
            smart_edit_id: None,
            smart_name,
            smart_query,
            smart_err: String::new(),
            presets_open: false,
            preset_name,
            preset_err: String::new(),
            group,
            group_key: String::new(),
            cards,
            view_id: None,
            shuffle: now_ms(),
            show_hidden_cats: false,
            pin_open: false,
            pin_input,
            pin_err: String::new(),
            show_dupes: false,
            dupes_open: false,
            dupes_keep: HashMap::new(),
            dupes_scroll: ScrollHandle::new(),
            dupes_note: String::new(),
            dupes_limit: 30,
            dupes_filter: 0,
            confirm_item: None,
            confirm_item_task: None,
            tools_open: false,
            tools_closed: None,
            display_scroll: ScrollHandle::new(),
            vp_h: 720.,
            last_scroll: ListOffset::default(),
            filter_scroll: ScrollHandle::new(),
            dial,
            dial_labels: None,
            cat_scroll: ScrollHandle::new(),
            groups_scroll: ScrollHandle::new(),
            updates_page: false,
            page_seen: false,
            store,
            registry,
            cache,
            covers: Covers::default(),
            zoom_seen: 0.,
            tall: px(0.),
            list: ListState::new(0, ListAlignment::Top, u(800.)),
            items: vec![],
            held: None,
            rest: None,
            settle: 0,
            cols: 1,
            card_w: card_size.width(),
            width: 0.,
            flip_prev: HashMap::new(),
            flip_anim: None,
            series: vec![],
            library_len: 0,
            updates: vec![],
            drops: vec![],
            grouped_drops: vec![],
            filtered_drop_chapters: HashMap::new(),
            day_stats: HashMap::new(),
            expanded_drops: HashSet::new(),
            updates_limit: UPDATES,
            updates_total_available: 0,
            updates_variant_seen: None,
            updates_filter: UpdatesFilter::All,
            updates_view,
            updates_view_switch: Segmented::new(&["Compact", "Cards", "Grouped", "Panorama"], updates_view.index()),
            updates_cols: 1,
            drop_w: 0.,
            checking: None,
            cancel_update: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_menu_open: false,
            update_menu_closed: None,
            upd_filters_open: false,
            upd_filters_closed: None,
            locked: false,
            launch_checked: false,
            last_auto_attempt: None,
            skipped: vec![],
            skipped_open: false,
            skipped_closed: None,
            smart_skipped: 0,
            errors_path,
            errors_save_rev: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            errors_save_lock: Arc::new(std::sync::Mutex::new(())),
            disk_refresh_all: false,
            preserve_updates_scroll: false,
            panels: panels::Panels::default(),
            errors: UpdateErrors { messages: saved_errors, open: false },
            error_rows: Default::default(),
            errors_dirty: true,
            error_scroll: gpui::UniformListScrollHandle::new(),
            upd_picker_scroll: ScrollHandle::new(),
            skipped_scroll: ScrollHandle::new(),
            filter,
            filter_or,
            tracker_statuses,
            sort,
            reversed,
            display,
            card_size,
            search,
            query: String::new(),
            ac_matches: vec![],
            ac_index: 0,
            ac_scroll: ScrollHandle::new(),
            relayout: false,
            sort_open: false,
            sort_closed: None,
            display_open: false,
            display_closed: None,
            display_tab: 0,
            group_open: false,
            group_closed: None,
            filter_open: false,
            filter_closed: None,
            bulk_mode: false,
            selected: BTreeSet::new(),
            last_selected: None,
            smart_scroll: ScrollHandle::new(),
            presets_scroll: ScrollHandle::new(),
            bulk_cat_open: false,
            bulk_more_open: false,
            bulk_cat_scroll: ScrollHandle::new(),
            bulk_confirm: None,
            bulk_confirm_task: None,
            kept: 0,
            shown: vec![],
            shelf: vec![],
            shelf_dirty: true,
            today_count: 0,
            shelf_scroll: ScrollHandle::new(),
            shelf_anim: None,
            shelf_shape: (false, false, 100),
            undo_count: 0,
            data_gen: 0,
            store_gen_seen: (0, 0, 0),
            shelf_gen_seen: 0,
            stats: vec![],
            built_data: None,
            on_disk: Default::default(),
            disk_scan: None,
            disk_dirty: true,
            read_flags: Default::default(),
            disk_seen: 0,
            built_view: None,
            fresh_total: 0,
            library_new_total: 0,
            dupe_count: 0,
            dupe_group_count: 0,
            dupe_groups_all: vec![],
            dupe_indices: Default::default(),
            local_cbz_indices: Default::default(),
            tab_counts: (0, Default::default(), vec![]),
            _subs: subs,
        }
    }

    pub(crate) fn has_open_drawer(&self) -> bool {
        self.errors.open || self.panels.is_open()
    }

    pub(crate) fn bulk_dock_active(&self) -> bool {
        self.bulk_mode && !self.updates_page
    }

    pub fn new_total(&self) -> usize {
        self.library_new_total
    }

    pub(crate) fn apply_stat_filter(&mut self, filter: crate::stats::LibraryStatFilter, cx: &mut Context<Self>) {
        self.close_all_overlays(cx);
        self.set_updates_page(false);
        self.reset_filters(cx);
        self.category = None;
        self.group_key.clear();
        let query_text = match filter {
            crate::stats::LibraryStatFilter::Category(cid) => {
                self.category = Some(cid);
                self.group = Group::Categories;
                String::new()
            }
            crate::stats::LibraryStatFilter::Source(src_id) => {
                self.group = Group::Sources;
                self.group_key = src_id;
                String::new()
            }
            crate::stats::LibraryStatFilter::Genre(g) => {
                let escaped = g.replace('"', "\\\"");
                format!("genre:\"{escaped}\"")
            }
            crate::stats::LibraryStatFilter::Status(st) => match st {
                "Completed" => "status:completed || status:\"publishing finished\"".to_string(),
                "Ongoing" => "status:ongoing".to_string(),
                "Hiatus" => "status:hiatus".to_string(),
                "Canceled" => "status:canceled".to_string(),
                "Licensed" => "status:licensed".to_string(),
                _ => "status:unknown".to_string(),
            },
        };
        self.query = query_text.to_lowercase();
        self.search.update(cx, |i, cx| i.set_text(query_text, cx));
        self.built_view = None;
        self.relayout = true;
        cx.notify();
    }

    /// Contextual breadcrumb for the window titlebar (`#02 D`).
    pub fn breadcrumb_label(&self, cx: &App) -> String {
        if self.updates_page {
            return "Updates".into();
        }
        if let Some(cid) = self.category
            && let Some(cat) = self.shelves.iter().find(|c| c.id == cid)
        {
            return format!("Library · {}", cat.name);
        }
        if let Some(did) = self.dynamic_cat
            && let Some(cat) = self.store.read(cx).prefs().library_options.dynamic_categories.iter().find(|c| c.id == did)
        {
            return format!("Library · {}", cat.name);
        }
        if !self.group_key.is_empty() {
            let label = if self.group == Group::Sources {
                self.series[..self.library_len]
                    .iter()
                    .find(|s| s.source == self.group_key)
                    .map(|s| s.source_name.as_str())
                    .unwrap_or(self.group_key.as_str())
            } else {
                self.group_key.as_str()
            };
            return format!("Library · {label}");
        }
        "Library · All".into()
    }


    fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.items.get(ix).cloned() {
            Some(Item::Heading) => {
                if self.updates_page {
                    let p = self.store.read(cx).prefs();
                    let stopping = self.cancel_update.load(std::sync::atomic::Ordering::Relaxed);
                    let smart_on = p.smart_updates;
                    let rel_ts = p.use_relative_timestamps();
                    let date_fmt = p.date_format.clone();
                    let note = match self.checking {
                        Some((done, total)) if stopping => format!("Stopping… {done}/{total}"),
                        Some((done, total)) => format!("Checking {done}/{total}"),
                        None if smart_on && self.smart_skipped > 0 => {
                            format!("{} unread • {} smart-skipped", crate::stats::fmt_num(self.fresh_total as u64), crate::stats::fmt_num(self.smart_skipped as u64))
                        }
                        None => format!("{} unread", crate::stats::fmt_num(self.fresh_total as u64)),
                    };
                    let last = p.library_options.updated_at.max(p.last_library_update);
                    let paused = p.updates_off;
                    let count = self.today_count;
                    let when = if last > 0 {
                        crate::time::format_date(last, rel_ts, &date_fmt)
                    } else {
                        "never".into()
                    };
                    let note = if paused && self.checking.is_none() {
                        format!("Updates paused • {note} • Last updated {when}")
                    } else {
                        format!("{note} • Last updated {when}")
                    };
                    let exclude = !p.show_excluded_updates;
                    let mut actions = vec![self.upcoming(cx).into_any_element()];
                    if let Some(sk) = self.skipped_note(cx) {
                        actions.push(sk);
                    }
                    if !self.error_rows.is_empty() {
                        actions.push(
                            crate::ui::action_button("update-errors", format!("Errors · {}", self.error_rows.len()), crate::ui::ButtonTone::Danger)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.skipped_open = false;
                                    this.update_menu_open = false;
                                    this.upd_filters_open = false;
                                    this.errors.open = true;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                    actions.push(self.update_picker(cx).into_any_element());
                    let progress_bar = self.checking.map(|(done, total)| {
                        let frac = if total == 0 { 0. } else { (done as f32 / total as f32).min(1.) };
                        crate::ui::progress_bar(frac, theme::accent())
                    });
                    let (shown_series, shown_unread) = {
                        let mut seen = std::collections::HashSet::new();
                        let mut unread_sum = 0usize;
                        for &di in self.filtered_drop_chapters.keys() {
                            seen.insert(self.drops[di].series);
                        }
                        for &(_, _, un) in self.day_stats.values() {
                            unread_sum += un;
                        }
                        (seen.len(), unread_sum)
                    };
                    let live_count_txt = format!(
                        "{} new • {} series",
                        crate::stats::fmt_num(shown_unread as u64),
                        crate::stats::fmt_num(shown_series as u64),
                    );
                    let extra_active = usize::from(matches!(self.updates_filter, UpdatesFilter::Started | UpdatesFilter::Bookmarked))
                        + usize::from(!exclude);
                    let narrow_tb = self.width / crate::zoom().max(0.5) < 860.;
                    let r_uf = crate::design::resolved();
                    let upd_filters_popover = self.upd_filters_open.then(|| {
                        let opt_row = |id: &'static str, lbl: &'static str, active: bool| {
                            div()
                                .id(id)
                                .w_full()
                                .px(u(10.))
                                .py(u(7.))
                                .rounded(u(r_uf.radii.btn))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(10.))
                                .text_size(u(12.5))
                                .text_color(rgb(if active { theme::accent_text() } else { theme::body() }))
                                .bg(if active { theme::wash_rgba(theme::accent()) } else { gpui::rgba(0x00000000) })
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                .child(lbl)
                                .when(active, |d| {
                                    d.child(gpui::svg().path("icons/check.svg").size(u(12.)).text_color(rgb(theme::accent_text())))
                                })
                        };
                        let menu = crate::ui::apply_overlay_rim_stateful(
                            div()
                                .id("upd-filters-menu")
                                .occlude()
                                .mt(u(6.))
                                .w(u(220.))
                                .p(u(6.))
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .rounded(u(r_uf.radii.ctrl))
                                .bg(rgb(theme::surface()))
                                .shadow_lg(),
                            &r_uf,
                        )
                        .child(div().px(u(8.)).py(u(4.)).font_family(crate::fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child("MORE FILTERS"))
                        .child(opt_row("upd-f-Started", "Started", self.updates_filter == UpdatesFilter::Started).on_click(cx.listener(|this, _, _, cx| {
                            this.updates_filter = if this.updates_filter == UpdatesFilter::Started { UpdatesFilter::All } else { UpdatesFilter::Started };
                            this.upd_filters_open = false;
                            this.upd_filters_closed = Some(Instant::now());
                            this.preserve_updates_scroll = false;
                            this.relayout = true;
                            cx.notify();
                        })))
                        .child(opt_row("upd-f-Bookmarked", "Bookmarked", self.updates_filter == UpdatesFilter::Bookmarked).on_click(cx.listener(|this, _, _, cx| {
                            this.updates_filter = if this.updates_filter == UpdatesFilter::Bookmarked { UpdatesFilter::All } else { UpdatesFilter::Bookmarked };
                            this.upd_filters_open = false;
                            this.upd_filters_closed = Some(Instant::now());
                            this.preserve_updates_scroll = false;
                            this.relayout = true;
                            cx.notify();
                        })))
                        .child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule())))
                        .child(
                            div()
                                .px(u(8.))
                                .py(u(5.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(div().text_size(u(12.5)).text_color(rgb(theme::body())).child("Hide excluded"))
                                .child(
                                    crate::ui::toggle_switch("exclude-groups", exclude, None)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.preserve_updates_scroll = true;
                                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_excluded_updates = exclude));
                                            cx.notify();
                                        })),
                                ),
                        )
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.upd_filters_open = false;
                            this.upd_filters_closed = Some(Instant::now());
                            cx.notify();
                        }));
                        div()
                            .absolute()
                            .left_0()
                            .top(u(32.))
                            .child(gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2))
                    });
                    let filters_btn_lbl = if extra_active > 0 {
                        format!("Filters · {extra_active}")
                    } else {
                        "Filters".into()
                    };
                    let filters_btn = div()
                        .relative()
                        .flex_none()
                        .child(
                            crate::ui::action_button_compact(
                                "upd-filters-btn",
                                filters_btn_lbl,
                                if self.upd_filters_open || extra_active > 0 {
                                    crate::ui::ButtonTone::AccentText
                                } else {
                                    crate::ui::ButtonTone::Secondary
                                },
                            )
                            .h(u(30.))
                            .px(u(11.))
                            .rounded(u(r_uf.radii.pill))
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .size(u(10.))
                                    .text_color(rgb(if self.upd_filters_open || extra_active > 0 { theme::accent_text() } else { theme::muted() })),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let just_closed = this.upd_filters_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(180));
                                let next = !this.upd_filters_open && !just_closed;
                                this.close_updates_popovers();
                                this.upd_filters_open = next;
                                cx.notify();
                            })),
                        )
                        .children(upd_filters_popover);
                    return div()
                        .w_full()
                        .px(u(PAD))
                        .pt(u(crate::ui::TOP_PAD))
                        .pb(u(8.))
                        .flex()
                        .flex_col()
                        .gap(u(12.))
                        .child(crate::ui::page_header_bar(
                            "Updates",
                            Some((
                                if paused {
                                    "Paused".into()
                                } else if count > 0 {
                                    format!("{} new today", crate::stats::fmt_num(count as u64)).into()
                                } else {
                                    "No new today".into()
                                },
                                if paused {
                                    crate::ui::StatusTone::Warn
                                } else if count > 0 {
                                    crate::ui::StatusTone::Accent
                                } else {
                                    crate::ui::StatusTone::Neutral
                                },
                            )),
                            Some(note.into()),
                            actions,
                        ))
                        .children(progress_bar)
                        .child(
                            div()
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
                                        .gap(u(9.))
                                        .child(self.updates_view_switch.render("updates-view", cx.listener(|this, i: &usize, _, cx| {
                                            this.updates_view_switch.pick(*i);
                                            let v = [UpdatesView::Compact, UpdatesView::Cards, UpdatesView::Grouped, UpdatesView::Panorama][*i];
                                            this.updates_view = v;
                                            this.preserve_updates_scroll = false;
                                            this.relayout = true;
                                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.updates_view = v.key().into()));
                                            cx.notify();
                                        })))
                                        .when(!narrow_tb, |d| d.child(div().w(px(1.)).h(u(18.)).flex_none().bg(rgb(theme::border()))))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(u(5.))
                                                .children([
                                                    (UpdatesFilter::All, "All"),
                                                    (UpdatesFilter::Unread, "Unread"),
                                                    (UpdatesFilter::Downloaded, "Downloaded"),
                                                ].into_iter().map(|(f, label)| {
                                                    crate::ui::filter_chip(SharedString::from(format!("upd-f-{label}")), label, self.updates_filter == f)
                                                        .h(u(30.))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.updates_filter = f;
                                                            this.preserve_updates_scroll = false;
                                                            this.relayout = true;
                                                            cx.notify();
                                                        }))
                                                }))
                                                .when(matches!(self.updates_filter, UpdatesFilter::Started | UpdatesFilter::Bookmarked), |d| {
                                                    let lbl = match self.updates_filter {
                                                        UpdatesFilter::Started => "Started",
                                                        UpdatesFilter::Bookmarked => "Bookmarked",
                                                        _ => "",
                                                    };
                                                    d.child(
                                                        crate::ui::filter_chip(SharedString::from(format!("upd-f-act-{lbl}")), lbl, true)
                                                            .h(u(30.))
                                                            .child(gpui::svg().path("icons/close.svg").flex_none().size(u(10.)).text_color(rgb(theme::accent_text())))
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.updates_filter = UpdatesFilter::All;
                                                                this.preserve_updates_scroll = false;
                                                                this.relayout = true;
                                                                cx.notify();
                                                            })),
                                                    )
                                                })
                                                .child(filters_btn),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(11.))
                                        .text_color(rgb(theme::faint()))
                                        .child(live_count_txt),
                                ),
                        )
                        .into_any_element();
                }
                let store = self.store.read(cx);
                let total_in_scope = (0..self.library_len)
                    .filter(|&i| {
                        let s = &self.series[i];
                        let eff_status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                        !self.is_hidden(s, cx) && self.category.is_none_or(|c| s.categories.contains(&c))
                            && self.group.matches_with_status(&self.group_key, s, eff_status)
                    })
                    .count();
                let total_mode = store.prefs().library_count_mode == "total";
                let filtering = self.has_effective_filters();
                let shown_count = self.shown.len();
                let new: usize = self.shown.iter().map(|&i| self.count_of(i, cx).0).sum();
                let badge_word = if self.sort == Sort::Unread || total_mode { "unread" } else { "new" };
                let count_txt = if filtering {
                    format!("{shown_count} of {total_in_scope} series")
                } else {
                    format!("{total_in_scope} series")
                };
                let note = match self.checking {
                    Some((done, total)) if self.cancel_update.load(std::sync::atomic::Ordering::Relaxed) => {
                        format!("{count_txt} • Stopping… {done}/{total}")
                    }
                    Some((done, total)) => format!("{count_txt} • Checking {done}/{total}"),
                    None => count_txt,
                };
                let search_box = {
                    let r_ac = crate::design::resolved();
                    let ac_open = !self.ac_matches.is_empty();
                    let ac_items = self.ac_matches.clone();
                    let ac_ix = self.ac_index;
                    div()
                        .relative()
                        .w(u(220.))
                        .max_w_full()
                        .child(self.search.clone())
                        .when(ac_open, |d| {
                            let menu = crate::ui::apply_overlay_rim_stateful(
                                div()
                                    .id("lib-ac-menu")
                                    .track_scroll(&self.ac_scroll)
                                    .mt(u(4.))
                                    .w(u(260.))
                                    .max_h(u(220.))
                                    .overflow_y_scroll()
                                    .p(u(4.))
                                    .pr(u(4. + crate::ui::dynamic_scroll_gutter(f32::from(self.ac_scroll.max_offset().y))))
                                    .rounded(u(r_ac.radii.ctrl))
                                    .bg(rgb(theme::surface()))
                                    .shadow_lg()
                                    .occlude(),
                                &r_ac,
                            )
                            .children(ac_items.into_iter().enumerate().map(|(ci, cand)| {
                                let active = ci == ac_ix;
                                let c_apply = cand.clone();
                                div()
                                    .id(("lib-ac-item", ci))
                                    .px(u(8.))
                                    .py(u(5.))
                                    .rounded(u(r_ac.radii.btn))
                                    .text_size(u(12.))
                                    .font_family(crate::fonts::mono())
                                    .cursor_pointer()
                                    .when(active, |d| d.bg(theme::wash_rgba(theme::accent())).text_color(rgb(theme::accent_text())))
                                    .when(!active, |d| d.text_color(rgb(theme::body())))
                                    .hover(|d| d.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                    .truncate()
                                    .child(cand)
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        let next = c_apply.clone();
                                        this.ac_matches.clear();
                                        this.ac_index = 0;
                                        this.search.update(cx, |i, cx| {
                                            i.clear_on_escape = true;
                                            i.set_text(next, cx);
                                            i.focus(window, cx);
                                        });
                                        cx.notify();
                                    }))
                            }))
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.ac_matches.clear();
                                this.ac_index = 0;
                                this.search.update(cx, |i, _| i.clear_on_escape = true);
                                cx.notify();
                            }));
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(u(34.))
                                    .child(
                                        gpui::deferred(
                                            gpui::anchored()
                                                .anchor(gpui::Anchor::TopLeft)
                                                .snap_to_window_with_margin(u(8.))
                                                .child(
                                                    div()
                                                        .relative()
                                                        .child(menu)
                                                        .child(crate::scrollbar("lib-ac-bar", self.ac_scroll.clone())),
                                                ),
                                        )
                                        .with_priority(2),
                                    ),
                            )
                        })
                        .into_any_element()
                };
                let mut actions = vec![search_box];
                if !self.shown.is_empty() {
                    actions.push(
                        crate::ui::action_button("lib-random", "Random", crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.open_random(cx)))
                            .into_any_element(),
                    );
                }
                if self.library_len > 0 && !self.bulk_mode {
                    actions.push(
                        crate::ui::action_button("lib-select", "Select", crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.bulk_mode = true;
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                if let Some(sk) = self.skipped_note(cx) {
                    actions.push(sk);
                }
                if !self.error_rows.is_empty() {
                    actions.push(
                        crate::ui::action_button("lib-errors", format!("Errors · {}", self.error_rows.len()), crate::ui::ButtonTone::Danger)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_updates_popovers();
                                this.errors.open = true;
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                actions.push(self.refresh_button("lib-refresh", cx).into_any_element());
                let lib_progress = self.checking.map(|(done, total)| {
                    let frac = if total == 0 { 0. } else { (done as f32 / total as f32).min(1.) };
                    crate::ui::progress_bar(frac, theme::accent())
                });
                div()
                    .w_full()
                    .px(u(PAD))
                    .pt(u(crate::ui::TOP_PAD))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(crate::ui::page_header_bar(
                        "Library",
                        (new > 0).then(|| (format!("{new} {badge_word}").into(), crate::ui::StatusTone::Accent)),
                        Some(note.into()),
                        actions,
                    ))
                    .children(lib_progress)
                    .into_any_element()
            }
            Some(Item::Shelf) => self.shelf(cx),
            Some(Item::Controls) => self.controls(cx),
            Some(Item::NoMatch) => {
                let (title, body, cta): (&str, &str, Option<AnyElement>) = if self.updates_page {
                    if self.updates_filter == UpdatesFilter::All {
                        (
                            "No new chapters yet",
                            "Series you add to your library show up here when they update.",
                            Some(
                                crate::ui::action_button("upd-empty-browse", "Browse", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GoBrowse)))
                                    .into_any_element(),
                            ),
                        )
                    } else if self.updates_total_available > self.updates.len() {
                        (
                            "No matches in loaded updates",
                            "Load older updates below to check earlier days.",
                            Some(
                                crate::ui::action_button("upd-empty-all", "All updates", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.updates_filter = UpdatesFilter::All;
                                        this.preserve_updates_scroll = false;
                                        this.relayout = true;
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            ),
                        )
                    } else {
                        (
                            "No matching updates",
                            "No updates match this filter.",
                            Some(
                                crate::ui::action_button("upd-empty-all", "All updates", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.updates_filter = UpdatesFilter::All;
                                        this.preserve_updates_scroll = false;
                                        this.relayout = true;
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            ),
                        )
                    }
                } else if self.filter.state(Filter::Orphaned) != 0 && !self.registry.read(cx).ready {
                    ("Loading extensions…", "Checking installed sources before filtering.", None)
                } else {
                    (
                        "Nothing matches",
                        "Nothing in your library matches the active search or filters.",
                        Some(
                            crate::ui::action_button("lib-empty-reset", "Reset filters", crate::ui::ButtonTone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| this.reset_filters(cx)))
                                .into_any_element(),
                        ),
                    )
                };
                div()
                    .px(u(PAD))
                    .child(crate::ui::empty_state("icons/search.svg", title, body, cta))
                    .into_any_element()
            }
            Some(Item::Line(row)) => self.line(row, cx),
            Some(Item::Empty) => {
                let browse_btn = crate::ui::action_button("go-browse", "Browse", crate::ui::ButtonTone::Primary)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GoBrowse)));
                div()
                    .px(u(PAD))
                    .child(crate::ui::empty_state(
                        "icons/icon-folder.svg",
                        "Nothing in your library yet",
                        "Open a series in Browse and add it to your library.",
                        Some(browse_btn.into_any_element()),
                    ))
                    .into_any_element()
            }
            Some(Item::Row(row)) => {
                let start = row * self.cols;
                let end = (start + self.cols).min(self.shown.len());
                let eased = self.flip_anim.as_ref().map(|(since, _)| {
                    gpui::ease_out_quint()((since.elapsed().as_secs_f32() / crate::PANEL_SLIDE.as_secs_f32()).min(1.))
                });
                let cards: Vec<AnyElement> = (start..end)
                    .enumerate()
                    .map(|(col_ix, i)| {
                        let si = self.shown[i];
                        let el = self.card(si, cx);
                        if let (Some(eased), Some((_, map))) = (eased, &self.flip_anim) {
                            let s = &self.series[si];
                            let key = (s.source.clone(), s.url().to_string());
                            if let Some(&(dx, dy)) = map.get(&key) {
                                let rem = 1. - eased;
                                return div()
                                    .relative()
                                    .left(u(dx * rem))
                                    .top(u(dy * rem))
                                    .child(el)
                                    .into_any_element();
                            }
                        }
                        let _ = col_ix;
                        el
                    })
                    .collect();
                let pt = (22. * crate::design::resolved().density_pad_scale).round();
                let gap_px = self.cards.gap_px();
                div().h(self.tall).flex().gap(u(gap_px)).px(u(PAD)).pt(u(pt)).children(cards).into_any_element()
            }
            Some(Item::Day(i)) => {
                let d = &self.drops[i];
                let (series_n, total_n, unread_n) = self.day_stats.get(&d.day).copied().unwrap_or((1, d.chapters.len(), d.chapters.len()));
                self.updates_day_header(d.at, series_n, total_n, unread_n, false)
            }
            Some(Item::Drops(indices)) => {
                let w = self.drop_w;
                let pano = self.updates_view == UpdatesView::Panorama;
                let row_h = if pano { 154. } else { 118. };
                let cards: Vec<AnyElement> = indices
                    .into_iter()
                    .map(|i| {
                        let card = if pano { self.panorama_drop_card(i, w, cx) } else { self.drop_card(i, cx) };
                        div().w(u(w)).h(u(row_h)).flex_none().child(card).into_any_element()
                    })
                    .collect();
                div().w_full().px(u(PAD)).pb(u(12.)).flex().gap(u(12.)).children(cards).into_any_element()
            }
            Some(Item::UpdateRow(u_ix)) => self.update_row(u_ix, cx),
            Some(Item::GroupedDrop(di)) => self.grouped_drop_row(di, cx),
            Some(Item::GroupedSubRow(gi, ci)) => self.grouped_sub_row(gi, ci, cx),
            Some(Item::LoadMoreUpdates(rem)) => div()
                .w_full()
                .px(u(PAD))
                .py(u(18.))
                .flex()
                .justify_center()
                .child({
                    let rem_lbl = if self.updates_filter == UpdatesFilter::All {
                        format!("Load older updates ({rem} older)")
                    } else {
                        format!("Load older updates ({rem} earlier chapters)")
                    };
                    crate::ui::action_button("upd-load-more", rem_lbl, crate::ui::ButtonTone::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates_limit = this.updates.len().max(this.updates_limit).saturating_add(UPDATES);
                            this.preserve_updates_scroll = true;
                            this.built_data = None;
                            cx.notify();
                        }))
                })
                .into_any_element(),
            None => div().into_any_element(),
        }
    }


    fn category_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let (all_count, ref counts, ref smart_counts) = self.tab_counts;
        let hide_counts = self.store.read(cx).prefs().library_options.hide_cat_counts;
        let all_on = self.category.is_none() && self.dynamic_cat.is_none();
        let all_chip = crate::ui::scope_tab_underline("cat-tab-all", None, "All", (!hide_counts).then_some(all_count), all_on)
            .on_click(cx.listener(|this, _, _, cx| {
                this.category = None;
                this.dynamic_cat = None;
                this.held = None;
                this.shelf_dirty = true;
                this.built_view = None;
                this.relayout = true;
                this.list.scroll_to(ListOffset::default());
                cx.notify();
            }));
        let show_empty = self.store.read(cx).prefs().show_empty_categories;
        let filtering = !self.query.is_empty()
            || self.filter.active().next().is_some()
            || !self.tracker_statuses.is_empty()
            || self.dynamic_cat.is_some()
            || self.show_dupes;
        let tabs = self.shelves.iter().enumerate().filter_map(|(i, c)| {
            let id = c.id;
            let on = self.category == Some(id) && self.dynamic_cat.is_none();
            let n = counts.get(&id).copied().unwrap_or(0);
            if filtering && !show_empty && n == 0 && !on {
                return None;
            }
            Some(crate::ui::scope_tab_underline(SharedString::from(format!("cat-tab-{i}")), None, c.name.clone(), (!hide_counts).then_some(n), on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.category = Some(id);
                    this.dynamic_cat = None;
                    this.held = None;
                    this.shelf_dirty = true;
                    this.built_view = None;
                    this.relayout = true;
                    this.list.scroll_to(ListOffset::default());
                    cx.notify();
                })))
        });
        let smart_cats = self.store.read(cx).prefs().library_options.dynamic_categories.clone();
        let smart_tabs: Vec<AnyElement> = smart_cats
            .into_iter()
            .enumerate()
            .filter_map(|(i, dc)| {
                let on = self.dynamic_cat == Some(dc.id);
                let n = smart_counts.get(i).copied().unwrap_or(0);
                if filtering && !show_empty && n == 0 && !on {
                    return None;
                }
                let dc_id = dc.id;
                Some(
                    crate::ui::scope_tab_underline(
                        SharedString::from(format!("smart-tab-{i}")),
                        Some("icons/sparkle.svg"),
                        dc.name,
                        (!hide_counts).then_some(n),
                        on,
                    )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.category = None;
                            this.dynamic_cat = if on { None } else { Some(dc_id) };
                            this.held = None;
                            this.shelf_dirty = true;
                            this.built_view = None;
                            this.relayout = true;
                            this.list.scroll_to(ListOffset::default());
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect();
        let has_hidden = !self.store.read(cx).prefs().hidden_categories.is_empty();
        let show_cat_arrow = self.cat_scroll.max_offset().x > px(4.);
        let show_cat_prev = show_cat_arrow && self.cat_scroll.offset().x < px(-4.);
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("cat-tabs")
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(u(2.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.cat_scroll)
                    .when(show_cat_prev, |d| d.pl(u(40.)))
                    .when(show_cat_arrow, |d| d.pr(u(44.)))
                    .child(all_chip)
                    .children(tabs)
                    .children(smart_tabs)
                    .child(
                        div()
                            .id("cat-smart-add")
                            .flex_none()
                            .h(u(34.))
                            .px(u(9.))
                            .pb(u(2.))
                            .flex()
                            .items_center()
                            .text_size(u(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::accent_text()))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(theme::text())))
                            .child("+ Smart")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.smart_err.clear();
                                this.smart_edit_id = None;
                                this.smart_name.update(cx, |i, cx| i.clear(cx));
                                this.smart_query.update(cx, |i, cx| i.clear(cx));
                                this.smart_open = true;
                                this.smart_name.update(cx, |i, cx| i.focus(window, cx));
                                cx.notify();
                            })),
                    )
                    .when(has_hidden, |d| {
                        d.child(
                            div()
                                .id("cat-hidden-toggle")
                                .flex_none()
                                .h(u(34.))
                                .px(u(9.))
                                .pb(u(2.))
                                .flex()
                                .items_center()
                                .text_size(u(12.))
                                .text_color(rgb(if self.show_hidden_cats { theme::accent_text() } else { theme::muted() }))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(theme::text())))
                                .child(if self.show_hidden_cats { "Hide hidden" } else { "Show hidden" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_hidden_cats(Some(window), cx);
                                })),
                        )
                    }),
            )
            .when(show_cat_prev, |d| {
                d.child(
                    div()
                        .id("cat-tabs-prev")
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
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Scroll categories left".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let cur = f32::from(this.cat_scroll.offset().x);
                            let next = (cur + 220.).min(0.);
                            this.cat_scroll.set_offset(point(px(next), px(0.)));
                            cx.notify();
                        })),
                )
            })
            .when(show_cat_arrow, |d| {
                d.child(
                    div()
                        .id("cat-tabs-next")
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
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Scroll categories".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let cur = f32::from(this.cat_scroll.offset().x);
                            let max_x = f32::from(this.cat_scroll.max_offset().x);
                            let next = (cur - 220.).max(-max_x);
                            this.cat_scroll.set_offset(point(px(next), px(0.)));
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let use_dial = crate::design::resolved().overrides.use_dial_picker;
        let has_hidden = !self.store.read(cx).prefs().hidden_categories.is_empty();
        let has_smart = !self.store.read(cx).prefs().library_options.dynamic_categories.is_empty();
        let show_tabs = self.group == Group::Categories && (!self.shelves.is_empty() || has_smart || has_hidden) && !use_dial;
        let row1_left: AnyElement = if show_tabs {
            self.category_tabs(cx)
        } else if self.group != Group::Categories {
            div().h(u(34.)).flex().items_center().child(Self::section_title(match self.group {
                Group::Sources => "BY SOURCE",
                Group::Status => "BY STATUS",
                Group::Ungrouped => "UNGROUPED",
                Group::Categories => "CATEGORIES",
            })).into_any_element()
        } else if self.shelves.is_empty() {
            div().h(u(34.)).flex().items_center().child(Self::section_title("EVERYTHING")).into_any_element()
        } else {
            if let Some((labels, at)) = self.dial_labels.take() {
                self.dial.update(cx, |d, _| d.set(labels, at));
            }
            let hidden_btn = has_hidden.then(|| {
                crate::ui::filter_chip("cat-hidden-dial", if self.show_hidden_cats { "Hidden: shown" } else { "Hidden" }, self.show_hidden_cats)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_hidden_cats(Some(window), cx)))
            });
            div().pb(u(6.)).flex().items_center().gap(u(8.)).child(self.dial.clone()).children(hidden_btn).into_any_element()
        };
        let quick = [Filter::All, Filter::New, Filter::Done].map(|f| {
            let state = self.filter.state(f);
            let id = SharedString::from(format!("qf-{}", f.key()));
            let chip = if f == Filter::All {
                crate::ui::filter_chip(id, f.label(), state != 0)
            } else {
                crate::ui::filter_chip_tristate(id, f.label(), state)
            };
            chip.on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
        });
        let (reg_ready, orphaned_count) = {
            let reg = self.registry.read(cx);
            (
                reg.ready,
                self.series[..self.library_len].iter().filter(|s| reg.orphaned(&s.source)).count(),
            )
        };
        let orphan_chip = (orphaned_count > 0 || self.filter.state(Filter::Orphaned) != 0).then(|| {
            let state = self.filter.state(Filter::Orphaned);
            let lbl = if reg_ready { format!("Orphaned · {orphaned_count}") } else { "Orphaned".into() };
            crate::ui::filter_chip_tristate("qf-orphaned", lbl, state)
                .on_click(cx.listener(|this, _, _, cx| this.set_filter(Filter::Orphaned, cx)))
        });
        let preset_count = self.store.read(cx).prefs().library_options.presets.len();
        let presets_label = if preset_count > 0 { format!("Presets · {preset_count}") } else { "Presets".into() };
        let dupe_groups = self.dupe_group_count;
        let dupe_entries = self.dupe_count;
        let dupe_chip = (dupe_groups > 0 || self.show_dupes).then(|| {
            crate::ui::filter_chip("qf-dupes", format!("Duplicates · {dupe_groups}"), self.show_dupes)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_dupes = !this.show_dupes;
                    this.held = None;
                    this.relayout = true;
                    cx.notify();
                }))
        });
        let r_t = crate::design::resolved();
        let tools_popover = self.tools_open.then(|| {
            let row_item = |id: &'static str, lbl: &'static str| {
                div()
                    .id(id)
                    .px(u(10.))
                    .py(u(7.))
                    .rounded(u(r_t.radii.btn))
                    .text_size(u(12.5))
                    .text_color(rgb(theme::body()))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                    .child(lbl)
            };
            let menu = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("lib-tools-menu")
                    .occlude()
                    .mt(u(6.))
                    .w(u(168.))
                    .p(u(5.))
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .rounded(u(r_t.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_t,
            )
            .child(row_item("tools-upcoming", "Upcoming").on_click(cx.listener(|this, _, _, cx| {
                this.tools_open = false;
                this.open_calendar(cx);
            })))
            .child(row_item("tools-batch", "Batch add").on_click(cx.listener(|this, _, window, cx| {
                this.tools_open = false;
                this.open_batch_add(window, cx);
            })))
            .child(row_item("tools-migrate", "Migrate").on_click(cx.listener(|this, _, _, cx| {
                this.tools_open = false;
                this.panels.migration = true;
                cx.notify();
            })))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tools_open = false;
                this.tools_closed = Some(Instant::now());
                cx.notify();
            }));
            div()
                .absolute()
                .right_0()
                .top(u(crate::ui::CHIP_H + 4.))
                .child(gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2))
        });
        let active_summary_chips: Vec<AnyElement> = {
            let mut chips = Vec::new();
            for (f, st) in self.filter.active() {
                if matches!(f, Filter::All | Filter::New | Filter::Done | Filter::Orphaned) {
                    continue;
                }
                let prefix = if !st { "Not " } else { "" };
                chips.push(
                    crate::ui::filter_chip_compact(
                        SharedString::from(format!("act-flt-{}", f.key())),
                        format!("{prefix}{}", f.label()),
                        true,
                    )
                    .child(gpui::svg().path("icons/close.svg").flex_none().size(u(10.)).text_color(rgb(theme::accent_text())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter.clear_one(f);
                        this.held = None;
                        this.save_view(cx);
                    }))
                    .into_any_element(),
                );
            }
            for &bucket in &self.tracker_statuses {
                let lbl = match bucket {
                    1 => "Reading",
                    2 => "Completed",
                    3 => "On hold",
                    4 => "Dropped",
                    5 => "Plan to read",
                    _ => continue,
                };
                chips.push(
                    crate::ui::filter_chip_compact(
                        SharedString::from(format!("act-trk-{bucket}")),
                        format!("Tracker: {lbl}"),
                        true,
                    )
                    .child(gpui::svg().path("icons/close.svg").flex_none().size(u(10.)).text_color(rgb(theme::accent_text())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tracker_statuses.retain(|x| *x != bucket);
                        this.held = None;
                        this.save_view(cx);
                    }))
                    .into_any_element(),
                );
            }
            chips
        };
        let show_row2_div = self.width / crate::zoom() >= 860.;
        let v_div = || div().flex_none().w(px(1.)).h(u(18.)).mx(u(2.)).bg(rgb(theme::line()));
        let group_choices = self.group_choices_row(cx);
        let sort_joined = div()
            .flex_none()
            .flex()
            .items_center()
            .h(u(crate::ui::CHIP_H))
            .rounded(u(r_t.radii.btn))
            .bg(rgb(theme::surface()))
            .when(r_t.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_t))
            })
            .child(self.sort_menu(cx))
            .child(div().flex_none().w(px(1.)).h(u(16.)).bg(rgb(theme::line())))
            .child(self.direction_button(cx));
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(14.))
            .when(self.display == Display::List, |d| d.pb(u(12.)))
            .flex()
            .flex_col()
            .gap(u(10.))
            // Row 1 (Lab v2 A+3-R): Clean bottom-underline category tabs left | Presets ▾, Update shelf, Tools ▾ right.
            .child(
                div()
                    .w_full()
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(u(8.))
                    .child(div().flex_1().min_w(u(200.)).child(row1_left))
                    .child(
                        div()
                            .flex_none()
                            .pb(u(6.))
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                crate::ui::action_button_compact("lib-presets-btn", presets_label, crate::ui::ButtonTone::Secondary)
                                    .h(u(crate::ui::CHIP_H))
                                    .child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(theme::muted())))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.preset_err.clear();
                                        this.presets_open = true;
                                        this.preset_name.update(cx, |i, cx| i.focus(window, cx));
                                        cx.notify();
                                    })),
                            )
                            .when(self.category.is_some(), |d| {
                                d.child(
                                    crate::ui::action_button_compact("update-shelf", "Update shelf", crate::ui::ButtonTone::Secondary)
                                        .h(u(crate::ui::CHIP_H))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(cat) = this.category {
                                                this.update_category(cat, cx);
                                            }
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(
                                        crate::ui::action_button_compact(
                                            "lib-tools-btn",
                                            "Tools",
                                            if self.tools_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                                        )
                                        .h(u(crate::ui::CHIP_H))
                                        .child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(if self.tools_open { theme::accent_text() } else { theme::muted() })))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let just_closed = this.tools_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                                            this.tools_open = !this.tools_open && !just_closed;
                                            this.group_open = false;
                                            this.sort_open = false;
                                            this.display_open = false;
                                            this.filter_open = false;
                                            cx.notify();
                                        })),
                                    )
                                    .children(tools_popover),
                            ),
                    ),
            )
            // Row 2 (Lab v2 A+3-R): Group: Categories ▾ | All · New · Caught up · Duplicates · 42 | [Filters ▾]   [Sort ▾ | ↓] [Standard ▾]
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(self.group_menu(cx))
                            .when(show_row2_div, |d| d.child(v_div()))
                            .children(quick)
                            .children(orphan_chip)
                            .children(dupe_chip)
                            .when(show_row2_div, |d| d.child(v_div()))
                            .child(self.filter_menu(cx))
                            .children(active_summary_chips)
                            .when(self.has_active_filters(), |d| {
                                d.child(crate::ui::action_button_compact("lib-reset-filters", "Reset", crate::ui::ButtonTone::Ghost).h(u(crate::ui::CHIP_H)).on_click(cx.listener(|this, _, _, cx| {
                                    this.reset_filters(cx);
                                })))
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(sort_joined)
                            .child(self.display_menu(cx)),
                    ),
            )
            .children(group_choices)
            .when(self.show_dupes && dupe_groups > 0, |d| {
                let r_dup = crate::design::resolved();
                d.child(
                    crate::ui::apply_surface_rim(
                        div()
                            .w_full()
                            .px(u(12.))
                            .py(u(8.))
                            .rounded(u(r_dup.radii.card))
                            .bg(rgb(theme::surface())),
                        &r_dup,
                        r_dup.radii.card,
                    )
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(10.))
                        .child(
                            div()
                                .text_size(u(12.5))
                                .text_color(rgb(theme::body()))
                                .child(format!("{dupe_groups} duplicate title groups across {dupe_entries} library entries.")),
                        )
                        .child(
                            crate::ui::action_button_compact("dupes-compare-btn", "Compare & merge", crate::ui::ButtonTone::Primary)
                                .ml_auto()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dupes_open = true;
                                    this.dupes_note.clear();
                                    this.invalidate_downloads();
                                    cx.notify();
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn filter_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.filter_open;
        let tracker_statuses = self.tracker_statuses.clone();
        let count = self.filter.active().count() + tracker_statuses.len();
        let filter_or = self.filter_or;
        let extra_on = count > 0 || filter_or;
        let label = match (count > 0, filter_or) {
            (true, true) => format!("Filters (OR) · {count}"),
            (true, false) => format!("Filters · {count}"),
            (false, true) => "Filters (OR)".into(),
            (false, false) => "Filters".into(),
        };
        let r_d = crate::design::resolved();
        let button = div()
            .id("lib-filter-btn")
            .h(u(crate::ui::CHIP_H))
            .px(u(10.))
            .rounded(u(r_d.radii.btn))
            .bg(if extra_on { theme::wash_rgba(theme::accent()) } else { theme::with_alpha(theme::surface(), 0xFF) })
            .when(extra_on && r_d.allows_colored_outer_ring, |d| {
                d.border_1().border_color(theme::with_alpha(
                    theme::accent(),
                    (r_d.max_accent_border_alpha * 255.).round() as u8,
                ))
            })
            .when(!extra_on && r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_d))
            })
            .flex()
            .items_center()
            .gap(u(5.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .text_size(u(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(if extra_on { theme::accent_text() } else { theme::body() }))
            .child(label)
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(11.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.filter_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.filter_open = !this.filter_open && !just_closed;
                this.sort_open = false;
                this.display_open = false;
                this.group_open = false;
                this.tools_open = false;
                cx.notify();
            }));
        let current = self.filter;
        let r_fm = crate::design::resolved();
        let mf_rad = r_fm.radii.btn;
        let items = Filter::ALL.map(|f| {
            let state = current.state(f);
            let solid_inc = r_fm.drawer_genre_include_solid && state > 0;
            let fg = if solid_inc {
                theme::on(theme::accent())
            } else if state > 0 {
                theme::accent_text()
            } else if state < 0 {
                theme::danger_text()
            } else {
                theme::body()
            };
            let bg = if solid_inc {
                theme::accent()
            } else if state > 0 {
                theme::wash()
            } else if state < 0 {
                theme::danger_wash()
            } else {
                theme::hover()
            };
            let icon = if state > 0 && f != Filter::All {
                Some("icons/check.svg")
            } else if state < 0 {
                Some("icons/close.svg")
            } else {
                None
            };
            div()
                .id(SharedString::from(format!("mf-{}", f.key())))
                .px(u(12.))
                .py(u(7.))
                .rounded(u(mf_rad))
                .flex()
                .items_center()
                .gap(u(6.))
                .text_size(u(13.))
                .cursor_pointer()
                .text_color(rgb(fg))
                .when(state != 0, |d| d.bg(rgb(bg)).font_weight(FontWeight::MEDIUM))
                .hover(move |d| d.bg(rgb(if state != 0 { crate::ui::hover_solid(bg, fg) } else { theme::hover() })).text_color(rgb(if state != 0 { fg } else { theme::text() })))
                .when_some(icon, |d, path| {
                    d.child(gpui::svg().path(path).flex_none().size(u(11.)).text_color(rgb(fg)))
                })
                .child(div().min_w_0().truncate().child(f.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
        });
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("lib-filter-menu")
                .relative()
                .mt(u(6.))
                .w(u(236.))
                .max_h(u(465.))
                .rounded(u(r_fm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_fm,
        )
            .child(
                div()
                    .id("lib-filter-scroll")
                    .max_h(u(465.))
                    .overflow_y_scroll()
                    .track_scroll(&self.filter_scroll)
                    .p(u(6.))
                    .pr(u(6. + crate::ui::dynamic_scroll_gutter(f32::from(self.filter_scroll.max_offset().y))))
            .child(
                div()
                    .px(u(6.))
                    .pb(u(6.))
                    .mb(u(4.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(6.))
                    .child(
                        div()
                            .flex()
                            .gap(u(4.))
                            .child(crate::ui::filter_chip_compact("flt-and", "AND", !filter_or).on_click(cx.listener(|this, _, _, cx| {
                                this.filter_or = false;
                                this.held = None;
                                this.save_view(cx);
                            })))
                            .child(crate::ui::filter_chip_compact("flt-or", "OR", filter_or).on_click(cx.listener(|this, _, _, cx| {
                                this.filter_or = true;
                                this.held = None;
                                this.save_view(cx);
                            }))),
                    )
                    .child(
                        div()
                            .id("flt-reset")
                            .px(u(6.))
                            .py(u(3.))
                            .rounded(u(r_fm.radii.btn))
                            .text_size(u(11.))
                            .text_color(rgb(theme::accent_text()))
                            .cursor_pointer()
                            .hover(|d| d.bg(rgb(theme::hover())))
                            .child("Reset")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reset_filters(cx);
                            })),
                    ),
            )
            .child(div().px(u(10.)).py(u(5.)).text_size(u(11.)).text_color(rgb(theme::muted())).child("Click: Include > Exclude > Off"))
            .children(items)
            .child(
                div()
                    .mt(u(6.))
                    .pt(u(6.))
                    .px(u(6.))
                    .border_t_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .gap(u(5.))
                    .child(div().px(u(4.)).text_size(u(10.5)).font_family(crate::fonts::mono()).text_color(rgb(theme::faint())).child("TRACKER STATUS"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(4.))
                            .children([
                                (1i64, "Reading"),
                                (5, "Plan to read"),
                                (2, "Completed"),
                                (3, "On hold"),
                                (4, "Dropped"),
                            ].into_iter().map(|(bucket, lbl)| {
                                let on = tracker_statuses.contains(&bucket);
                                crate::ui::filter_chip_compact(SharedString::from(format!("tr-st-{bucket}")), lbl, on)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(pos) = this.tracker_statuses.iter().position(|x| *x == bucket) {
                                            this.tracker_statuses.remove(pos);
                                        } else {
                                            this.tracker_statuses.push(bucket);
                                            this.tracker_statuses.sort();
                                        }
                                        this.held = None;
                                        this.save_view(cx);
                                    }))
                            })),
                    ),
            ),
            )
            .child(crate::scrollbar("lib-filter-bar", self.filter_scroll.clone()))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.filter_open = false;
                this.filter_closed = Some(Instant::now());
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

    fn direction_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sort-direction")
            .h_full()
            .px(u(9.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .text_size(u(12.))
            .text_color(rgb(theme::muted()))
            .child(self.sort.directions()[usize::from(self.reversed)])
            .on_click(cx.listener(|this, _, _, cx| {
                if this.sort == Sort::Random {
                    this.shuffle = now_ms();
                    this.built_view = None;
                }
                this.reversed = !this.reversed;
                this.relayout = true;
                this.save_view(cx);
            }))
    }

    fn sort_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.sort_open;
        let r = crate::design::resolved();
        let button = div()
            .id("sort")
            .h_full()
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(div().min_w_0().truncate().text_size(u(12.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(self.sort.label()))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(11.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.sort_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.sort_open = !this.sort_open && !just_closed;
                this.display_open = false;
                this.filter_open = false;
                this.group_open = false;
                this.tools_open = false;
                cx.notify();
            }));
        let current = self.sort;
        let items = Sort::ALL.map(|sort| {
            let on = sort == current;
            div()
                .id(sort.label())
                .px(u(12.))
                .py(u(7.))
                .rounded(u(r.radii.btn))
                .text_size(u(13.))
                .cursor_pointer()
                .text_color(rgb(if on { theme::accent_text() } else { theme::body() }))
                .when(on, |d| d.bg(rgb(theme::hover())))
                .hover(|d| d.bg(rgb(theme::hover())).text_color(rgb(if on { theme::accent_text() } else { theme::text() })))
                .child(sort.label())
                .on_click(cx.listener(move |this, _, _, cx| this.set_sort(sort, cx)))
        });
        let r_sm = crate::design::resolved();
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("sort-menu")
                .mt(u(6.))
                .w(u(156.))
                .p(u(5.))
                .rounded(u(r_sm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_sm,
        )
            .children(items)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.sort_open = false;
                this.sort_closed = Some(Instant::now());
                cx.notify();
            }));
        div()
            .flex_none()
            .relative()
            .child(button)
            .when(open, |d| {
                let panel = gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(panel);
                d.child(div().absolute().right_0().top(u(crate::ui::CHIP_H + 4.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

    fn display_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.display_open;
        let r_db = crate::design::resolved();
        let button = div()
            .id("display-btn")
            .h(u(crate::ui::CHIP_H))
            .px(u(10.))
            .rounded(u(r_db.radii.btn))
            .bg(rgb(theme::surface()))
            .when(r_db.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_db))
            })
            .flex()
            .items_center()
            .gap(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(gpui::svg().path("icons/layout.svg").size(u(13.)).text_color(rgb(theme::muted())))
            .child(div().text_size(u(12.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(self.display.label()))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(11.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.display_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.display_open = !this.display_open && !just_closed;
                this.sort_open = false;
                this.filter_open = false;
                this.group_open = false;
                this.tools_open = false;
                cx.notify();
            }));
        let current = self.display;
        let size_now = self.card_size;
        let tab = self.display_tab;
        let changed = self.display_changed_count(cx);
        let auto_cols = self.auto_col_count();
        let (
            unread_badge,
            dl_badge,
            src_badge,
            lang_badge,
            status_badge,
            total_mode,
            scan_mode,
            glow_on,
            glow_accent,
            empty_cats,
            hide_cr_shelf,
            hide_cat_counts,
            separate,
        ) = {
            let p = self.store.read(cx).prefs();
            (
                !p.hide_unread_badge,
                p.download_badge,
                p.show_source_badge,
                p.show_lang_badge,
                p.show_status_badge,
                p.library_count_mode == "total",
                p.scanlator_display.clone(),
                !p.card_glow_off,
                p.card_glow_source == "accent",
                p.show_empty_categories,
                p.library_options.hide_cr_shelf,
                p.library_options.hide_cat_counts,
                p.library_options.separate_views,
            )
        };
        let is_list = current == Display::List;
        let is_cover = current == Display::Cover;
        let is_pano = current == Display::Panorama;
        let r_dm = crate::design::resolved();
        let seg_wrap = |items: Vec<AnyElement>| {
            div()
                .flex()
                .items_center()
                .p(u(2.))
                .rounded(u(r_dm.radii.btn))
                .bg(rgb(theme::panel_bg()))
                .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(rgb(theme::line()))
                })
                .gap(u(1.))
                .children(items)
        };
        let seg_item = |id: SharedString, lbl: &'static str, on: bool| {
            div()
                .id(id)
                .h(u(22.))
                .px(u(8.))
                .rounded(u((r_dm.radii.btn - 1.).max(2.)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(u(11.))
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(rgb(theme::accent()))
                        .text_color(rgb(theme::on(theme::accent())))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!on, |d| {
                    d.text_color(rgb(theme::muted()))
                        .hover(|s| s.text_color(rgb(theme::text())))
                })
                .child(lbl)
        };
        let opt_row = |label: &'static str, dimmed: bool, ctrl: AnyElement| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(8.))
                .when(dimmed, |d| d.opacity(0.42))
                .child(div().text_size(u(12.)).text_color(rgb(theme::body())).child(label))
                .child(ctrl)
        };
        type ClickCb = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
        let switch_row = |id: &'static str, label: &'static str, on: bool, extra: Option<AnyElement>, on_click: ClickCb| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(8.))
                .child(div().flex_1().min_w_0().truncate().text_size(u(12.)).text_color(rgb(theme::text())).child(label))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .children(extra)
                        .child(crate::ui::toggle_switch(id, on, None).h(u(24.)).px(u(2.)).on_click(on_click)),
                )
        };
        let body: AnyElement = match tab {
            0 => {
                // Layout tab
                let col_now = self.cards.columns.min(10);
                let col_lbl = if col_now == 0 {
                    format!("Auto ({auto_cols})")
                } else {
                    format!("{col_now} / row")
                };
                let eff_lines = match self.cards.title_lines { 1 => 1u8, 3 => 3u8, _ => 2u8 };
                let eff_aspect = match self.cards.aspect.as_str() { "3:4" => "3:4", "1:1" => "1:1", _ => "2:3" };
                let eff_gap = match self.cards.gap.as_str() { "tight" => "tight", "airy" => "airy", _ => "normal" };
                let eff_style = match self.cards.card_style.as_str() {
                    "flat" => "flat",
                    "scrim" => "scrim",
                    "framed" => "framed",
                    _ => {
                        let r_cs = crate::design::resolved();
                        let (framed, _, scrim) = cards::effective_card_style(&self.cards, &r_cs);
                        if scrim { "scrim" } else if framed { "framed" } else { "flat" }
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .child(div().font_family(crate::fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child("LAYOUT"))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .gap(u(5.))
                                    .children(Display::ALL.map(|d| {
                                        let on = d == current;
                                        div()
                                            .id(SharedString::from(format!("disp-{}", d.key())))
                                            .flex_1()
                                            .py(u(7.))
                                            .px(u(2.))
                                            .rounded(u(r_dm.radii.btn))
                                            .bg(if on { theme::wash_rgba(theme::accent()) } else { theme::with_alpha(theme::panel_bg(), 0xFF) })
                                            .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                                b.border_1().border_color(if on { theme::with_alpha(theme::accent(), 0xCC) } else { theme::with_alpha(theme::text(), 0x1A) })
                                            })
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(u(4.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::hover())))
                                            .child(Self::display_layout_icon(d, if on { theme::accent_text() } else { theme::muted() }))
                                            .child(
                                                div()
                                                    .text_size(u(10.))
                                                    .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                                    .text_color(rgb(if on { theme::text() } else { theme::muted() }))
                                                    .child(d.short_label()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| this.set_display(d, cx)))
                                    })),
                            ),
                    )
                    .child(opt_row(
                        "Card size",
                        is_list,
                        seg_wrap(
                            [(CardSize::Small, "S"), (CardSize::Normal, "M"), (CardSize::Large, "L")]
                                .into_iter()
                                .map(|(sz, lbl)| {
                                    seg_item(SharedString::from(format!("cs-{}", sz.key())), lbl, sz == size_now)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.display != Display::List {
                                                this.set_card_size(sz, cx);
                                            }
                                        }))
                                        .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                    ))
                    .child(opt_row(
                        "Columns",
                        is_list,
                        div()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .child(
                                div()
                                    .id("disp-col-dec")
                                    .size(u(24.))
                                    .rounded(u(r_dm.radii.btn))
                                    .bg(rgb(theme::panel_bg()))
                                    .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_1().border_color(rgb(theme::line())))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!is_list, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                    .when(is_list, |d| d.cursor_default().tooltip(|_, cx| cx.new(|_| crate::Tip("Not used in List layout".into())).into()))
                                    .text_size(u(13.))
                                    .text_color(rgb(theme::text()))
                                    .child("−")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.display == Display::List { return; }
                                        let next = if col_now == 0 {
                                            auto_cols.saturating_sub(1).max(1)
                                        } else {
                                            col_now.saturating_sub(1)
                                        };
                                        this.columns(next, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .min_w(u(62.))
                                    .flex()
                                    .justify_center()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::accent_text()))
                                    .child(col_lbl),
                            )
                            .child(
                                div()
                                    .id("disp-col-inc")
                                    .size(u(24.))
                                    .rounded(u(r_dm.radii.btn))
                                    .bg(rgb(theme::panel_bg()))
                                    .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_1().border_color(rgb(theme::line())))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!is_list, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                    .when(is_list, |d| d.cursor_default().tooltip(|_, cx| cx.new(|_| crate::Tip("Not used in List layout".into())).into()))
                                    .text_size(u(13.))
                                    .text_color(rgb(theme::text()))
                                    .child("+")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.display == Display::List { return; }
                                        let next = if col_now == 0 {
                                            (auto_cols + 1).min(10)
                                        } else {
                                            (col_now + 1).min(10)
                                        };
                                        this.columns(next, cx);
                                    })),
                            )
                            .when(col_now > 0, |d| {
                                d.child(
                                    div()
                                        .id("disp-col-auto")
                                        .h(u(24.))
                                        .px(u(7.))
                                        .rounded(u(r_dm.radii.btn))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())))
                                        .text_size(u(10.5))
                                        .text_color(rgb(theme::muted()))
                                        .child("Auto")
                                        .on_click(cx.listener(|this, _, _, cx| this.columns(0, cx))),
                                )
                            })
                            .into_any_element(),
                    ))
                    .child(opt_row(
                        "Title lines",
                        is_cover,
                        seg_wrap(
                            [(1u8, "1"), (2u8, "2"), (3u8, "Full")]
                                .into_iter()
                                .map(|(v, lbl)| {
                                    seg_item(SharedString::from(format!("tl-{v}")), lbl, eff_lines == v)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.display == Display::Cover { return; }
                                            this.cards.title_lines = if v == 2 { 0 } else { v };
                                            this.save_view(cx);
                                        }))
                                        .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                    ))
                    .child(opt_row(
                        "Cover ratio",
                        is_pano || is_list,
                        seg_wrap(
                            [("2:3", ""), ("3:4", "3:4"), ("1:1", "1:1")]
                                .into_iter()
                                .map(|(lbl, val)| {
                                    seg_item(SharedString::from(format!("rat-{lbl}")), lbl, eff_aspect == lbl)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if matches!(this.display, Display::Panorama | Display::List) { return; }
                                            this.cards.aspect = val.into();
                                            this.save_view(cx);
                                        }))
                                        .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                    ))
                    .child(opt_row(
                        "Spacing",
                        false,
                        seg_wrap(
                            [("tight", "Tight"), ("normal", "Std"), ("airy", "Airy")]
                                .into_iter()
                                .map(|(k, lbl)| {
                                    seg_item(SharedString::from(format!("gap-{k}")), lbl, eff_gap == k)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cards.gap = if k == "normal" { String::new() } else { k.into() };
                                            this.save_view(cx);
                                        }))
                                        .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                    ))
                    .child(opt_row(
                        "Card style",
                        is_list,
                        seg_wrap(
                            [("flat", "Flat"), ("framed", "Frame"), ("scrim", "Scrim")]
                                .into_iter()
                                .map(|(k, lbl)| {
                                    seg_item(SharedString::from(format!("cstyle-{k}")), lbl, eff_style == k)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.display == Display::List { return; }
                                            let r_cs = crate::design::resolved();
                                            let (framed, _, scrim) = cards::effective_card_style(&crate::store::CardOptions::default(), &r_cs);
                                            let ds_default = if scrim { "scrim" } else if framed { "framed" } else { "flat" };
                                            this.cards.card_style = if k == ds_default { String::new() } else { k.into() };
                                            this.save_view(cx);
                                        }))
                                        .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                    ))
                    .into_any_element()
            }
            1 => {
                // Badges tab
                let glow_extra = glow_on.then(|| {
                    seg_wrap(
                        [("cover", "Cover", false), ("accent", "Accent", true)]
                            .into_iter()
                            .map(|(k, lbl, is_acc)| {
                                seg_item(SharedString::from(format!("dm-glow-{k}")), lbl, glow_accent == is_acc)
                                    .h(u(20.))
                                    .px(u(6.))
                                    .text_size(u(10.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |s, cx| {
                                            s.edit_prefs(cx, |p| {
                                                p.card_glow_source = if is_acc { "accent".into() } else { String::new() };
                                            });
                                        });
                                        cx.notify();
                                    }))
                                    .into_any_element()
                            })
                            .collect(),
                    )
                    .into_any_element()
                });
                let eff_pos = if self.cards.badge_pos == "split" { "split" } else { "top" };
                div()
                    .flex()
                    .flex_col()
                    .gap(u(9.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .when(is_list, |d| d.opacity(0.45))
                            .child(div().font_family(crate::fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child(if is_list { "COVER BADGES · GLOBAL (GRID ONLY)" } else { "COVER BADGES · GLOBAL" }))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(u(5.))
                                    .child(crate::ui::filter_chip_compact("opt-unread-badge", "Unread", unread_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_unread_badge = !p.hide_unread_badge));
                                        cx.notify();
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-dl-badge", "Downloads", dl_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_badge = !p.download_badge));
                                        cx.notify();
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-src-badge", "Source", src_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_source_badge = !p.show_source_badge));
                                        cx.notify();
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-lang-badge", "Lang", lang_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_lang_badge = !p.show_lang_badge));
                                        cx.notify();
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-status-badge", "Status", status_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_status_badge = !p.show_status_badge));
                                        cx.notify();
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-local-badge", "Local / CBZ", self.cards.show_local_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.cards.show_local_badge = !this.cards.show_local_badge;
                                        this.save_view(cx);
                                    })))
                                    .child(crate::ui::filter_chip_compact("opt-tracked-badge", "Tracked", self.cards.show_tracked_badge).on_click(cx.listener(|this, _, _, cx| {
                                        this.cards.show_tracked_badge = !this.cards.show_tracked_badge;
                                        this.save_view(cx);
                                    }))),
                            ),
                    )
                    .child(
                        div()
                            .pt(u(8.))
                            .border_t_1()
                            .border_color(rgb(theme::rule()))
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(opt_row(
                                "Badge count",
                                false,
                                seg_wrap(
                                    [("", "New", false), ("total", "Total", true)]
                                        .into_iter()
                                        .map(|(val, lbl, is_tot)| {
                                            seg_item(SharedString::from(format!("dm-cnt-{lbl}")), lbl, total_mode == is_tot)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.library_count_mode = val.into()));
                                                    cx.notify();
                                                }))
                                                .into_any_element()
                                        })
                                        .collect(),
                                )
                                .into_any_element(),
                            ))
                            .child(opt_row(
                                "Badge corner",
                                false,
                                seg_wrap(
                                    [("top", "Top"), ("split", "Split")]
                                        .into_iter()
                                        .map(|(k, lbl)| {
                                            seg_item(SharedString::from(format!("dm-bpos-{k}")), lbl, eff_pos == k)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.cards.badge_pos = if k == "top" { String::new() } else { k.into() };
                                                    this.save_view(cx);
                                                }))
                                                .into_any_element()
                                        })
                                        .collect(),
                                )
                                .into_any_element(),
                            ))
                            .child(opt_row(
                                "Scanlator",
                                false,
                                seg_wrap(
                                    [("", "Full"), ("title", "Grp"), ("compact", "Hide")]
                                        .into_iter()
                                        .map(|(val, lbl)| {
                                            seg_item(SharedString::from(format!("dm-scan-{lbl}")), lbl, scan_mode == val)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.scanlator_display = val.into()));
                                                    cx.notify();
                                                }))
                                                .into_any_element()
                                        })
                                        .collect(),
                                )
                                .into_any_element(),
                            )),
                    )
                    .child(
                        div()
                            .pt(u(8.))
                            .border_t_1()
                            .border_color(rgb(theme::rule()))
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .child(switch_row(
                                "dm-prog-bar",
                                "Cover progress bar",
                                self.cards.show_progress_bar,
                                None,
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.cards.show_progress_bar = !this.cards.show_progress_bar;
                                    this.save_view(cx);
                                })),
                            ))
                            .child(switch_row(
                                "dm-caught-pill",
                                "Show \"CAUGHT UP\" pill",
                                !self.cards.hide_caught_up_pill,
                                None,
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.cards.hide_caught_up_pill = !this.cards.hide_caught_up_pill;
                                    this.save_view(cx);
                                })),
                            ))
                            .child(switch_row(
                                "dm-glow",
                                "Card glow (125° wash)",
                                glow_on,
                                glow_extra,
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.card_glow_off = !p.card_glow_off));
                                    cx.notify();
                                })),
                            )),
                    )
                    .into_any_element()
            }
            _ => {
                // More tab
                div()
                    .flex()
                    .flex_col()
                    .gap(u(7.))
                    .child(div().font_family(crate::fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child("CARDS & SHELF"))
                    .child(switch_row(
                        "dm-play-btn",
                        "Cover play button",
                        self.cards.resume_button,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.cards.resume_button = !this.cards.resume_button;
                            this.save_view(cx);
                        })),
                    ))
                    .child(switch_row(
                        "dm-hide-sub",
                        "Hide subtitle",
                        self.cards.hide_subtitle,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.cards.hide_subtitle = !this.cards.hide_subtitle;
                            this.save_view(cx);
                        })),
                    ))
                    .child(switch_row(
                        "dm-dim-done",
                        "Dim caught-up covers",
                        self.cards.dim_done,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.cards.dim_done = !this.cards.dim_done;
                            this.save_view(cx);
                        })),
                    ))
                    .child(switch_row(
                        "dm-cr-shelf",
                        "Continue Reading shelf",
                        !hide_cr_shelf,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.hide_cr_shelf = !p.library_options.hide_cr_shelf));
                            this.relayout = true;
                            cx.notify();
                        })),
                    ))
                    .child(switch_row(
                        "dm-cat-counts",
                        "Show category counts",
                        !hide_cat_counts,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_view(cx, |p| p.library_options.hide_cat_counts = !p.library_options.hide_cat_counts));
                            cx.notify();
                        })),
                    ))
                    .child(switch_row(
                        "dm-empty-cats",
                        "Show empty categories (when filtering)",
                        empty_cats,
                        None,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_empty_categories = !p.show_empty_categories));
                            cx.notify();
                        })),
                    ))
                    .child(
                        div()
                            .pt(u(8.))
                            .border_t_1()
                            .border_color(rgb(theme::rule()))
                            .child(switch_row(
                                "separate-views",
                                "Per-category sort & display",
                                separate,
                                None,
                                Box::new(cx.listener(move |this, _, _, cx| {
                                    let enabling = !separate;
                                    let target_cat = this.dynamic_cat.map(|dc| -dc).or(this.category);
                                    let snapshot = crate::store::CategoryView {
                                        sort: this.sort.key().into(),
                                        reversed: this.reversed,
                                        display: this.display.key().into(),
                                        size: this.card_size.key().into(),
                                        cards: this.cards.clone(),
                                        filter: this.filter_key(),
                                        filter_or: this.filter_or,
                                        tracker_statuses: this.tracker_statuses.clone(),
                                    };
                                    this.store.update(cx, |s, cx| {
                                        s.edit_view(cx, |p| {
                                            p.library_options.separate_views = enabling;
                                            if enabling && let Some(cid) = target_cat {
                                                // Seed new per-category view from the active view so nothing jumps unexpectedly.
                                                p.library_options.categories.entry(cid).or_insert(snapshot);
                                            }
                                        });
                                    });
                                    this.restore_view(cx);
                                    cx.notify();
                                })),
                            )),
                    )
                    .child(
                        div()
                            .text_size(u(10.5))
                            .line_height(u(14.))
                            .text_color(rgb(theme::faint()))
                            .child(if separate && self.view_id.is_some() {
                                "Changes auto-save for this category only."
                            } else if separate {
                                "Viewing All — changes here set the default for categories without overrides."
                            } else {
                                "Changes auto-save for your entire Library."
                            }),
                    )
                    .into_any_element()
            }
        };
        let mut panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("display-menu")
                .relative()
                .mt(u(6.))
                .w(u(340.))
                .rounded(u(r_dm.radii.card))
                .bg(rgb(theme::surface()))
                .overflow_hidden()
                .shadow_lg()
                .occlude(),
            &r_dm,
        )
        // Header
        .child(
            div()
                .px(u(12.))
                .py(u(8.))
                .bg(rgb(theme::panel_bg()))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .flex()
                .items_center()
                .justify_between()
                .font_family(crate::fonts::mono())
                .text_size(u(10.5))
                .child(div().text_color(rgb(theme::faint())).child("DISPLAY OPTIONS"))
                .child(
                    div()
                        .text_color(rgb(if changed > 0 { theme::accent_text() } else { theme::faint() }))
                        .child(if changed > 0 { format!("• {changed} changed") } else { "Auto-saved".into() }),
                ),
        )
        // Tabs
        .child(
            div()
                .px(u(10.))
                .bg(rgb(theme::panel_bg()))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .flex()
                .gap(u(4.))
                .children([(0u8, "Layout"), (1u8, "Badges"), (2u8, "More")].into_iter().map(|(ti, lbl)| {
                    let active = tab == ti;
                    div()
                        .id(SharedString::from(format!("dm-tab-{ti}")))
                        .relative()
                        .flex_1()
                        .pt(u(8.))
                        .pb(u(9.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(u(12.))
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(rgb(if active { theme::text() } else { theme::muted() }))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(theme::text())))
                        .child(lbl)
                        .when(active, |d| {
                            d.child(div().absolute().bottom_0().left(u(8.)).right(u(8.)).h(u(2.)).bg(rgb(theme::accent())))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.display_tab = ti;
                            cx.notify();
                        }))
                })),
        );
        // Pinned header/tabs/footer with viewport-clamped scrollable body
        let dm_max_h = (self.vp_h - 210.).clamp(140., 380.);
        let dm_gutter = crate::ui::dynamic_scroll_gutter(f32::from(self.display_scroll.max_offset().y));
        panel = panel.child(
            div()
                .relative()
                .child(
                    div()
                        .id("display-menu-scroll")
                        .track_scroll(&self.display_scroll)
                        .min_h(u(200.))
                        .max_h(u(dm_max_h))
                        .overflow_y_scroll()
                        .pl(u(12.))
                        .pr(u(12. + dm_gutter))
                        .py(u(12.))
                        .child(body),
                )
                .child(crate::scrollbar("display-menu-bar", self.display_scroll.clone())),
        );
        panel = panel.child(
            div()
                .px(u(12.))
                .py(u(9.))
                .bg(rgb(theme::panel_bg()))
                .border_t_1()
                .border_color(rgb(theme::rule()))
                .flex()
                .items_center()
                .justify_between()
                .text_size(u(11.5))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .child(
                            div()
                                .id("dm-save-preset")
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme::accent_text()))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(theme::text())))
                                .child("Save as preset…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.display_open = false;
                                    this.preset_err.clear();
                                    this.presets_open = true;
                                    this.preset_name.update(cx, |i, cx| i.focus(window, cx));
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("dm-settings-link")
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .text_color(rgb(theme::muted()))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(theme::text())))
                                .child("Settings")
                                .child(
                                    gpui::svg()
                                        .path("icons/chevron.svg")
                                        .size(u(10.))
                                        .text_color(rgb(theme::muted()))
                                        .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.display_open = false;
                                    cx.emit(GoLibrarySettings);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("dm-reset")
                        .text_color(rgb(if changed > 0 { theme::danger_text() } else { theme::faint() }))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(if changed > 0 { theme::danger() } else { theme::muted() })))
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Resets this view's layout & options and shared Library badge, glow, and shelf toggles.".into())).into())
                        .child("Reset")
                        .on_click(cx.listener(|this, _, _, cx| this.reset_display_options(cx))),
                ),
        )
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.display_open = false;
            this.display_closed = Some(Instant::now());
            cx.notify();
        }));
        div()
            .flex_none()
            .relative()
            .child(button)
            .when(open, |d| {
                let panel = gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(panel);
                d.child(div().absolute().right_0().top(u(crate::ui::CHIP_H + 4.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.zoom_seen != crate::zoom() {
            self.zoom_seen = crate::zoom();
            self.list.remeasure();
        }
        let animating_panel = crate::panel_is_animating();
        let width = if animating_panel { crate::content_width_target(window) } else { crate::content_width(window) };
        self.vp_h = f32::from(crate::titlebar::viewport(window).height) / crate::zoom().max(0.5);
        if !animating_panel && self.flip_anim.as_ref().is_some_and(|(s, _)| s.elapsed() >= crate::PANEL_SLIDE) {
            self.flip_anim = None;
        }
        if self.settle == 0 && self.held.is_some() {
            let now = self.list.logical_scroll_top();
            if *self.rest.get_or_insert(now) != now {
                self.held = None;
            }
        }
        let width_changed = (self.width - width).abs() > 0.5 && self.width > 0.;
        if width_changed && self.held.is_none() {
            self.hold(None);
        }
        self.width = width;
        let undo_count = self.store.read(cx).history_undo_count();
        self.undo_count = undo_count;
        let data_key = (self.data_gen, self.updates_page, self.show_hidden_cats);
        let disk = self.store.read(cx).downloads_gen();
        if self.disk_seen != disk {
            self.disk_seen = disk;
            self.refresh_downloads();
        }
        let needs_data_rebuild = self.built_data != Some(data_key);
        let data_rebuilt = needs_data_rebuild && self.built_data.is_some();
        if needs_data_rebuild {
            let store = self.store.read(cx);
            let area = if self.updates_page { crate::store::Area::Updates } else { crate::store::Area::Library };
            let hidden_cats = &store.prefs().hidden_categories;
            let mut flags_cache: HashMap<usize, Vec<bool>> = HashMap::new();
            let mut built_series: Vec<Series> = Vec::new();
            let mut built_stats: Vec<crate::store::Stats> = Vec::new();
            let mut built_local_cbz: HashSet<usize> = HashSet::new();
            for s in store.library().into_iter().filter(|s| store.is_visible(area, s, self.show_hidden_cats)) {
                let mut s = s.clone();
                let (stats, visible) = s.stats_and_visible();
                let si = built_series.len();
                if s.source == crate::local::SOURCE_ID
                    && (has_archive_ext(s.url())
                        || s.chapters.iter().any(|c| has_archive_ext(c["url"].as_str().unwrap_or_default())))
                {
                    built_local_cbz.insert(si);
                }
                if self.updates_page {
                    let display_ch = if store.prefs().show_excluded_updates {
                        s.chapters.clone()
                    } else {
                        Arc::new(visible)
                    };
                    // Compute read flags against the full chapter list before narrowing so colliding merged keys stay exact.
                    flags_cache.insert(si, s.read_flags(&display_ch));
                    s.chapters = display_ch;
                } else {
                    s.chapters = Arc::new(visible);
                }
                s.hidden_scanlators.clear();
                s.scanlators_chosen = true;
                built_series.push(s);
                built_stats.push(stats);
            }
            self.series = built_series;
            self.stats = built_stats;
            self.local_cbz_indices = built_local_cbz;
            self.library_len = self.series.len();
            // Always compute the Library sidebar badge under Area::Library so viewing Updates never leaks NSFW counts.
            self.library_new_total = if self.updates_page {
                store
                    .library()
                    .into_iter()
                    .filter(|s| store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats))
                    .map(|s| s.stats().unread)
                    .sum()
            } else {
                self.stats.iter().map(|st| st.unread).sum()
            };
            let ov_titles: Vec<Option<String>> = self.series[..self.library_len]
                .iter()
                .map(|s| store.override_for(&s.source, s.url()).map(|o| o.title.trim()).filter(|t| !t.is_empty()).map(str::to_string))
                .collect();
            let dupe_groups = duplicate_indices_union(&self.series[..self.library_len], &ov_titles);
            self.dupe_group_count = dupe_groups.len();
            self.dupe_count = dupe_groups.iter().map(Vec::len).sum();
            self.dupe_indices = dupe_groups.iter().flatten().copied().collect();
            self.dupe_groups_all = dupe_groups;
            self.shelves = store
                .categories()
                .into_iter()
                .filter(|c| !store.hides_category(c.id) && (self.show_hidden_cats || !hidden_cats.contains(&c.id)))
                .collect();
            if self.category.is_some_and(|id| !self.shelves.iter().any(|c| c.id == id)) {
                self.category = None;
            }
            if self.updates_page {
                let mut updates: Vec<(usize, usize, i64)> = self
                    .series
                    .iter()
                    .enumerate()
                    .flat_map(|(si, s)| {
                        s.chapters
                            .iter()
                            .enumerate()
                            .filter_map(move |(ci, c)| Some((si, ci, c["dateUpload"].as_i64().filter(|d| *d > 0)?)))
                    })
                    .collect();
                let today = crate::time::local_day(now_ms());
                self.today_count = updates
                    .iter()
                    .filter(|(si, ci, at)| {
                        crate::time::local_day(*at) == today
                            && !flags_cache.get(si).and_then(|f| f.get(*ci)).copied().unwrap_or(false)
                    })
                    .count();
                self.fresh_total = updates
                    .iter()
                    .filter(|(si, ci, _)| !flags_cache.get(si).and_then(|f| f.get(*ci)).copied().unwrap_or(false))
                    .count();
                self.updates_total_available = updates.len();
                updates.sort_by_key(|u| (-u.2, u.0, u.1));
                let lim = self.updates_limit.max(UPDATES);
                if updates.len() > lim {
                    let cutoff_day = crate::time::local_day(updates[lim - 1].2);
                    let mut end = lim;
                    while end < updates.len() && crate::time::local_day(updates[end].2) == cutoff_day {
                        end += 1;
                    }
                    updates.truncate(end);
                }
                self.updates = updates.iter().map(|&(s, c, _)| (s, c)).collect();
                self.read_flags = flags_cache;
                let mut drops: Vec<Drop> = vec![];
                for (si, ci, at) in updates {
                    let day = crate::time::ymd(at);
                    match drops.iter_mut().find(|d| d.day == day && d.series == si) {
                        Some(d) => d.chapters.push(ci),
                        None => drops.push(Drop { at, day, series: si, chapters: vec![ci] }),
                    }
                }
                drops.iter_mut().for_each(|d| {
                    let chs = &self.series[d.series].chapters;
                    d.chapters.sort_by(|&a, &b| {
                        let ca = &chs[a];
                        let cb = &chs[b];
                        let na = crate::migrate::chapter_number(ca).unwrap_or(-1.);
                        let nb = crate::migrate::chapter_number(cb).unwrap_or(-1.);
                        let da = ca["dateUpload"].as_i64().unwrap_or(0);
                        let db = cb["dateUpload"].as_i64().unwrap_or(0);
                        nb.total_cmp(&na).then_with(|| db.cmp(&da)).then_with(|| a.cmp(&b))
                    });
                });
                self.drops = drops;
            } else {
                self.read_flags.clear();
                self.updates.clear();
                self.drops.clear();
                self.filtered_drop_chapters.clear();
                self.day_stats.clear();
                self.fresh_total = 0;
                self.updates_total_available = 0;
            }
            if !self.errors.messages.is_empty() {
                let before_len = self.errors.messages.len();
                let store = self.store.read(cx);
                self.errors.messages.retain(|(src, url), _| store.in_library(src, url));
                if self.errors.messages.len() != before_len {
                    self.save_update_errors();
                }
            }
            if !self.expanded_drops.is_empty() {
                let live_series: HashSet<String> = self.series[..self.library_len]
                    .iter()
                    .map(|s| format!("{}\u{1}{}", s.source, s.url()))
                    .collect();
                self.expanded_drops.retain(|k| {
                    let mut parts = k.splitn(3, '\u{1}');
                    match (parts.next(), parts.next()) {
                        (Some(src), Some(url)) => live_series.contains(&format!("{src}\u{1}{url}")),
                        _ => false,
                    }
                });
            }
            self.shelf_dirty = true;
            self.disk_dirty = true;
            self.predict_releases(cx);
            self.built_data = Some(data_key);
            self.errors_dirty = true;
            self.built_view = None;
        }
        if self.errors_dirty {
            let count = if self.errors.messages.is_empty() { 0 } else { self.library_len };
            self.error_rows = Arc::new((0..count).filter(|&i| {
                self.errors.messages.contains_key(&self.key_of(i))
            }).collect());
            self.errors_dirty = false;
        }
        if self.shelf_dirty && !self.updates_page {
            self.shelf_dirty = false;
            self.series.truncate(self.library_len);
            self.stats.truncate(self.library_len);
            let store = self.store.read(cx);
            let reading: Vec<_> = store.history().into_iter()
                .filter(|s| store.is_visible(crate::store::Area::History, s, self.show_hidden_cats))
                .take(CONTINUE_READING_SIZE).collect();
            let pos_map: HashMap<(String, String), usize> = self
                .series
                .iter()
                .enumerate()
                .map(|(i, s)| ((s.source.clone(), s.url().to_string()), i))
                .collect();
            self.shelf = reading.into_iter().map(|r| {
                pos_map.get(&(r.source.clone(), r.url().to_string())).copied().unwrap_or_else(|| {
                    let mut extra = r.clone();
                    if !extra.chapters_loaded {
                        extra.chapters = store.chapters_of(r);
                        extra.chapters_loaded = true;
                    }
                    let (extra_stats, extra_vis) = extra.stats_and_visible();
                    extra.chapters = Arc::new(extra_vis);
                    extra.hidden_scanlators.clear();
                    extra.scanlators_chosen = true;
                    self.series.push(extra);
                    self.stats.push(extra_stats);
                    self.series.len() - 1
                })
            }).collect();
        }
        self.restore_view(cx);
        self.scan_downloads(cx);
        let gap_px = self.cards.gap_px();
        let cols = self.cards.columns.min(10);
        let (new_cols, new_card_w) = if !self.updates_page && self.display == Display::List {
            (1, (width / crate::zoom() - 2. * PAD).max(1.))
        } else if cols == 0 {
            if self.card_size == CardSize::Large {
                grid(width, PAD, gap_px, self.card_size.width())
            } else {
                grid_capped(width, PAD, gap_px, self.card_size.width(), 198.)
            }
        } else {
            let inner = width / crate::zoom() - 2. * PAD - gap_px * (cols - 1) as f32;
            let raw_w = (inner / cols as f32).max(1.);
            if raw_w < 88. && cols > 1 {
                let fit_cols = ((width / crate::zoom() - 2. * PAD + gap_px) / (88. + gap_px)).floor().max(1.) as usize;
                let fit_inner = width / crate::zoom() - 2. * PAD - gap_px * (fit_cols - 1) as f32;
                (fit_cols, (fit_inner / fit_cols as f32).max(88.))
            } else {
                (cols, raw_w)
            }
        };
        if width_changed && new_cols != self.cols {
            self.settle = SCROLL_SETTLE;
        }
        let prev_cols = self.cols;
        let prev_card_w = self.card_w;
        (self.cols, self.card_w) = (new_cols, new_card_w);
        let (smart_query_active, dynamic_cats_key, tag_sort_key) = {
            let p = self.store.read(cx).prefs();
            let opts = &p.library_options;
            let sq = self.dynamic_cat.and_then(|id| opts.dynamic_categories.iter().find(|d| d.id == id).map(|d| d.query.clone())).unwrap_or_default();
            let dck: Vec<(i64, String)> = opts.dynamic_categories.iter().map(|d| (d.id, d.query.clone())).collect();
            let tkey = if self.sort == Sort::TagPriority { p.tag_sort_tags.clone() } else { String::new() };
            (sq, dck, tkey)
        };
        let view_key = ViewKey {
            category: self.category,
            dynamic_cat: self.dynamic_cat,
            group: self.group,
            group_key: self.group_key.clone(),
            filter: self.filter,
            filter_or: self.filter_or,
            tracker_statuses: self.tracker_statuses.clone(),
            sort: self.sort,
            reversed: self.reversed,
            query: self.query.clone(),
            updates_filter: self.updates_filter,
            updates_view: self.updates_view,
            show_hidden_cats: self.show_hidden_cats,
            show_dupes: self.show_dupes,
            smart_query_active: smart_query_active.clone(),
            dynamic_cats_key,
            tag_sort_key,
            updates_variant: crate::design::resolved().families.updates,
        };
        let same_view = self.built_view.as_ref() == Some(&view_key);
        if self.built_view.as_ref() != Some(&view_key) {
            let labels: Vec<String> = std::iter::once("All".to_string()).chain(self.shelves.iter().map(|c| c.name.clone())).collect();
            let at = self.category.and_then(|id| self.shelves.iter().position(|c| c.id == id)).map_or(0, |p| p + 1);
            self.dial_labels = Some((labels, at));
            let scope_set: HashSet<usize> = (0..self.library_len)
                .filter(|&i| {
                    let s = &self.series[i];
                    let eff_status = self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                    let ov = self.store.read(cx).override_for(&s.source, s.url());
                    self.matches_filters_for(i, None, cx)
                        && self.category.is_none_or(|o| s.categories.contains(&o))
                        && self.group.matches_with_status(&self.group_key, s, eff_status)
                        && (smart_query_active.is_empty() || matches_smart_query_ov(s, ov, &smart_query_active))
                })
                .collect();
            let mut scoped_dupes: HashSet<usize> = HashSet::new();
            let (dg_n, de_n) = self.dupe_groups_all.iter().fold((0usize, 0usize), |(gn, en), grp| {
                let hits: Vec<usize> = grp.iter().copied().filter(|idx| scope_set.contains(idx)).collect();
                if hits.len() >= 2 {
                    scoped_dupes.extend(hits.iter().copied());
                    (gn + 1, en + hits.len())
                } else {
                    (gn, en)
                }
            });
            if self.show_dupes && self.dupe_groups_all.is_empty() && !self.dupes_open {
                self.show_dupes = false;
            }
            let dupe_set = self.show_dupes.then_some(&scoped_dupes);
            let matching_indices: Vec<usize> = (0..self.library_len)
                .filter(|&i| self.matches_filters_for(i, dupe_set, cx))
                .collect();
            self.dupe_group_count = dg_n;
            self.dupe_count = de_n;
            let mut cat_counts: HashMap<i64, usize> = HashMap::new();
            for &i in &matching_indices {
                for &cid in &self.series[i].categories {
                    *cat_counts.entry(cid).or_default() += 1;
                }
            }
            let smart_counts: Vec<usize> = {
                let store = self.store.read(cx);
                store
                    .prefs()
                    .library_options
                    .dynamic_categories
                    .iter()
                    .map(|dc| {
                        matching_indices
                            .iter()
                            .filter(|&&si| {
                                let s = &self.series[si];
                                matches_smart_query_ov(s, store.override_for(&s.source, s.url()), &dc.query)
                            })
                            .count()
                    })
                    .collect()
            };
            self.tab_counts = (matching_indices.len(), cat_counts, smart_counts);
            let mut shown: Vec<usize> = matching_indices
                .into_iter()
                .filter(|&i| {
                    let s = &self.series[i];
                    let eff_status = self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                    self.category.is_none_or(|o| s.categories.contains(&o)) && self.group.matches_with_status(&self.group_key, s, eff_status)
                })
                .filter(|&i| {
                    let s = &self.series[i];
                    let ov = self.store.read(cx).override_for(&s.source, s.url());
                    smart_query_active.is_empty() || matches_smart_query_ov(s, ov, &smart_query_active)
                })
                .collect();
            let latest = |i: usize| self.series[i].chapters.iter().filter_map(|c| c["dateUpload"].as_i64()).max().unwrap_or(0);
            match self.sort {
                Sort::LastRead => {}
                Sort::Total => shown.sort_by_key(|&i| std::cmp::Reverse(self.series[i].chapters.len())),
                Sort::Checked | Sort::Fetched => {
                    let times = &self.store.read(cx).prefs().library_options.times;
                    shown.sort_by_cached_key(|&i| {
                        let s = &self.series[i];
                        let t = times.get(&LibraryOptions::series_key(&s.source, s.url()));
                        std::cmp::Reverse(t.map_or(0, |t| if self.sort == Sort::Checked { t.checked } else { t.fetched }))
                    });
                }
                Sort::TagPriority => {
                    let store = self.store.read(cx);
                    let tags: Vec<String> = store
                        .prefs()
                        .tag_sort_tags
                        .split(',')
                        .map(|t| crate::text_norm::fold_for_search(t.trim()))
                        .filter(|t| !t.is_empty())
                        .collect();
                    let meta: HashMap<usize, (usize, String)> = shown
                        .iter()
                        .map(|&i| {
                            let s = &self.series[i];
                            let ov_genre = store.override_for(&s.source, s.url()).map(|o| o.genre.as_str());
                            let score = tag_priority_score(s, ov_genre, &tags);
                            let title = store.display_title(&s.source, s.url(), s.title()).to_string();
                            (i, (score, title))
                        })
                        .collect();
                    shown.sort_by(|a, b| {
                        let (sa, ta) = &meta[a];
                        let (sb, tb) = &meta[b];
                        sb.cmp(sa).then_with(|| crate::chapter_num::natural_cmp(ta, tb))
                    });
                }
                Sort::Random => shown.sort_by_cached_key(|&i| {
                    let s = &self.series[i];
                    crate::fnv(&format!("{}:{}:{}", s.source, s.url(), self.shuffle))
                }),
                Sort::LatestChapter => shown.sort_by_cached_key(|&i| std::cmp::Reverse(latest(i))),
                Sort::DateAdded => shown.sort_by_key(|&i| std::cmp::Reverse(self.series[i].added_at)),
                Sort::MostNew => shown.sort_by_key(|&i| std::cmp::Reverse(self.stats[i].unread)),
                Sort::Unread => shown.sort_by_key(|&i| std::cmp::Reverse(self.stats[i].not_read)),
                Sort::Title => {
                    let store = self.store.read(cx);
                    let titles: HashMap<usize, String> = shown
                        .iter()
                        .map(|&i| {
                            let s = &self.series[i];
                            (i, store.display_title(&s.source, s.url(), s.title()).to_string())
                        })
                        .collect();
                    shown.sort_by(|a, b| crate::chapter_num::natural_cmp(&titles[a], &titles[b]));
                }
            }
            if self.reversed {
                shown.reverse();
                if self.sort == Sort::LatestChapter {
                    shown.sort_by_cached_key(|&i| latest(i) <= 0);
                }
            }
            self.shown = shown;
            self.built_view = Some(view_key);
        }

        let mut items = vec![Item::Heading];
        let uv = crate::design::resolved().families.updates;
        if self.updates_variant_seen != Some(uv) {
            if let Some(prev) = self.updates_variant_seen {
                let prev_day = matches!(prev, crate::design::Variant::A | crate::design::Variant::D);
                let next_day = matches!(uv, crate::design::Variant::A | crate::design::Variant::D);
                if prev_day != next_day {
                    self.expanded_drops.clear();
                }
            }
            self.updates_variant_seen = Some(uv);
        }
        if !self.store.read(cx).prefs().smart_updates {
            self.smart_skipped = 0;
        }
        let use_dense = self.updates_page
            && uv == crate::design::Variant::C
            && matches!(self.updates_view, UpdatesView::Compact | UpdatesView::Grouped);
        let use_accordion = self.updates_page && self.updates_view == UpdatesView::Grouped;
        let use_day_headers = self.updates_page && matches!(uv, crate::design::Variant::A | crate::design::Variant::D);
        let mut updates_tall_hint = 72.;
        if self.updates_page {
            self.day_stats.clear();
            self.filtered_drop_chapters.clear();
            let mut day_stats: HashMap<String, (usize, usize, usize)> = HashMap::new();
            let mut filtered_drop_chapters: HashMap<usize, Vec<usize>> = HashMap::new();
            let mut filtered_drop_indices: Vec<usize> = Vec::new();
            let mut first_drop_by_day: HashMap<String, usize> = HashMap::new();
            let matching_rows = {
                let bm_series: HashSet<usize> = if self.updates_filter == UpdatesFilter::Bookmarked {
                    let st = self.store.read(cx);
                    (0..self.series.len())
                        .filter(|&si| {
                            let s = &self.series[si];
                            st.get(&s.source, s.url()).is_some_and(|full| !full.bookmarks.is_empty())
                        })
                        .collect()
                } else {
                    HashSet::new()
                };
                let ch_matches = |si: usize, ci: usize| -> bool {
                    let s = &self.series[si];
                    match self.updates_filter {
                        UpdatesFilter::All => true,
                        UpdatesFilter::Unread => !self.read_flags[&si][ci],
                        UpdatesFilter::Started => s.progress.is_some() || s.marks.values().any(|&r| r),
                        UpdatesFilter::Downloaded => self.on_disk(s, ci),
                        UpdatesFilter::Bookmarked => {
                            bm_series.contains(&si)
                                && self
                                    .store
                                    .read(cx)
                                    .get(&s.source, s.url())
                                    .is_some_and(|full| full.is_chapter_bookmarked(&s.chapters[ci]))
                        }
                    }
                };
                for i in 0..self.drops.len() {
                    let drop = &self.drops[i];
                    first_drop_by_day.entry(drop.day.clone()).or_insert(i);
                    let matched: Vec<usize> = drop.chapters.iter().copied().filter(|&ci| ch_matches(drop.series, ci)).collect();
                    if matched.is_empty() {
                        continue;
                    }
                    let unread_n = matched.iter().filter(|&&ci| !self.read_flags[&drop.series][ci]).count();
                    let entry = day_stats.entry(drop.day.clone()).or_insert((0, 0, 0));
                    entry.0 += 1;
                    entry.1 += matched.len();
                    entry.2 += unread_n;
                    filtered_drop_chapters.insert(i, matched);
                    filtered_drop_indices.push(i);
                }
                if !use_accordion && !matches!(self.updates_view, UpdatesView::Cards | UpdatesView::Panorama) {
                    (0..self.updates.len())
                        .filter(|&ui| {
                            let (si, ci) = self.updates[ui];
                            ch_matches(si, ci)
                        })
                        .collect::<Vec<usize>>()
                } else {
                    vec![]
                }
            };
            self.day_stats = day_stats;
            self.filtered_drop_chapters = filtered_drop_chapters;
            if !use_accordion && !matches!(self.updates_view, UpdatesView::Cards | UpdatesView::Panorama) {
                let matching = matching_rows;
                if matching.is_empty() {
                    items.push(Item::NoMatch);
                } else if use_day_headers {
                    let mut last_day = String::new();
                    for ui in matching {
                        let (si, ci) = self.updates[ui];
                        let at = self.series[si].chapters[ci]["dateUpload"].as_i64().unwrap_or(0);
                        let day = crate::time::ymd(at);
                        if day != last_day {
                            last_day = day.clone();
                            if let Some(&di) = first_drop_by_day.get(&day) {
                                items.push(Item::Day(di));
                            }
                        }
                        items.push(Item::UpdateRow(ui));
                    }
                } else {
                    items.extend(matching.into_iter().map(Item::UpdateRow));
                }
                updates_tall_hint = if self.width / crate::zoom().max(0.5) < 860. {
                    58.
                } else if use_dense {
                    crate::design::resolved().row_height_px.max(34.)
                } else {
                    48.
                };
            } else if filtered_drop_indices.is_empty() {
                items.push(Item::NoMatch);
            } else if use_accordion {
                self.grouped_drops.clear();
                if use_day_headers {
                    let mut pos = 0;
                    while pos < filtered_drop_indices.len() {
                        let first = filtered_drop_indices[pos];
                        let day = self.drops[first].day.clone();
                        let end = pos + filtered_drop_indices[pos..].iter().take_while(|&&di| self.drops[di].day == day).count();
                        items.push(Item::Day(first));
                        for &di in &filtered_drop_indices[pos..end] {
                            let d = &self.drops[di];
                            let chs = self.filtered_drop_chapters.get(&di).cloned().unwrap_or_default();
                            let gi = self.grouped_drops.len();
                            let s = &self.series[d.series];
                            let exp_key = format!("{}\u{1}{}\u{1}{day}", s.source, s.url());
                            self.grouped_drops.push((d.series, chs.clone(), d.at, day.clone()));
                            items.push(Item::GroupedDrop(gi));
                            if chs.len() > 1 && self.expanded_drops.contains(&exp_key) {
                                for ci in chs {
                                    items.push(Item::GroupedSubRow(gi, ci));
                                }
                            }
                        }
                        pos = end;
                    }
                } else {
                    let mut pos_by_series: HashMap<usize, usize> = HashMap::new();
                    for di in filtered_drop_indices {
                        let drop = &self.drops[di];
                        let entry_pos = *pos_by_series.entry(drop.series).or_insert_with(|| {
                            let idx = self.grouped_drops.len();
                            self.grouped_drops.push((drop.series, vec![], drop.at, String::new()));
                            idx
                        });
                        let (_, ref mut chs, ref mut latest_at, _) = self.grouped_drops[entry_pos];
                        if drop.at > *latest_at {
                            *latest_at = drop.at;
                        }
                        if let Some(matched) = self.filtered_drop_chapters.get(&di) {
                            for &ci in matched {
                                if !chs.contains(&ci) {
                                    chs.push(ci);
                                }
                            }
                        }
                    }
                    self.grouped_drops.sort_by_key(|&(_, _, at, _)| std::cmp::Reverse(at));
                    for gi in 0..self.grouped_drops.len() {
                        let (si, ref mut chs, _, _) = self.grouped_drops[gi];
                        let ch_arr = &self.series[si].chapters;
                        chs.sort_by(|&a, &b| {
                            let na = crate::migrate::chapter_number(&ch_arr[a]).unwrap_or(-1.);
                            let nb = crate::migrate::chapter_number(&ch_arr[b]).unwrap_or(-1.);
                            let da = ch_arr[a]["dateUpload"].as_i64().unwrap_or(0);
                            let db = ch_arr[b]["dateUpload"].as_i64().unwrap_or(0);
                            nb.total_cmp(&na).then_with(|| db.cmp(&da)).then_with(|| a.cmp(&b))
                        });
                        let s = &self.series[si];
                        let exp_key = format!("{}\u{1}{}", s.source, s.url());
                        items.push(Item::GroupedDrop(gi));
                        if chs.len() > 1 && self.expanded_drops.contains(&exp_key) {
                            for &ci in chs.iter() {
                                items.push(Item::GroupedSubRow(gi, ci));
                            }
                        }
                    }
                }
                updates_tall_hint = if use_dense {
                    crate::design::resolved().row_height_px.max(36.)
                } else {
                    62.
                };
            } else {
                let avail = self.width / crate::zoom() - 2. * PAD;
                let cols = ((avail + 12.) / 442.).floor().max(1.) as usize;
                if width_changed && cols != self.updates_cols {
                    self.settle = SCROLL_SETTLE;
                }
                self.updates_cols = cols;
                self.drop_w = ((avail - 12. * (cols - 1) as f32) / cols as f32).max(200.);
                if use_day_headers {
                    let mut pos = 0;
                    while pos < filtered_drop_indices.len() {
                        let first = filtered_drop_indices[pos];
                        let day = &self.drops[first].day;
                        let end = pos + filtered_drop_indices[pos..].iter().take_while(|&&di| &self.drops[di].day == day).count();
                        items.push(Item::Day(first));
                        for chunk in filtered_drop_indices[pos..end].chunks(cols) {
                            items.push(Item::Drops(chunk.to_vec()));
                        }
                        pos = end;
                    }
                } else {
                    for chunk in filtered_drop_indices.chunks(cols) {
                        items.push(Item::Drops(chunk.to_vec()));
                    }
                }
                updates_tall_hint = if self.updates_view == UpdatesView::Panorama { 166. } else { 130. };
            }
            if self.updates_total_available > self.updates.len() {
                items.push(Item::LoadMoreUpdates(self.updates_total_available - self.updates.len()));
            }
        } else {
            let density_key = (crate::design::resolved().density_pad_scale * 100.).round() as u32;
            let hide_cr = self.store.read(cx).prefs().library_options.hide_cr_shelf;
            let shape = (!self.shelf.is_empty() && !hide_cr, undo_count > 0, density_key);
            if self.shelf_shape != shape {
                self.shelf_shape = shape;
                self.list.remeasure();
            }
            if shape.0 {
                items.push(Item::Shelf);
            }
            if self.library_len == 0 {
                items.push(Item::Empty);
            } else {
                items.push(Item::Controls);
                if self.shown.is_empty() {
                    items.push(Item::NoMatch);
                } else if self.display == Display::List {
                    items.extend((0..self.shown.len()).map(Item::Line));
                } else {
                    items.extend((0..self.shown.len().div_ceil(self.cols)).map(Item::Row));
                }
            }
        }
        let keep = items.iter().position(|i| matches!(i, Item::Controls)).map_or(0, |c| c + 1);
        let r_tall = crate::design::resolved();
        let pad_y_list = (8. * r_tall.density_pad_scale).round();
        let tall = u(if self.updates_page {
            updates_tall_hint
        } else if self.display == Display::List {
            (list_cover_h(&r_tall) + 2. * pad_y_list).max(r_tall.row_height_px) + 1. + if r_tall.row_card_style { 6. } else { 0. }
        } else {
            card_layout_metrics(self.card_w, self.display, &self.cards, &r_tall).4
        });
        let page_switched = self.page_seen != self.updates_page;
        if page_switched {
            self.page_seen = self.updates_page;
            self.held = None;
            self.tall = tall;
            self.list.reset_with_uniform_height(items.len(), tall);
            self.kept = keep;
        }
        if keep > 0 && self.kept > 0 && keep != self.kept {
            let at_top = {
                let t = self.list.logical_scroll_top();
                t.item_ix == 0 && t.offset_in_item >= px(-1.)
            };
            self.list.splice(1..self.kept - 1, keep - 2);
            if at_top {
                self.list.scroll_to(ListOffset::default());
            }
            self.kept = keep;
            self.relayout = true;
        }
        let old = self.list.item_count();
        let tall_changed = (tall - self.tall).abs() > px(0.25);
        if self.relayout || items.len() != old || tall_changed {
            if tall_changed && self.tall > px(0.) {
                if self.held.is_some() {
                    self.settle = SCROLL_SETTLE;
                } else if !self.relayout {
                    self.hold(None);
                    self.settle = SCROLL_SETTLE;
                }
            }
            let top = self.list.logical_scroll_top();
            let stay = !page_switched
                && !tall_changed
                && ((data_rebuilt && same_view && !self.relayout) || self.preserve_updates_scroll);
            self.preserve_updates_scroll = false;
            self.relayout = false;
            if tall_changed || keep != self.kept || keep > old {
                self.list.reset_with_uniform_height(items.len(), tall);
            } else {
                self.list = self.list.clone().with_uniform_item_height(tall);
                self.list.splice(keep..old, items.len() - keep);
                if stay {
                    let item_ix = top.item_ix.min(items.len().saturating_sub(1));
                    self.list.scroll_to(ListOffset { item_ix, offset_in_item: top.offset_in_item });
                }
            }
            self.kept = keep;
        }
        self.tall = tall;
        self.items = items;
        if !self.updates_page && self.display != Display::List && self.cols > 0 {
            let tall_f = f32::from(tall) / crate::zoom().max(0.5);
            let scroll_item_ix = self.list.logical_scroll_top().item_ix;
            let top_row = self
                .items
                .iter()
                .take(scroll_item_ix)
                .filter(|it| matches!(it, Item::Row(_)))
                .count();
            let layout_changed = new_cols != prev_cols || (new_card_w - prev_card_w).abs() > 1.;
            if animating_panel && width_changed && layout_changed && !self.flip_prev.is_empty() {
                // Sample currently displayed (interpolated) coordinates so mid-flight reversals stay smooth.
                let active_rem = self.flip_anim.as_ref().map(|(since, _)| {
                    1. - gpui::ease_out_quint()((since.elapsed().as_secs_f32() / crate::PANEL_SLIDE.as_secs_f32()).min(1.))
                });
                let row_start = top_row.saturating_sub(4) * prev_cols.max(1);
                let win_end = (row_start + 64).min(self.shown.len());
                let mut deltas = FlipMap::new();
                for (pos, &si) in self.shown.iter().enumerate().skip(row_start).take(win_end.saturating_sub(row_start)) {
                    let s = &self.series[si];
                    let key = (s.source.clone(), s.url().to_string());
                    let cur_pos = self.flip_anim.as_ref().and_then(|(_, m)| m.get(&key)).zip(active_rem).map(|(&(dx, dy), rem)| {
                        let px_prev = (pos % prev_cols.max(1)) as f32 * (prev_card_w + gap_px);
                        let py_prev = (pos / prev_cols.max(1)) as f32 * tall_f;
                        (px_prev + dx * rem, py_prev + dy * rem)
                    }).or_else(|| self.flip_prev.get(&key).copied());
                    if let Some((ox, oy)) = cur_pos {
                        let nx = (pos % self.cols) as f32 * (self.card_w + gap_px);
                        let ny = (pos / self.cols) as f32 * tall_f;
                        let dx = (ox - nx).clamp(-1600., 1600.);
                        let dy = (oy - ny).clamp(-1200., 1200.);
                        if dx.abs() > 1. || dy.abs() > 1. {
                            deltas.insert(key, (dx, dy));
                        }
                    }
                }
                self.flip_anim = (!deltas.is_empty()).then(|| (Instant::now(), deltas));
            } else if !animating_panel && width_changed {
                // Manual drag-resize settles immediately with zero glide replay.
                self.flip_anim = None;
            }
            if self.flip_anim.is_none() || self.flip_anim.as_ref().is_some_and(|(s, _)| s.elapsed() >= crate::PANEL_SLIDE) {
                self.flip_anim = None;
                let snap_start = top_row.saturating_sub(4) * self.cols;
                let snap_end = (snap_start + 64).min(self.shown.len());
                self.flip_prev.clear();
                for (pos, &si) in self.shown.iter().enumerate().skip(snap_start).take(snap_end.saturating_sub(snap_start)) {
                    let s = &self.series[si];
                    let key = (s.source.clone(), s.url().to_string());
                    self.flip_prev.insert(key, ((pos % self.cols) as f32 * (self.card_w + gap_px), (pos / self.cols) as f32 * tall_f));
                }
            } else {
                window.request_animation_frame();
            }
        } else {
            self.flip_anim = None;
        }
        if self.settle > 0
            && let Some(mut held) = self.held.take()
        {
            let first_pass = self.settle == SCROLL_SETTLE;
            if first_pass {
                let matched = held
                    .first
                    .as_ref()
                    .and_then(|s| self.items.iter().position(|it| it.holds(s, self)));
                let item_ix = matched.unwrap_or_else(|| held.top.item_ix.min(self.items.len().saturating_sub(1)));
                let offset_in_item = if matched.is_some() && (held.tall - tall).abs() <= px(1.) {
                    held.top.offset_in_item
                } else {
                    px(0.)
                };
                self.list.scroll_to(ListOffset { item_ix, offset_in_item });
                held.cols = self.cols;
                held.tall = tall;
            }
            if let Some(ix) = held
                .opened
                .as_ref()
                .filter(|_| held.width != width)
                .and_then(|s| self.items.iter().position(|it| it.holds(s, self)))
            {
                self.list.scroll_to_reveal_item(ix);
            }
            self.held = Some(held);
            window.request_animation_frame();
            self.rest = None;
        }
        self.settle = self.settle.saturating_sub(1);
        if self.settle == 0 && self.held.is_some() && !width_changed {
            self.held = None;
        }

        let pin_modal = self.pin_open.then(|| {
            crate::ui::modal_backdrop("pin-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pin_open = false;
                    this.pin_err.clear();
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell("pin-dialog", 340.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(crate::ui::modal_header(
                            "Unlock hidden categories",
                            "pin-header-close",
                            cx.listener(|this, _, _, cx| {
                                this.pin_open = false;
                                this.pin_err.clear();
                                cx.notify();
                            }),
                        ))
                        .child(self.pin_input.clone())
                        .when(!self.pin_err.is_empty(), |d| {
                            let busy = self.pin_err == "Verifying…" || self.pin_err == "Waiting for Windows Hello…";
                            d.child(div().text_size(u(12.)).text_color(rgb(if busy { theme::muted() } else { theme::danger_text() })).child(self.pin_err.clone()))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap(u(8.))
                                .when(self.store.read(cx).prefs().app_lock_hello, |d| {
                                    d.child(crate::ui::action_button_compact("pin-hello", "Windows Hello", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, window, cx| {
                                        let hwnd = crate::security::window_hwnd(window);
                                        this.unlock_hidden_with_hello(hwnd, cx);
                                    })))
                                })
                                .child(crate::ui::action_button_compact("pin-cancel", "Cancel", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.pin_open = false;
                                    this.pin_err.clear();
                                    cx.notify();
                                })))
                                .child(crate::ui::action_button_compact("pin-unlock", "Unlock", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.submit_pin(cx)))),
                        )
                )
        });
        let smart_modal = self.smart_open.then(|| {
            let existing = self.store.read(cx).prefs().library_options.dynamic_categories.clone();
            let editing_id = self.smart_edit_id;
            let live_q = self.smart_query.read(cx).text.trim().to_string();
            let live_status: (String, u32) = if live_q.is_empty() {
                let total_vis = {
                    let store = self.store.read(cx);
                    self.series[..self.library_len]
                        .iter()
                        .filter(|s| store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats))
                        .count()
                };
                (format!("All {total_vis} series"), theme::faint())
            } else if let Err(err) = options::validate_smart_query(&live_q) {
                (err, theme::danger_text())
            } else {
                let store = self.store.read(cx);
                let matched = self.series[..self.library_len]
                    .iter()
                    .filter(|s| store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats))
                    .filter(|s| options::matches_smart_query_ov(s, store.override_for(&s.source, s.url()), &live_q))
                    .count();
                let lbl = if matched == 1 {
                    "1 series matches".to_string()
                } else {
                    format!("{} series match", crate::stats::fmt_num(matched as u64))
                };
                (lbl, if matched > 0 { theme::accent_text() } else { theme::muted() })
            };
            let tokens: &[&str] = &[
                "status:ongoing",
                "status:completed",
                "genre:",
                "src:",
                "tracked:yes",
                "author:",
                "artist:",
                "&&",
                "||",
                "!",
            ];
            let r_sm = crate::design::resolved();
            crate::ui::modal_backdrop("smart-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.smart_open = false;
                    this.smart_edit_id = None;
                    this.smart_err.clear();
                    this.smart_name.update(cx, |i, cx| i.clear(cx));
                    this.smart_query.update(cx, |i, cx| i.clear(cx));
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell_frame("smart-dialog", 480.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(crate::ui::modal_header(
                            if editing_id.is_some() { "Edit smart category" } else { "Dynamic smart categories" },
                            "smart-header-close",
                            cx.listener(|this, _, _, cx| {
                                this.smart_open = false;
                                this.smart_edit_id = None;
                                this.smart_err.clear();
                                this.smart_name.update(cx, |i, cx| i.clear(cx));
                                this.smart_query.update(cx, |i, cx| i.clear(cx));
                                cx.notify();
                            }),
                        ))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Auto-populated shelves using Library query syntax."))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("NAME"))
                        .child(self.smart_name.clone())
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("QUERY"))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(crate::fonts::sans())
                                        .text_size(u(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(live_status.1))
                                        .child(live_status.0),
                                ),
                        )
                        .child(self.smart_query.clone())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(u(4.))
                                .children(tokens.iter().copied().enumerate().map(|(ti, tok)| {
                                    div()
                                        .id(("smart-tok", ti))
                                        .px(u(7.))
                                        .h(u(22.))
                                        .rounded(u(r_sm.radii.btn))
                                        .bg(theme::with_alpha(theme::text(), 0x0C))
                                        .when(r_sm.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(theme::with_alpha(theme::text(), 0x22))
                                        })
                                        .flex()
                                        .items_center()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(10.5))
                                        .text_color(rgb(theme::muted()))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                        .child(tok)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.smart_err.clear();
                                            this.smart_query.update(cx, |i, cx| {
                                                let cur = i.text.clone();
                                                let needs_space = !cur.is_empty()
                                                    && !cur.ends_with(|c: char| c.is_whitespace() || c == '(' || c == '!');
                                                let next = if needs_space {
                                                    format!("{cur} {tok}")
                                                } else {
                                                    format!("{cur}{tok}")
                                                };
                                                i.set_text(next, cx);
                                                i.focus(window, cx);
                                            });
                                            cx.notify();
                                        }))
                                })),
                        )
                        .when(!self.smart_err.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::danger_text())).child(self.smart_err.clone())))
                        .when(existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(u(14.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .text_size(u(12.5))
                                    .text_color(rgb(theme::muted()))
                                    .child("No smart categories yet. Enter a name and query above to create one."),
                            )
                        })
                        .when(!existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .relative()
                                    .pt(u(6.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .child(
                                        div()
                                            .id("smart-list")
                                            .track_scroll(&self.smart_scroll)
                                            .max_h(u(240.))
                                            .overflow_y_scroll()
                                            .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.smart_scroll.max_offset().y))))
                                            .flex()
                                            .flex_col()
                                            .gap(u(6.))
                                            .children(existing.into_iter().map(|dc| {
                                        let del_id = dc.id;
                                        let edit_id = dc.id;
                                        let edit_name = dc.name.clone();
                                        let edit_query = dc.query.clone();
                                        let is_editing = editing_id == Some(dc.id);
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(6.))
                                            .when(is_editing, |d| d.px(u(6.)).py(u(4.)).rounded(u(r_sm.radii.btn)).bg(theme::wash_rgba(theme::accent())))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(u(5.))
                                                            .min_w_0()
                                                            .child(
                                                                gpui::svg()
                                                                    .path("icons/sparkle.svg")
                                                                    .flex_none()
                                                                    .size(u(11.))
                                                                    .text_color(rgb(theme::accent_text())),
                                                            )
                                                            .child(div().min_w_0().truncate().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child(dc.name)),
                                                    )
                                                    .child(div().truncate().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(dc.query)),
                                            )
                                            .child(
                                                crate::ui::action_button_compact(
                                                    SharedString::from(format!("smart-edit-{edit_id}")),
                                                    "Edit",
                                                    if is_editing { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                                                )
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.smart_edit_id = Some(edit_id);
                                                    this.smart_err.clear();
                                                    let n = edit_name.clone();
                                                    let q = edit_query.clone();
                                                    this.smart_name.update(cx, |i, cx| {
                                                        i.set_text(n, cx);
                                                        i.focus(window, cx);
                                                    });
                                                    this.smart_query.update(cx, |i, cx| i.set_text(q, cx));
                                                    cx.notify();
                                                })),
                                            )
                                            .child({
                                                let key = format!("smart:{del_id}");
                                                let armed = self.confirm_item.as_deref() == Some(key.as_str());
                                                crate::ui::confirm_button_compact(SharedString::from(format!("smart-del-{del_id}")), "Delete", "Confirm?", armed).on_click(cx.listener(move |this, _, _, cx| {
                                                    if this.confirm_item.as_deref() != Some(key.as_str()) {
                                                        this.confirm_item = Some(key.clone());
                                                        let k_timer = key.clone();
                                                        this.confirm_item_task = Some(cx.spawn(async move |this, cx| {
                                                            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                                            let _ = this.update(cx, |this, cx| {
                                                                if this.confirm_item.as_deref() == Some(k_timer.as_str()) {
                                                                    this.confirm_item = None;
                                                                    this.confirm_item_task = None;
                                                                    cx.notify();
                                                                }
                                                            });
                                                        }));
                                                        cx.notify();
                                                        return;
                                                    }
                                                    this.confirm_item = None;
                                                    this.confirm_item_task = None;
                                                    this.store.update(cx, |s, cx| {
                                                        s.edit_prefs(cx, |p| {
                                                            p.library_options.dynamic_categories.retain(|x| x.id != del_id);
                                                            p.library_options.categories.remove(&(-del_id));
                                                        });
                                                    });
                                                    if this.dynamic_cat == Some(del_id) {
                                                        this.dynamic_cat = None;
                                                    }
                                                    if this.smart_edit_id == Some(del_id) {
                                                        this.smart_edit_id = None;
                                                        this.smart_name.update(cx, |i, cx| i.clear(cx));
                                                        this.smart_query.update(cx, |i, cx| i.clear(cx));
                                                    }
                                                    this.built_view = None;
                                                    this.relayout = true;
                                                    cx.notify();
                                                }))
                                            })
                                    })),
                                    )
                                    .child(crate::scrollbar("library-smart", self.smart_scroll.clone())),
                            )
                        })
                        .child(
                            div()
                                .pt(u(4.))
                                .flex()
                                .justify_end()
                                .gap(u(8.))
                                .child(crate::ui::action_button("smart-cancel", "Cancel", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.smart_open = false;
                                    this.smart_edit_id = None;
                                    this.smart_err.clear();
                                    this.smart_name.update(cx, |i, cx| i.clear(cx));
                                    this.smart_query.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                })))
                                .child(crate::ui::action_button(
                                    "smart-save",
                                    if editing_id.is_some() { "Save changes" } else { "Add category" },
                                    crate::ui::ButtonTone::Primary,
                                ).on_click(cx.listener(|this, _, _, cx| {
                                    this.save_smart_category(cx);
                                }))),
                        )
                )
        });
        let presets_modal = self.presets_open.then(|| {
            let existing = self.store.read(cx).prefs().library_options.presets.clone();
            crate::ui::modal_backdrop("presets-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.presets_open = false;
                    this.preset_err.clear();
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell_frame("presets-dialog", 440.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(crate::ui::modal_header(
                            "Saved view presets",
                            "presets-header-close",
                            cx.listener(|this, _, _, cx| {
                                this.presets_open = false;
                                this.preset_err.clear();
                                cx.notify();
                            }),
                        ))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Save the active search query, filters, sort order, and card layout/size as a reusable preset."))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("PRESET NAME"))
                        .child(self.preset_name.clone())
                        .when(!self.preset_err.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::danger_text())).child(self.preset_err.clone())))
                        .when(existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(u(14.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .text_size(u(12.5))
                                    .text_color(rgb(theme::muted()))
                                    .child("No saved view presets yet. Name the active view above to save it."),
                            )
                        })
                        .when(!existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .relative()
                                    .pt(u(6.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .child(
                                        div()
                                            .id("presets-list")
                                            .track_scroll(&self.presets_scroll)
                                            .max_h(u(260.))
                                            .overflow_y_scroll()
                                            .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.presets_scroll.max_offset().y))))
                                            .flex()
                                            .flex_col()
                                            .gap(u(6.))
                                            .children(existing.into_iter().map(|pr| {
                                        let del_id = pr.id;
                                        let apply_pr = pr.clone();
                                        let sort_kind = Sort::from_key(&pr.sort);
                                        let mut parts = vec![
                                            sort_kind.label().to_string(),
                                            sort_kind.directions()[usize::from(pr.reversed)].into(),
                                            Display::from_key(&pr.display).label().into(),
                                            CardSize::from_key(&pr.size).label().into(),
                                        ];
                                        if !pr.filter.is_empty() {
                                            let flt_labels: Vec<String> = pr
                                                .filter
                                                .split(',')
                                                .filter_map(|tok| {
                                                    let tok = tok.trim();
                                                    if tok.is_empty() {
                                                        return None;
                                                    }
                                                    let (neg, key) = tok.strip_prefix('-').map_or((false, tok), |r| (true, r));
                                                    let f = Filter::from_key(key);
                                                    if f == Filter::All {
                                                        return None;
                                                    }
                                                    Some(if neg { format!("Not {}", f.label()) } else { f.label().to_string() })
                                                })
                                                .collect();
                                            if !flt_labels.is_empty() {
                                                parts.push(flt_labels.join(", "));
                                            }
                                        }
                                        if pr.filter_or {
                                            parts.push("OR".into());
                                        }
                                        if !pr.tracker_statuses.is_empty() {
                                            let tr_names: Vec<&str> = pr
                                                .tracker_statuses
                                                .iter()
                                                .filter_map(|&b| match b {
                                                    1 => Some("Reading"),
                                                    2 => Some("Completed"),
                                                    3 => Some("On hold"),
                                                    4 => Some("Dropped"),
                                                    5 => Some("Plan to read"),
                                                    _ => None,
                                                })
                                                .collect();
                                            if !tr_names.is_empty() {
                                                parts.push(format!("Tracker: {}", tr_names.join(", ")));
                                            }
                                        }
                                        if !pr.query.is_empty() {
                                            parts.push(format!("\"{}\"", pr.query));
                                        }
                                        let summary = parts.join(" · ");
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(8.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(div().truncate().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child(pr.name))
                                                    .child(div().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(summary)),
                                            )
                                            .child(crate::ui::action_button_compact(SharedString::from(format!("preset-apply-{del_id}")), "Apply", crate::ui::ButtonTone::Primary).on_click(cx.listener(move |this, _, _, cx| {
                                                this.apply_preset(&apply_pr, cx);
                                                this.presets_open = false;
                                                cx.notify();
                                            })))
                                            .child({
                                                let key = format!("preset:{del_id}");
                                                let armed = self.confirm_item.as_deref() == Some(key.as_str());
                                                crate::ui::confirm_button_compact(SharedString::from(format!("preset-del-{del_id}")), "Delete", "Confirm?", armed).on_click(cx.listener(move |this, _, _, cx| {
                                                    if this.confirm_item.as_deref() != Some(key.as_str()) {
                                                        this.confirm_item = Some(key.clone());
                                                        let k_timer = key.clone();
                                                        this.confirm_item_task = Some(cx.spawn(async move |this, cx| {
                                                            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                                            let _ = this.update(cx, |this, cx| {
                                                                if this.confirm_item.as_deref() == Some(k_timer.as_str()) {
                                                                    this.confirm_item = None;
                                                                    this.confirm_item_task = None;
                                                                    cx.notify();
                                                                }
                                                            });
                                                        }));
                                                        cx.notify();
                                                        return;
                                                    }
                                                    this.confirm_item = None;
                                                    this.confirm_item_task = None;
                                                    this.store.update(cx, |s, cx| {
                                                        s.edit_prefs(cx, |p| p.library_options.presets.retain(|x| x.id != del_id));
                                                    });
                                                    cx.notify();
                                                }))
                                            })
                                    })),
                                    )
                                    .child(crate::scrollbar("library-presets", self.presets_scroll.clone())),
                            )
                        })
                        .child(
                            div()
                                .pt(u(4.))
                                .flex()
                                .justify_end()
                                .gap(u(8.))
                                .child(crate::ui::action_button("presets-cancel", "Cancel", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.presets_open = false;
                                    this.preset_err.clear();
                                    cx.notify();
                                })))
                                .child(crate::ui::action_button("presets-save", "Save current view", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                    this.save_view_preset(cx);
                                }))),
                        ),
                )
        });
        let this = cx.entity();
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let bulk_el = (!self.updates_page).then(|| self.bulk_bar(cx)).flatten();
        let (top_bulk, bot_bulk) = if top_strip { (bulk_el, None) } else { (None, bulk_el) };
        let top = self.list.logical_scroll_top();
        let top_ix = top.item_ix;
        let scrolled = top.item_ix != self.last_scroll.item_ix
            || (f32::from(top.offset_in_item - self.last_scroll.offset_in_item)).abs() > 4.;
        if scrolled {
            self.last_scroll = top;
            self.sort_open = false;
            self.display_open = false;
            self.filter_open = false;
            self.group_open = false;
            self.tools_open = false;
            self.close_updates_popovers();
            if !self.ac_matches.is_empty() {
                self.ac_matches.clear();
                self.ac_index = 0;
            }
        }
        let sticky_day = if self.updates_page && use_day_headers {
            if top_ix > 0 && !matches!(self.items.get(top_ix), Some(Item::LoadMoreUpdates(_))) {
                let day_idx = match self.items.get(top_ix) {
                    Some(Item::Day(di)) => (top.offset_in_item < px(-2.)).then_some(*di),
                    _ => (0..top_ix.min(self.items.len())).rev().find_map(|ix| match self.items.get(ix) {
                        Some(Item::Day(di)) => Some(*di),
                        _ => None,
                    }),
                };
                day_idx.and_then(|di| {
                    let d = self.drops.get(di)?;
                    let (sn, total_n, unread_n) = self.day_stats.get(&d.day).copied().unwrap_or((1, d.chapters.len(), d.chapters.len()));
                    Some(self.updates_day_header(d.at, sn, total_n, unread_n, true))
                })
            } else {
                None
            }
        } else {
            None
        };
        let undo_banner = (!self.updates_page && undo_count > 0).then(|| {
            let (undo_s, undo_e) = self.store.read(cx).history_undo_counts();
            let seq = self.store.read(cx).history_undo_gen();
            let bottom = if self.bulk_mode && !top_strip { 86. } else { 20. };
            div()
                .absolute()
                .left(u(20.))
                .bottom(u(bottom))
                .max_w(u(460.))
                .occlude()
                .child(crate::history_undo_banner("lib", self.store.clone(), undo_s, undo_e, seq))
        });
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .children(top_bulk)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pb(u(if self.bulk_mode && !top_strip { 84. } else { 24. }))
                    .child(list(self.list.clone(), move |ix, _window, cx| this.update(cx, |this, cx| this.item(ix, cx))).size_full())
                    .children(sticky_day.map(|bar| div().absolute().top_0().left_0().right_0().child(bar)))
                    .child(crate::scrollbar("library-list", self.list.clone()))
                    .children(bot_bulk)
                    .children(undo_banner),
            )
            .children(pin_modal)
            .children(smart_modal)
            .children(presets_modal)
            .children(self.dupes_modal(cx))
            .children(self.error_drawer(cx))
            .children(self.panel(cx))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use super::modals::duplicate_reason;
    use super::model::day_label_from_ymd;

    #[test]
    fn retry_only_replaces_errors_for_selected_series() {
        let mut errors = UpdateErrors::default();
        let a = ("a".into(), "/same".into());
        let b = ("b".into(), "/same".into());
        errors.messages.insert(a.clone(), "offline".into());
        errors.messages.insert(b.clone(), "missing".into());
        errors.begin(Some(&[a].into()));
        assert_eq!(errors.messages, [(b, "missing".into())].into());
        errors.begin(None);
        assert!(errors.messages.is_empty());
    }

    #[test]
    fn day_label_handles_invalid_and_extreme_ymd_strings() {
        assert_eq!(day_label_from_ymd("2025-11-16", 3), "SUN 16 NOV");
        assert_eq!(day_label_from_ymd("2025-00-01", 0), "THU 1 JAN");
        assert_eq!(day_label_from_ymd("2025-13-05", 6), "WED 5 DEC");
        assert_eq!(day_label_from_ymd("-0001-02-03", 1), "FRI 3 FEB");
        assert_eq!(day_label_from_ymd("", 0), "THU  JAN");
    }

    #[test]
    fn day_labels_name_the_weekday() {
        assert_eq!(day_label(0), "THU 1 JAN");
        assert_eq!(day_label(1_704_067_200_000), "MON 1 JAN");
        assert_eq!(day_label(1_731_715_200_000), "SAT 16 NOV");
    }

    #[test]
    fn filter_sort_display_and_size_round_trip_keys() {
        for f in Filter::ALL {
            assert_eq!(Filter::from_key(f.key()), f);
        }
        for s in Sort::ALL {
            assert_eq!(Sort::from_key(s.key()), s);
        }
        for d in Display::ALL {
            assert_eq!(Display::from_key(d.key()), d);
        }
        for sz in CardSize::ALL {
            assert_eq!(CardSize::from_key(sz.key()), sz);
        }
        assert_eq!(Filter::from_key("nope"), Filter::All);
        assert_eq!(Sort::from_key("nope"), Sort::LastRead);
        assert_eq!(Display::from_key("nope"), Display::Comfortable);
        assert_eq!(CardSize::from_key("nope"), CardSize::Normal);
    }

    #[test]
    fn has_archive_ext_detects_cbz_and_zip_case_insensitively() {
        assert!(has_archive_ext("series/vol1.cbz"));
        assert!(has_archive_ext("series/vol1.CBZ#page=3"));
        assert!(has_archive_ext("series/vol1.zip?raw=1"));
        assert!(!has_archive_ext("series/chapter1"));
        assert!(!has_archive_ext("series/cbz_notes.txt"));
    }

    #[test]
    fn duplicates_union_groups_by_title_and_tracker_id() {
        let mk = |src: &str, url: &str, title: &str, tid: i64, mid: i64| Series {
            source: src.into(),
            source_name: src.into(),
            manga: serde_json::json!({ "title": title, "url": url }),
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
            tracks: if tid > 0 { vec![crate::store::Track { tracker: tid, media_id: mid, ..Default::default() }] } else { vec![] },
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
        let list = vec![
            mk("s1", "/a", "Solo Leveling", 2, 105398),
            mk("s2", "/b", "Na Honjaman Level Up", 2, 105398), // different title, same AniList ID
            mk("s3", "/c", "Solo Leveling!", 0, 0),            // same title_key, no tracker
            mk("s4", "/d", "Unique Story", 2, 999),
        ];
        let ov_titles = vec![None, None, None, None];
        let groups = duplicate_indices_union(&list, &ov_titles);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], vec![0, 1, 2]);
        assert_eq!(duplicate_reason(&list, &ov_titles, &groups[0]), "title + tracker");
    }

    #[test]
    fn card_layout_metrics_tracks_variants_edges_and_panorama() {
        let mut r = (*crate::design::resolved()).clone();
        r.density_pad_scale = 1.;
        r.edge_style = crate::design::EdgeStyle::PureWash;
        let def_cards = crate::store::CardOptions::default();

        r.families.cards = crate::design::Variant::D;
        let (pad_d, border_d, cover_d, h_d, tall_d) = card_layout_metrics(200., Display::Comfortable, &def_cards, &r);
        assert_eq!((pad_d, border_d, cover_d), (6., 2., 186.));
        assert!((tall_d - (h_d + 12. + 2. + 64. + 22.)).abs() < 0.01);

        r.edge_style = crate::design::EdgeStyle::SolidFill;
        let (_, border_solid, _, _, _) = card_layout_metrics(200., Display::Comfortable, &def_cards, &r);
        assert_eq!(border_solid, 0.);

        r.edge_style = crate::design::EdgeStyle::PureWash;
        r.families.cards = crate::design::Variant::A;
        let (pad_a, border_a, cover_a, h_a, tall_a) = card_layout_metrics(200., Display::Comfortable, &def_cards, &r);
        assert_eq!((pad_a, border_a, cover_a), (0., 0., 200.));
        assert!((tall_a - (h_a + 74. + 22.)).abs() < 0.01);

        r.families.cards = crate::design::Variant::C;
        let (_, _, _, h_c, tall_c) = card_layout_metrics(200., Display::Comfortable, &def_cards, &r);
        assert!((tall_c - (h_c + 22.)).abs() < 0.01);

        let (_, _, cover_p, h_p, _) = card_layout_metrics(200., Display::Panorama, &def_cards, &r);
        assert!((h_p - cover_p * 0.65).abs() < 0.01);
        assert_eq!(crate::ui::series_card_cover_w(200., &r), cover_p);
        r.families.cards = crate::design::Variant::D;
        assert_eq!(crate::ui::series_card_cover_w(200., &r), cover_d);
        r.density_pad_scale = 7. / 6.;
        assert_eq!(crate::ui::series_card_cover_w(200., &r), 184.);

        let custom = crate::store::CardOptions {
            title_lines: 1,
            aspect: "1:1".into(),
            gap: "tight".into(),
            card_style: "scrim".into(),
            ..Default::default()
        };
        assert_eq!(custom.gap_px(), 10.);
        assert_eq!(custom.title_metrics(), (1, 18.));
        let (_, _, cover_s, h_s, tall_s) = card_layout_metrics(200., Display::Comfortable, &custom, &r);
        assert!((h_s - cover_s).abs() < 0.01);
        assert!((tall_s - (h_s + (22. * r.density_pad_scale).round())).abs() < 0.01);
    }

    #[test]
    fn failing_skips_after_three_non_404_errors() {
        let mut all = vec![];
        Failing::note(&mut all, "s1", "One", "/a", Some("timeout"));
        Failing::note(&mut all, "s1", "One", "/b", Some("HTTP error 404"));
        assert!(!Failing::skips(&mut all, "s1", "/c"), "404 resets streak");
        for u in ["/c", "/d", "/e"] {
            Failing::note(&mut all, "s1", "One", u, Some("HTTP error 503"));
        }
        assert!(Failing::skips(&mut all, "s1", "/f"));
        assert_eq!(all[0].failed, vec!["/c", "/d", "/e"]);
        assert_eq!(all[0].left, vec!["/f"]);
    }

    #[test]
    fn is_transient_rate_error_matches_rate_limit_not_numeric_ids() {
        assert!(is_transient_rate_error(crate::RATE_LIMITED));
        assert!(is_transient_rate_error("HTTP error 429"));
        assert!(is_transient_rate_error("HTTP error 503"));
        assert!(is_transient_rate_error("Too Many Requests"));
        assert!(is_transient_rate_error("Service Unavailable"));
        assert!(!is_transient_rate_error("Failed to fetch https://example.com/manga/429123"));
        assert!(!is_transient_rate_error("Corrupt payload: 5030 bytes"));
    }

    #[test]
    fn updates_view_round_trips_all_variants() {
        assert_eq!(UpdatesView::from_key(""), UpdatesView::Grouped);
        for v in [UpdatesView::Compact, UpdatesView::Cards, UpdatesView::Grouped, UpdatesView::Panorama] {
            assert_eq!(UpdatesView::from_key(v.key()), v, "round-trip failed for {v:?}");
        }
    }

    #[test]
    fn drop_open_target_picks_earliest_unread_by_number() {
        let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/c3", "chapterNumber": 3.0, "dateUpload": 300 }),
            serde_json::json!({ "url": "/c2", "chapterNumber": 2.0, "dateUpload": 200 }),
            serde_json::json!({ "url": "/c1", "chapterNumber": 1.0, "dateUpload": 100 }),
        ]);
        let read = [false, false, true];
        assert_eq!(drop_open_target(&s, &[0, 1, 2], &read), Some(1), "Ch. 2 unread comes before Ch. 3");
        let all_read = [true, true, true];
        assert_eq!(drop_open_target(&s, &[0, 1, 2], &all_read), Some(0), "newest overall when all read");
    }

    #[test]
    fn drop_display_chapter_picks_newest_unread_by_number() {
        let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/c3", "chapterNumber": 3.0, "dateUpload": 300 }),
            serde_json::json!({ "url": "/c2", "chapterNumber": 2.0, "dateUpload": 200 }),
            serde_json::json!({ "url": "/c1", "chapterNumber": 1.0, "dateUpload": 100 }),
        ]);
        let read = [false, false, true];
        assert_eq!(drop_display_chapter(&s, &[0, 1, 2], &read), Some(0), "Ch. 3 newest unread shown");
        let latest_read = [true, false, false];
        assert_eq!(drop_display_chapter(&s, &[0, 1, 2], &latest_read), Some(1), "Ch. 2 newest unread when Ch. 3 read");
        let all_read = [true, true, true];
        assert_eq!(drop_display_chapter(&s, &[0, 1, 2], &all_read), Some(0), "newest overall when all read");
    }
}

//! The library screen: continue reading, saved series with rich filters/display modes/bulk actions, and Updates.

mod options;
mod panels;
pub mod forecast;
pub(crate) use options::fuzzy_title_hit;
use options::{Filters, Group, autocomplete_candidates, matches_smart_query_ov, series_genres, tag_priority_score};
use crate::store::LibraryOptions;
use crate::browse::OpenManga;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover, cover_with_downloads, download_icon, grid};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::segmented::Segmented;
use crate::store::{Series, Store, ago, now_ms};
use crate::{pill, theme, u};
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

const PAD: f32 = crate::ui::PAGE_PAD;
const GAP: f32 = 20.;
/// Cap the combined feed after counting all releases today.
const UPDATES: usize = 500;
const CONTINUE_READING_SIZE: usize = 10;
/// Consecutive non-404/410 failures before a check skips the rest of a source.
const TRIES: usize = 3;
/// Cap back-catalog auto-downloads per series per check so a broken source cannot flood the queue.
const AUTO_DL_CAP: usize = 5;

#[derive(Clone)]
struct Failing {
    id: String,
    name: String,
    run: usize,
    error: String,
    failed: Vec<String>,
    left: Vec<String>,
}

impl Failing {
    fn skips(all: &mut [Failing], source: &str, url: &str) -> bool {
        let Some(f) = all.iter_mut().find(|f| f.id == source && f.run >= TRIES) else {
            return false;
        };
        f.left.push(url.into());
        true
    }

    fn note(all: &mut Vec<Failing>, id: &str, name: &str, url: &str, error: Option<&str>) {
        let i = all.iter().position(|f| f.id == id).unwrap_or_else(|| {
            all.push(Failing {
                id: id.into(),
                name: name.into(),
                run: 0,
                error: String::new(),
                failed: vec![],
                left: vec![],
            });
            all.len() - 1
        });
        match error {
            // A removed series says nothing about the site's health.
            Some(e) if !e.contains("HTTP error 404") && !e.contains("HTTP error 410") => {
                all[i].run += 1;
                all[i].error = e.into();
                all[i].failed.push(url.into());
            }
            _ => {
                all[i].run = 0;
                all[i].failed.clear();
            }
        }
    }
}

fn is_transient_rate_error(err: &str) -> bool {
    err == crate::RATE_LIMITED
        || err.contains("HTTP error 429")
        || err.contains("HTTP error 503")
        || err.contains("Too Many Requests")
        || err.contains("Service Unavailable")
}

/// Picks the earliest unread chapter by `(chapterNumber, dateUpload)` (or newest overall if all read).
fn drop_open_target(s: &Series, chapters: &[usize], read: &[bool]) -> Option<usize> {
    let key = |ci: usize| {
        let c = &s.chapters[ci];
        let num = crate::migrate::chapter_number(c).unwrap_or(f64::MAX);
        let at = c["dateUpload"].as_i64().unwrap_or(0);
        (num, at, ci)
    };
    chapters
        .iter()
        .copied()
        .filter(|&ci| !read.get(ci).copied().unwrap_or(false))
        .min_by(|&a, &b| {
            let (na, da, ia) = key(a);
            let (nb, db, ib) = key(b);
            na.total_cmp(&nb).then_with(|| da.cmp(&db)).then_with(|| ib.cmp(&ia))
        })
        .or_else(|| {
            chapters.iter().copied().max_by(|&a, &b| {
                let (na, da, ia) = key(a);
                let (nb, db, ib) = key(b);
                let na = if na == f64::MAX { -1. } else { na };
                let nb = if nb == f64::MAX { -1. } else { nb };
                da.cmp(&db).then_with(|| na.total_cmp(&nb)).then_with(|| ib.cmp(&ia))
            })
        })
}

pub struct Resume {
    pub source: Source,
    pub manga: Value,
    pub chapters: Arc<Vec<Value>>,
    pub index: usize,
    pub page: usize,
}

use crate::Source;

pub struct GoBrowse;

pub struct BulkMigrate(pub Vec<Series>);

#[derive(Clone)]
enum Item {
    Heading,
    Shelf,
    Controls,
    Empty,
    NoMatch,
    Row(usize),
    Line(usize),
    Day(usize),
    Drops(Vec<usize>),
    UpdateRow(usize),
    GroupedDrop(usize),
    GroupedSubRow(usize, usize),
    LoadMoreUpdates(usize),
}

const SCROLL_SETTLE: u8 = 2;

/// What to keep in view when opening a panel changes columns or series come/go.
struct Held {
    top: ListOffset,
    first: Option<Spot>,
    opened: Option<Spot>,
    width: f32,
    cols: usize,
    tall: Pixels,
}

#[derive(Clone, PartialEq, Eq)]
enum Spot {
    Day(usize),
    Card(SeriesKey),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    All,
    New,
    Unread,
    Started,
    Done,
    Orphaned,
    Downloaded,
    Tracked,
    Ongoing,
    Bookmarked,
    Categorized,
    Mature,
    Completed,
}

impl Filter {
    const ALL: [Filter; 13] = [
        Filter::All,
        Filter::New,
        Filter::Unread,
        Filter::Started,
        Filter::Done,
        Filter::Orphaned,
        Filter::Downloaded,
        Filter::Tracked,
        Filter::Ongoing,
        Filter::Bookmarked,
        Filter::Categorized,
        Filter::Mature,
        Filter::Completed,
    ];

    fn key(self) -> &'static str {
        match self {
            Filter::All => "",
            Filter::New => "new",
            Filter::Unread => "unread",
            Filter::Started => "started",
            Filter::Done => "done",
            Filter::Orphaned => "orphaned",
            Filter::Downloaded => "downloaded",
            Filter::Tracked => "tracked",
            Filter::Ongoing => "ongoing",
            Filter::Bookmarked => "bookmarked",
            Filter::Categorized => "categorized",
            Filter::Mature => "mature",
            Filter::Completed => "completed",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "new" => Filter::New,
            "unread" => Filter::Unread,
            "started" => Filter::Started,
            "done" => Filter::Done,
            "orphaned" => Filter::Orphaned,
            "downloaded" => Filter::Downloaded,
            "tracked" => Filter::Tracked,
            "ongoing" => Filter::Ongoing,
            "bookmarked" => Filter::Bookmarked,
            "categorized" => Filter::Categorized,
            "mature" => Filter::Mature,
            "completed" => Filter::Completed,
            _ => Filter::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::New => "New",
            Filter::Unread => "Unread",
            Filter::Started => "Started",
            Filter::Done => "Caught up",
            Filter::Orphaned => "Orphaned",
            Filter::Downloaded => "Downloaded",
            Filter::Tracked => "Tracked",
            Filter::Ongoing => "Ongoing",
            Filter::Bookmarked => "Bookmarked",
            Filter::Categorized => "In a category",
            Filter::Mature => "Mature",
            Filter::Completed => "Completed",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UpdatesFilter {
    All,
    Unread,
    Started,
    Downloaded,
    Bookmarked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UpdatesView {
    Compact,
    Cards,
    Grouped,
    Panorama,
}

impl UpdatesView {
    fn from_key(s: &str) -> Self {
        match s {
            "compact" => UpdatesView::Compact,
            "cards" => UpdatesView::Cards,
            "panorama" => UpdatesView::Panorama,
            _ => UpdatesView::Grouped,
        }
    }

    fn key(self) -> &'static str {
        match self {
            UpdatesView::Compact => "compact",
            UpdatesView::Cards => "cards",
            UpdatesView::Grouped => "grouped",
            UpdatesView::Panorama => "panorama",
        }
    }

    fn index(self) -> usize {
        match self {
            UpdatesView::Compact => 0,
            UpdatesView::Cards => 1,
            UpdatesView::Grouped => 2,
            UpdatesView::Panorama => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Display {
    Comfortable,
    Compact,
    Cover,
    Panorama,
    List,
}

impl Display {
    const ALL: [Display; 5] = [Display::Comfortable, Display::Compact, Display::Cover, Display::Panorama, Display::List];

    fn key(self) -> &'static str {
        match self {
            Display::Comfortable => "",
            Display::Compact => "compact",
            Display::Cover => "cover",
            Display::Panorama => "panorama",
            Display::List => "list",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "compact" => Display::Compact,
            "cover" => Display::Cover,
            "panorama" => Display::Panorama,
            "list" => Display::List,
            _ => Display::Comfortable,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Display::Comfortable => "Comfortable",
            Display::Compact => "Compact",
            Display::Cover => "Cover only",
            Display::Panorama => "Panorama",
            Display::List => "List",
        }
    }

    fn aspect(self) -> f32 {
        if self == Display::Panorama { 0.65 } else { CARD_H / CARD_W }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CardSize {
    Small,
    Normal,
    Large,
}

impl CardSize {
    const ALL: [CardSize; 3] = [CardSize::Small, CardSize::Normal, CardSize::Large];

    fn key(self) -> &'static str {
        match self {
            CardSize::Small => "small",
            CardSize::Normal => "",
            CardSize::Large => "large",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "small" => CardSize::Small,
            "large" => CardSize::Large,
            _ => CardSize::Normal,
        }
    }

    fn label(self) -> &'static str {
        match self {
            CardSize::Small => "Small",
            CardSize::Normal => "Normal",
            CardSize::Large => "Large",
        }
    }

    fn width(self) -> f32 {
        match self {
            CardSize::Small => 136.,
            CardSize::Normal => CARD_W,
            CardSize::Large => 206.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sort {
    LastRead,
    LatestChapter,
    DateAdded,
    MostNew,
    Unread,
    Title,
    Total,
    Checked,
    Fetched,
    TagPriority,
    Random,
}

impl Sort {
    fn key(self) -> &'static str {
        match self {
            Sort::LastRead => "",
            Sort::LatestChapter => "latest",
            Sort::DateAdded => "added",
            Sort::MostNew => "new",
            Sort::Unread => "unread",
            Sort::Total => "total",
            Sort::Checked => "checked",
            Sort::Fetched => "fetched",
            Sort::TagPriority => "tags",
            Sort::Random => "random",
            Sort::Title => "title",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "latest" => Sort::LatestChapter,
            "added" => Sort::DateAdded,
            "new" => Sort::MostNew,
            "unread" => Sort::Unread,
            "total" => Sort::Total,
            "checked" => Sort::Checked,
            "fetched" => Sort::Fetched,
            "tags" => Sort::TagPriority,
            "random" => Sort::Random,
            "title" => Sort::Title,
            _ => Sort::LastRead,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::LastRead => "Last read",
            Sort::LatestChapter => "Latest chapter",
            Sort::DateAdded => "Date added",
            Sort::MostNew => "New chapters",
            Sort::Unread => "Unread count",
            Sort::Total => "Total chapters",
            Sort::Checked => "Last checked",
            Sort::Fetched => "Fetch date",
            Sort::TagPriority => "Tag priority",
            Sort::Random => "Random",
            Sort::Title => "Title",
        }
    }

    fn directions(self) -> [&'static str; 2] {
        match self {
            Sort::LastRead | Sort::LatestChapter | Sort::DateAdded | Sort::Checked | Sort::Fetched => ["Newest ↓", "Oldest ↑"],
            Sort::MostNew | Sort::Unread | Sort::Total | Sort::TagPriority => ["Most ↓", "Fewest ↑"],
            Sort::Random => ["Shuffle", "Reverse"],
            Sort::Title => ["A–Z ↑", "Z–A ↓"],
        }
    }

    const ALL: [Sort; 11] = [
        Sort::LastRead,
        Sort::LatestChapter,
        Sort::DateAdded,
        Sort::MostNew,
        Sort::Unread,
        Sort::Total,
        Sort::Checked,
        Sort::Fetched,
        Sort::TagPriority,
        Sort::Random,
        Sort::Title,
    ];
}

/// One series' chapters that came out on the same day.
struct Drop {
    at: i64,
    day: String,
    series: usize,
    chapters: Vec<usize>,
}

type UpdateTarget = (Source, Value, Arc<Vec<Value>>, bool);
type SeriesKey = (String, String);

fn load_update_errors(path: &std::path::Path) -> HashMap<SeriesKey, String> {
    let Ok(bytes) = std::fs::read(path) else {
        return HashMap::new();
    };
    let Ok(entries) = serde_json::from_slice::<Vec<(String, String, String)>>(&bytes) else {
        return HashMap::new();
    };
    entries.into_iter().map(|(s, u, m)| ((s, u), m)).collect()
}

#[derive(Default)]
struct UpdateErrors {
    messages: HashMap<SeriesKey, String>,
    open: bool,
}

impl UpdateErrors {
    fn begin(&mut self, only: Option<&BTreeSet<SeriesKey>>) {
        if let Some(keys) = only {
            self.messages.retain(|key, _| !keys.contains(key));
        } else {
            self.messages.clear();
        }
    }
}

pub struct Library {
    panels: panels::Panels,
    errors: UpdateErrors,
    error_rows: Arc<Vec<usize>>,
    errors_dirty: bool,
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
    dial: Entity<crate::dial::Dial>,
    dial_labels: Option<(Vec<String>, usize)>,
    cat_scroll: ScrollHandle,
    sort_open: bool,
    sort_closed: Option<Instant>,
    display_open: bool,
    display_closed: Option<Instant>,
    filter_open: bool,
    filter_closed: Option<Instant>,
    bulk_mode: bool,
    selected: BTreeSet<(String, String)>,
    last_selected: Option<(String, String)>,
    bulk_cat_open: bool,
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
    dupe_indices: HashSet<usize>,
    local_cbz_indices: HashSet<usize>,
    tab_counts: (usize, HashMap<i64, usize>, Vec<usize>),
    _subs: Vec<Subscription>,
}

#[derive(PartialEq)]
struct ViewKey {
    category: Option<i64>,
    dynamic_cat: Option<i64>,
    filter: Filters,
    filter_or: bool,
    tracker_statuses: Vec<i64>,
    sort: Sort,
    reversed: bool,
    query: String,
    updates_filter: UpdatesFilter,
    updates_view: UpdatesView,
    show_hidden_cats: bool,
    show_dupes: bool,
    smart_query_active: String,
    dynamic_cats_key: Vec<(i64, String)>,
    tag_sort_key: String,
    updates_variant: crate::design::Variant,
}

impl Item {
    fn cards(&self, cols: usize) -> std::ops::Range<usize> {
        match self {
            Item::Row(r) => r * cols..(r + 1) * cols,
            Item::Line(i) => *i..*i + 1,
            _ => 0..0,
        }
    }

    fn spot(&self, lib: &Library) -> Option<Spot> {
        match self {
            Item::Day(i) => Some(Spot::Day(*i)),
            Item::Row(_) | Item::Line(_) => self
                .cards(lib.cols)
                .next()
                .and_then(|k| lib.shown.get(k))
                .map(|&si| Spot::Card(lib.key_of(si))),
            Item::Drops(v) => v
                .first()
                .and_then(|&di| lib.drops.get(di))
                .map(|d| Spot::Card(lib.key_of(d.series))),
            Item::UpdateRow(u_ix) => lib.updates.get(*u_ix).map(|&(si, _)| Spot::Card(lib.key_of(si))),
            Item::GroupedDrop(gi) => lib.grouped_drops.get(*gi).map(|(si, _, _, _)| Spot::Card(lib.key_of(*si))),
            Item::GroupedSubRow(gi, _) => lib.grouped_drops.get(*gi).map(|(si, _, _, _)| Spot::Card(lib.key_of(*si))),
            _ => None,
        }
    }

    fn holds(&self, spot: &Spot, lib: &Library) -> bool {
        match spot {
            Spot::Day(d) => matches!(self, Item::Day(i) if i == d),
            Spot::Card(target) => match self {
                Item::Row(_) | Item::Line(_) => self
                    .cards(lib.cols)
                    .any(|k| lib.shown.get(k).is_some_and(|&si| lib.key_of(si) == *target)),
                Item::Drops(v) => v
                    .iter()
                    .any(|&di| lib.drops.get(di).is_some_and(|d| lib.key_of(d.series) == *target)),
                Item::UpdateRow(u_ix) => lib
                    .updates
                    .get(*u_ix)
                    .is_some_and(|&(si, _)| lib.key_of(si) == *target),
                Item::GroupedDrop(gi) => lib
                    .grouped_drops
                    .get(*gi)
                    .is_some_and(|(si, _, _, _)| lib.key_of(*si) == *target),
                Item::GroupedSubRow(gi, _) => lib
                    .grouped_drops
                    .get(*gi)
                    .is_some_and(|(si, _, _, _)| lib.key_of(*si) == *target),
                _ => false,
            },
        }
    }
}

impl EventEmitter<OpenManga> for Library {}
impl EventEmitter<Resume> for Library {}
impl EventEmitter<GoBrowse> for Library {}
impl EventEmitter<BulkMigrate> for Library {}

/// Slides a sideways row of cards by one card. Dropping the task stops the slide.
pub(crate) fn page_shelf<V: 'static>(handle: ScrollHandle, dir: i32, cx: &mut Context<V>) -> Option<Task<()>> {
    const EPS: f32 = 1.0;
    const ANIMATION_DURATION: u64 = 16;

    let from = handle.offset().x;
    let max_x = handle.max_offset().x;
    let viewport_left = handle.bounds().left();
    let scrolled = -f32::from(from);
    let lefts = (0..handle.children_count())
        .filter_map(|ix| handle.bounds_for_item(ix))
        .map(|b| f32::from(b.left() - viewport_left));

    let target = if dir > 0 {
        lefts.clone().find(|l| *l > scrolled + EPS)
    } else {
        lefts.filter(|l| *l < scrolled - EPS).max_by(f32::total_cmp)
    };

    let target = target?;
    let to = px(-target).clamp(-max_x, px(0.));
    if f32::from(to - from).abs() < 0.5 {
        return None;
    }

    let y = handle.offset().y;
    let start = Instant::now();
    let duration = Duration::from_millis(280);

    Some(cx.spawn(async move |this, cx| {
        loop {
            let t = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
            let eased = 1. - (1. - t).powi(3);
            let x = from + (to - from) * eased;
            let alive = this
                .update(cx, |_, cx| {
                    handle.set_offset(point(x, y));
                    cx.notify();
                })
                .is_ok();
            if !alive || t >= 1. {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(ANIMATION_DURATION))
                .await;
        }
    }))
}

/// The arrow at one end of a sideways row, shown while the pointer is over the row's group.
pub(crate) fn shelf_arrow(
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
    left: bool,
    group: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .absolute()
        .when(left, |d| d.left(u(7.)))
        .when(!left, |d| d.right(u(7.)))
        .top_0()
        .bottom(u(6.))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .id(id)
                .size(u(28.))
                .rounded(u(crate::design::resolved().radii.pill))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .invisible()
                .group_hover(group, |s| s.visible())
                .hover(|s| s.bg(rgb(theme::surface())))
                .child(div().text_size(u(22.)).text_color(rgb(theme::text())).child(glyph))
                .on_click(on_click),
        )
}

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
                if matches!(ev, InputEvent::Blur | InputEvent::Submit) && !this.ac_matches.is_empty() {
                    this.ac_matches.clear();
                    this.ac_index = 0;
                    input.update(cx, |i, _| i.clear_on_escape = true);
                }
                cx.notify();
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
            i.secret = true;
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
            dial,
            dial_labels: None,
            cat_scroll: ScrollHandle::new(),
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
            updates_filter: UpdatesFilter::All,
            updates_view,
            updates_view_switch: Segmented::new(&["Compact", "Cards", "Grouped", "Panorama"], updates_view.index()),
            updates_cols: 1,
            drop_w: 0.,
            checking: None,
            cancel_update: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_menu_open: false,
            update_menu_closed: None,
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
            filter_open: false,
            filter_closed: None,
            bulk_mode: false,
            selected: BTreeSet::new(),
            last_selected: None,
            bulk_cat_open: false,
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
            dupe_indices: Default::default(),
            local_cbz_indices: Default::default(),
            tab_counts: (0, Default::default(), vec![]),
            _subs: subs,
        }
    }

    pub fn new_total(&self) -> usize {
        self.library_new_total
    }

    /// Contextual breadcrumb for the window titlebar (`#02 D`).
    pub fn breadcrumb_label(&self, cx: &App) -> String {
        if self.updates_page {
            return if self.today_count > 0 {
                format!("Updates · {} today", self.today_count)
            } else {
                "Updates".into()
            };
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

    fn key_of(&self, i: usize) -> (String, String) {
        let s = &self.series[i];
        (s.source.clone(), s.url().to_string())
    }

    fn is_selected(&self, i: usize) -> bool {
        let s = &self.series[i];
        self.selected.contains(&(s.source.clone(), s.url().to_string()))
    }

    /// Starts multi-select in Library from the right-click menu or `Ctrl`-click.
    pub fn pick_first(&mut self, key: SeriesKey, cx: &mut Context<Self>) {
        self.bulk_mode = true;
        self.selected.clear();
        self.selected.insert(key.clone());
        self.last_selected = Some(key);
        self.bulk_cat_open = false;
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    fn toggle_selected(&mut self, i: usize, shift: bool, cx: &mut Context<Self>) {
        let key = self.key_of(i);
        if shift
            && let Some(anchor) = &self.last_selected
            && let Some(a_pos) = self.shown.iter().position(|&idx| self.key_of(idx) == *anchor)
            && let Some(b_pos) = self.shown.iter().position(|&idx| idx == i)
        {
            let (lo, hi) = (a_pos.min(b_pos), a_pos.max(b_pos));
            for &idx in &self.shown[lo..=hi] {
                self.selected.insert(self.key_of(idx));
            }
            self.last_selected = Some(key);
            self.bulk_confirm = None;
            self.bulk_confirm_task = None;
            cx.notify();
            return;
        }
        if !self.selected.remove(&key) {
            self.selected.insert(key.clone());
        }
        self.last_selected = Some(key);
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    fn clear_bulk(&mut self, cx: &mut Context<Self>) {
        self.bulk_mode = false;
        self.selected.clear();
        self.last_selected = None;
        self.bulk_cat_open = false;
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    fn arm_bulk_confirm(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.bulk_confirm = Some(action);
        self.bulk_confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.bulk_confirm == Some(action) {
                    this.bulk_confirm = None;
                    this.bulk_confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn bulk_delete_downloads(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let jobs: Vec<(Source, String, Value)> = {
            let store = self.store.read(cx);
            let reg = self.registry.read(cx);
            let mut out = Vec::new();
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let src = reg.source_or_saved(&s.source, &s.source_name);
                let title = s.title().to_string();
                for ch in s.chapters.iter() {
                    out.push((reg.source_for_chapter(&src, ch), title.clone(), ch.clone()));
                }
            }
            out
        };
        self.clear_bulk(cx);
        if jobs.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().spawn(async move {
                for (src, title, ch) in jobs {
                    crate::downloads::delete(&src, &title, &ch);
                }
                crate::downloads::bump_disk_gen();
            }).await;
            store.update(cx, |s, cx| {
                s.bump_downloads_gen();
                cx.notify();
            });
        }).detach();
    }

    fn bulk_reset_info(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<(String, String)> = self.selected.iter().cloned().collect();
        self.store.update(cx, |store, cx| {
            for (src, url) in keys {
                store.set_override(&src, &url, crate::store::SeriesOverride::default(), cx);
            }
        });
        self.clear_bulk(cx);
    }

    fn bulk_mark(&mut self, read: bool, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let mut to_delete: Vec<(Source, String, Value)> = Vec::new();
        if read && self.store.read(cx).prefs().auto_delete_on_manual_mark {
            let store = self.store.read(cx);
            let reg = self.registry.read(cx);
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let title = s.title().to_string();
                for ch in s.visible().iter() {
                    if store.auto_delete_allowed(&s.source, s.url(), ch, true) {
                        let base = reg.source_or_saved(&s.source, &s.source_name);
                        let src = reg.source_for_chapter(&base, ch);
                        to_delete.push((src, title.clone(), ch.clone()));
                    }
                }
            }
        }
        self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                let urls: Vec<String> = s.chapter_keys_in(&s.visible());
                store.update(&src, &sname, &manga, cx, |s| {
                    s.mark_chapters(&urls, read, duplicates);
                });
            }
        });
        if !to_delete.is_empty() {
            let store = self.store.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().spawn(async move {
                    for (src, title, ch) in to_delete {
                        crate::downloads::delete(&src, &title, &ch);
                    }
                    crate::downloads::bump_disk_gen();
                }).await;
                store.update(cx, |s, cx| {
                    s.bump_downloads_gen();
                    cx.notify();
                });
            }).detach();
        }
        crate::sync::run(self.store.clone(), cx);
        self.clear_bulk(cx);
    }

    fn bulk_merge(&mut self, cx: &mut Context<Self>) {
        let ordered: Vec<(String, String)> = self
            .shown
            .iter()
            .map(|&i| self.key_of(i))
            .filter(|k| self.selected.contains(k))
            .collect();
        if ordered.len() < 2 {
            return;
        }
        let primary = ordered[0].clone();
        let secondaries = ordered[1..].to_vec();
        self.store.update(cx, |store, cx| {
            store.merge_series(&primary.0, &primary.1, &secondaries, cx);
        });
        self.clear_bulk(cx);
    }

    fn bulk_toggle_category(&mut self, cat_id: i64, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        self.store.update(cx, |store, cx| {
            let all_have = keys
                .iter()
                .filter_map(|(src, url)| store.get(src, url))
                .all(|s| s.categories.contains(&cat_id));
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                store.update(&src, &sname, &manga, cx, |s| {
                    if all_have {
                        s.categories.retain(|c| *c != cat_id);
                    } else if !s.categories.contains(&cat_id) {
                        s.categories.push(cat_id);
                    }
                });
            }
        });
        crate::sync::run(self.store.clone(), cx);
        cx.notify();
    }

    fn submit_pin(&mut self, cx: &mut Context<Self>) {
        if self.pin_err == "Verifying…" {
            return;
        }
        let entered = self.pin_input.read(cx).text.clone();
        let expected = self.store.read(cx).prefs().privacy_pin_hash.clone();
        self.pin_err = "Verifying…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (ok, upgraded) = cx
                .background_executor()
                .spawn(async move {
                    let (ok, needs_rehash) = crate::store::verify_pin(&entered, &expected);
                    let upgraded = (ok && needs_rehash).then(|| crate::security::try_pin_hash(&entered).ok()).flatten();
                    (ok, upgraded)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.pin_open {
                    return;
                }
                if ok {
                    if let Some(hash) = upgraded {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash = hash));
                    }
                    this.pin_open = false;
                    this.pin_err.clear();
                    this.pin_input.update(cx, |i, cx| i.clear(cx));
                    this.show_hidden_cats = true;
                    this.data_gen += 1;
                    this.relayout = true;
                } else {
                    this.pin_err = "Incorrect PIN.".into();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unlock_hidden_with_hello(&mut self, hwnd: Option<isize>, cx: &mut Context<Self>) {
        self.pin_err = "Waiting for Windows Hello…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::security::verify_windows_hello("Unlock hidden categories in KuroYomi", hwnd)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    crate::security::HelloResult::Verified => {
                        this.pin_open = false;
                        this.pin_err.clear();
                        this.pin_input.update(cx, |i, cx| i.clear(cx));
                        this.show_hidden_cats = true;
                        this.data_gen += 1;
                        this.relayout = true;
                    }
                    crate::security::HelloResult::Cancelled => this.pin_err.clear(),
                    crate::security::HelloResult::Failed(msg) => this.pin_err = msg,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_hidden_cats(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.show_hidden_cats {
            self.show_hidden_cats = false;
            self.clear_bulk(cx);
            self.data_gen += 1;
            self.relayout = true;
            return cx.notify();
        }
        if !self.store.read(cx).prefs().privacy_pin_hash.is_empty() {
            self.pin_open = true;
            self.pin_err.clear();
            if let Some(w) = window {
                self.pin_input.update(cx, |i, cx| i.focus(w, cx));
            }
            cx.notify();
        } else {
            self.show_hidden_cats = true;
            self.data_gen += 1;
            self.relayout = true;
            cx.notify();
        }
    }

    fn bulk_download(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let jobs: Vec<crate::downloads::Job> = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            keys.iter()
                .filter_map(|(src, url)| store.get(src, url))
                .filter(|s| s.in_library && store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats))
                .flat_map(|s| {
                    let base = registry.source_or_saved(&s.source, &s.source_name);
                    let list = s.visible();
                    let flags = s.read_flags(&list);
                    let title = s.title().to_string();
                    list.into_iter()
                        .zip(flags)
                        .filter(|(_, read)| !*read)
                        .rev()
                        .filter_map(move |(chapter, _)| {
                            let source = registry.source_for_chapter(&base, &chapter);
                            if !source.installed {
                                return None;
                            }
                            Some(crate::downloads::Job {
                                source,
                                title: title.clone(),
                                manga: s.manga.clone(),
                                chapter,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        if !jobs.is_empty() {
            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
        }
        self.clear_bulk(cx);
    }

    fn bulk_update(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        self.clear_bulk(cx);
        self.run_check_inner(Some(keys), false, None, true, cx);
    }

    fn bulk_migrate(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let show_hidden = self.show_hidden_cats;
        let list: Vec<Series> = {
            let store = self.store.read(cx);
            keys.iter()
                .filter_map(|(src, url)| store.get(src, url))
                .filter(|s| s.in_library && store.is_visible(crate::store::Area::Library, s, show_hidden))
                .cloned()
                .collect()
        };
        self.clear_bulk(cx);
        if !list.is_empty() {
            cx.emit(BulkMigrate(list));
        }
    }

    fn bulk_remove(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<(String, String)> = self.selected.iter().cloned().collect();
        self.store.update(cx, |store, cx| {
            store.remove_many_from_library(&keys, cx);
        });
        crate::sync::run(self.store.clone(), cx);
        self.clear_bulk(cx);
    }

    fn open_random(&mut self, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        let mut buf = [0u8; 8];
        let _ = getrandom::fill(&mut buf);
        let pick = self.shown[(u64::from_le_bytes(buf) as usize) % self.shown.len()];
        self.open(pick, cx);
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let _ = self.filter.cycle(filter);
        self.held = None;
        self.save_view(cx);
    }

    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.reversed &= self.sort == sort;
        self.sort = sort;
        self.sort_open = false;
        self.relayout = true;
        if sort == Sort::Random {
            self.shuffle = now_ms();
            self.built_view = None;
        }
        self.save_view(cx);
    }

    fn set_display(&mut self, display: Display, cx: &mut Context<Self>) {
        self.display = display;
        self.save_view(cx);
    }

    fn set_card_size(&mut self, size: CardSize, cx: &mut Context<Self>) {
        self.card_size = size;
        self.cards.columns = 0;
        self.save_view(cx);
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.locked = locked;
        if !locked {
            self.maybe_launch_check(cx);
        }
    }

    pub fn set_updates_page(&mut self, on: bool) {
        if self.updates_page && !on {
            self.updates_limit = UPDATES;
        }
        self.preserve_updates_scroll = false;
        self.updates_page = on;
    }

    fn maybe_launch_check(&mut self, cx: &mut Context<Self>) {
        if self.locked || self.launch_checked || !self.registry.read(cx).ready {
            return;
        }
        self.launch_checked = true;
        if !self.store.read(cx).prefs().launch_check_off && crate::demo().is_none() {
            self.refresh_scheduled(cx);
        }
    }

    pub fn refresh_scheduled(&mut self, cx: &mut Context<Self>) {
        if self.last_auto_attempt.is_some_and(|t| t.elapsed() < Duration::from_secs(15 * 60)) {
            return;
        }
        self.last_auto_attempt = Some(Instant::now());
        self.run_check(None, true, cx);
    }

    pub fn checking(&self) -> Option<(usize, usize)> {
        self.checking
    }

    pub fn stop_updating(&mut self, cx: &mut Context<Self>) {
        self.cancel_updates(cx);
    }

    pub fn cancel_updates(&mut self, cx: &mut Context<Self>) {
        self.cancel_update.store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn update_category(&mut self, cat_id: i64, cx: &mut Context<Self>) {
        self.update_menu_open = false;
        let keys: BTreeSet<SeriesKey> = self.series[..self.library_len]
            .iter()
            .filter(|s| s.categories.contains(&cat_id) && s.source != crate::local::SOURCE_ID)
            .map(|s| (s.source.clone(), s.url().to_string()))
            .collect();
        if !keys.is_empty() {
            self.run_check_inner(Some(keys), false, None, true, cx);
        } else {
            cx.notify();
        }
    }

    fn update_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.checking.is_some();
        let open = self.update_menu_open;
        let cats: Vec<(i64, String, usize)> = self
            .shelves
            .iter()
            .map(|c| {
                let n = self.series[..self.library_len]
                    .iter()
                    .filter(|s| s.categories.contains(&c.id) && s.source != crate::local::SOURCE_ID)
                    .count();
                (c.id, c.name.clone(), n)
            })
            .collect();
        let total = self.series[..self.library_len]
            .iter()
            .filter(|s| s.source != crate::local::SOURCE_ID)
            .count();
        let menu = open.then(|| {
            let r_m = crate::design::resolved();
            crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("update-picker-menu")
                    .occlude()
                    .w(u(240.))
                    .max_h(u(320.))
                    .overflow_y_scroll()
                    .p(u(6.))
                    .rounded(u(r_m.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_m,
            )
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(
                    div()
                        .id("upd-full")
                        .px(u(10.))
                        .py(u(8.))
                        .rounded(u(r_m.radii.btn))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(u(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child("Full library")
                        .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(total.to_string()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_menu_open = false;
                            this.check_for_updates(cx);
                        })),
                )
                .when(!cats.is_empty(), |d| d.child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule()))))
                .children(cats.into_iter().map(|(id, name, n)| {
                    div()
                        .id(("upd-cat", id as usize))
                        .px(u(10.))
                        .py(u(7.))
                        .rounded(u(r_m.radii.btn))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(u(13.))
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(div().truncate().child(name))
                        .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(n.to_string()))
                        .on_click(cx.listener(move |this, _, _, cx| this.update_category(id, cx)))
                }))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.update_menu_open = false;
                    this.update_menu_closed = Some(Instant::now());
                    cx.notify();
                }))
        });
        div()
            .relative()
            .flex()
            .items_center()
            .gap(u(6.))
            .when(busy, |d| {
                d.child(
                    crate::ui::action_button_compact("upd-stop", "Stop", crate::ui::ButtonTone::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_updates(cx))),
                )
            })
            .when(!busy, |d| {
                d.child(
                    crate::ui::action_button_compact("upd-menu-btn", "Update", if open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                        .gap(u(4.))
                        .child(
                            gpui::svg()
                                .path("icons/chevron.svg")
                                .flex_none()
                                .size(u(11.))
                                .text_color(rgb(if open { theme::accent_text() } else { theme::muted() })),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let just_closed = this.update_menu_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                            this.skipped_open = false;
                            this.update_menu_open = !this.update_menu_open && !just_closed;
                            cx.notify();
                        })),
                )
                .children(menu.map(|m| {
                    let panel = gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(m);
                    div().absolute().left_0().top(u(36.)).child(gpui::deferred(panel).with_priority(3))
                }))
            })
            .into_any_element()
    }

    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.check_targets(None, cx);
    }

    fn check_targets(&mut self, only: Option<BTreeSet<(String, String)>>, cx: &mut Context<Self>) {
        self.run_check(only, false, cx);
    }

    fn save_update_errors(&self) {
        let path = self.errors_path.clone();
        let rev = self.errors_save_rev.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let rev_arc = self.errors_save_rev.clone();
        let lock = self.errors_save_lock.clone();
        let entries: Vec<(String, String, String)> = self
            .errors
            .messages
            .iter()
            .map(|((s, u), m)| (s.clone(), u.clone(), m.clone()))
            .collect();
        crate::store::spawn_bg("save-update-errors", move || {
            let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if rev != rev_arc.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            if entries.is_empty() {
                let _ = std::fs::remove_file(&path);
            } else if let Ok(bytes) = serde_json::to_vec(&entries) {
                let _ = crate::fs_util::atomic_write(&path, &bytes);
            }
        });
    }

    fn run_check(&mut self, only: Option<BTreeSet<SeriesKey>>, automatic: bool, cx: &mut Context<Self>) {
        let respect_pauses = only.is_none();
        self.run_check_inner(only, automatic, None, respect_pauses, cx);
    }

    fn retry_skipped(&mut self, failing: Failing, cx: &mut Context<Self>) {
        let keys: BTreeSet<SeriesKey> = failing
            .left
            .iter()
            .chain(&failing.failed)
            .map(|u| (failing.id.clone(), u.clone()))
            .collect();
        self.run_check_inner(Some(keys), false, Some(failing), true, cx);
    }

    fn run_check_inner(
        &mut self,
        only: Option<BTreeSet<SeriesKey>>,
        automatic: bool,
        retry: Option<Failing>,
        respect_pauses: bool,
        cx: &mut Context<Self>,
    ) {
        if self.checking.is_some() {
            return;
        }
        self.skipped_open = false;
        self.update_menu_open = false;
        let today = crate::manga::local_day(now_ms());
        let full = only.is_none();
        let mut smart_skipped = 0usize;
        let mut targets: Vec<UpdateTarget> = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            let base: Vec<&Series> = match &only {
                Some(keys) => keys.iter().filter_map(|(src, url)| store.get(src, url)).collect(),
                None => store.all_series().iter().map(Arc::as_ref).collect(),
            };
            let mut out = Vec::new();
            for s in base {
                if !s.in_library || s.source == crate::local::SOURCE_ID {
                    continue;
                }
                if only.is_none()
                    && (!store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats)
                        || !store.should_update_series(s))
                {
                    continue;
                }
                if respect_pauses && store.prefs().pauses(s) {
                    continue;
                }
                if automatic
                    && store.prefs().smart_updates
                    && forecast::predict_local(
                        store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
                        &s.visible(),
                        today,
                    )
                    .is_some_and(|f| f.due > today)
                {
                    smart_skipped += 1;
                    continue;
                }
                let eff_status = store.effective_status(&s.source, s.url(), s.manga["status"].as_i64());
                let details = !matches!(eff_status, Some(2 | 4 | 5)) && s.stats().caught_up;
                out.push((registry.source_or_saved(&s.source, &s.source_name), s.manga.clone(), s.chapters.clone(), details));
            }
            out
        };
        self.smart_skipped = if automatic { smart_skipped } else { 0 };
        if let Some(ref r) = retry {
            // Try the series that previously failed last so unreached healthy ones finish first.
            let failed_set: HashSet<&str> = r.failed.iter().map(String::as_str).collect();
            targets.sort_by_key(|(_, m, _, _)| failed_set.contains(m["url"].as_str().unwrap_or_default()));
        }
        if targets.is_empty() {
            if let Some(r) = retry {
                self.skipped.retain(|f| f.id != r.id);
            }
            cx.notify();
            return;
        }
        self.errors.begin(only.as_ref());
        self.save_update_errors();
        self.errors_dirty = true;
        let total = targets.len();
        self.cancel_update.store(false, std::sync::atomic::Ordering::Relaxed);
        let cancel_flag = self.cancel_update.clone();
        self.checking = Some((0, total));
        cx.notify();
        // Run up to 4 sources in parallel while keeping each individual source strictly sequential.
        let mut by_source: HashMap<String, Vec<UpdateTarget>> = std::collections::HashMap::new();
        for t in targets {
            by_source.entry(t.0.id.clone()).or_default().push(t);
        }
        // Start with the largest sources first (Mihon v0.21.3) so long queues finish sooner.
        let mut batches: Vec<Vec<UpdateTarget>> = by_source.into_values().collect();
        batches.sort_by_key(|b| std::cmp::Reverse(b.len()));
        let queues: Arc<std::sync::Mutex<std::collections::VecDeque<Vec<UpdateTarget>>>> =
            Arc::new(std::sync::Mutex::new(batches.into()));
        let done_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let reached_any = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let failing_all: Arc<std::sync::Mutex<Vec<Failing>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let last_notify = Arc::new(std::sync::Mutex::new(Instant::now()));
        let checked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let workers = queues.lock().unwrap_or_else(|e| e.into_inner()).len().clamp(1, 4);
        let is_retry = retry.is_some();
        cx.spawn(async move |this, cx| {
            let mut tasks = Vec::with_capacity(workers);
            for _ in 0..workers {
                let (this, queues, done_count, last_notify) = (this.clone(), queues.clone(), done_count.clone(), last_notify.clone());
                let (reached_any, failing_all, checked, cancel_flag) = (reached_any.clone(), failing_all.clone(), checked.clone(), cancel_flag.clone());
                let mut cx = cx.clone();
                tasks.push(async move {
                    loop {
                        if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                        let batch = queues.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(batch) = batch else { break };
                        for (idx_in_batch, (source, manga, existing_chapters, details)) in batch.into_iter().enumerate() {
                            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            let url = manga["url"].as_str().unwrap_or_default().to_string();
                            // Re-check pause state mid-run in case the user paused this source or category.
                            let still_wanted = this
                                .update(&mut cx, |this, cx| {
                                    let store = this.store.read(cx);
                                    store.get(&source.id, &url).is_some_and(|s| !respect_pauses || !store.prefs().pauses(s))
                                })
                                .unwrap_or(false);
                            if !still_wanted {
                                let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                let _ = this.update(&mut cx, |this, _| this.checking = Some((done, total)));
                                continue;
                            }
                            let skipped_now = if full || is_retry {
                                let mut f = failing_all.lock().unwrap_or_else(|e| e.into_inner());
                                Failing::skips(&mut f, &source.id, &url)
                            } else {
                                false
                            };
                            if skipped_now {
                                let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                                let _ = this.update(&mut cx, |this, _| this.checking = Some((done, total)));
                                continue;
                            }
                            if idx_in_batch > 0 && source.id != crate::local::SOURCE_ID {
                                cx.background_executor().timer(Duration::from_millis(200)).await;
                            }
                            let existing_status = manga["status"].as_i64();
                            let result = if source.installed {
                                let mut attempt = 0u8;
                                loop {
                                    let call_res = source
                                        .call(
                                            &mut cx,
                                            "update",
                                            json!({
                                                "manga": manga,
                                                "chapters": existing_chapters.as_slice(),
                                                "needsDetails": details
                                            }),
                                        )
                                        .await
                                        .and_then(|mut v| {
                                            let site_url = v["siteUrl"].as_str().map(str::to_string);
                                            let status = v["manga"]["status"]
                                                .as_i64()
                                                .filter(|&st| details && st > 0 && Some(st) != existing_status);
                                            match v["chapters"].take() {
                                                Value::Array(chapters) => Ok((chapters, site_url, status)),
                                                _ => Err("Source returned no chapter list".into()),
                                            }
                                        });
                                    match call_res {
                                        Err(ref e) if attempt < 2 && is_transient_rate_error(e) => {
                                            let delay_ms = if attempt == 0 { 600 } else { 1500 };
                                            attempt += 1;
                                            let mut waited = 0u64;
                                            while waited < delay_ms {
                                                if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                                    break;
                                                }
                                                cx.background_executor().timer(Duration::from_millis(100)).await;
                                                waited += 100;
                                            }
                                            if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                                break call_res;
                                            }
                                        }
                                        other => break other,
                                    }
                                }
                            } else {
                                Err("Source unavailable. Install its extension or migrate this series.".into())
                            };
                            let cancelled_now = cancel_flag.load(std::sync::atomic::Ordering::Relaxed);
                            if !cancelled_now && source.installed {
                                let mut f = failing_all.lock().unwrap_or_else(|e| e.into_inner());
                                Failing::note(&mut f, &source.id, &source.name, &url, result.as_ref().err().map(String::as_str));
                            }
                            let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                            let should_notify = {
                                let mut prev = last_notify.lock().unwrap_or_else(|e| e.into_inner());
                                if done == total || prev.elapsed() >= Duration::from_millis(250) {
                                    *prev = Instant::now();
                                    true
                                } else {
                                    false
                                }
                            };
                            if let Ok((chapters, site_url, new_status)) = result {
                                reached_any.store(true, std::sync::atomic::Ordering::Relaxed);
                                checked.lock().unwrap_or_else(|e| e.into_inner()).push(LibraryOptions::series_key(&source.id, &url));
                                let unchanged = new_status.is_none()
                                    && site_url.is_none()
                                    && (!details || manga.get("siteUrl").and_then(Value::as_str).is_none())
                                    && chapters.len() == existing_chapters.len()
                                    && chapters.iter().zip(existing_chapters.iter()).all(|(a, b)| {
                                        a["url"] == b["url"] && a["name"] == b["name"] && a["dateUpload"] == b["dateUpload"]
                                    });
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if should_notify {
                                        cx.notify();
                                    }
                                    if !unchanged {
                                        let new = this.store.update(cx, |store, cx| {
                                            if store.get(&source.id, &url).is_none() {
                                                return vec![];
                                            }
                                            let site_opt = if details {
                                                site_url.as_deref()
                                            } else {
                                                site_url.as_deref().or_else(|| manga["siteUrl"].as_str())
                                            };
                                            store.follow_rename(&source.id, &url, site_opt, &chapters, cx);
                                            let auto = store.get(&source.id, &url).is_some_and(|s| store.prefs().downloads(s));
                                            store.update(&source.id, &source.name, &manga, cx, |s| {
                                                if let Some(st) = new_status {
                                                    s.manga["status"] = json!(st);
                                                }
                                                let known: HashSet<String> = s
                                                    .chapters
                                                    .iter()
                                                    .filter(|c| {
                                                        c["_sourceId"]
                                                            .as_str()
                                                            .is_none_or(|x| x.is_empty() || x == source.id)
                                                    })
                                                    .filter_map(|c| c["url"].as_str().map(str::to_string))
                                                    .collect();
                                                let mut fresh: Vec<(usize, Value)> = if auto && s.in_library && !known.is_empty() {
                                                    chapters
                                                        .iter()
                                                        .enumerate()
                                                        .filter(|(_, c)| c["url"].as_str().is_some_and(|u| !known.contains(u)))
                                                        .map(|(ix, c)| (ix, c.clone()))
                                                        .collect()
                                                } else {
                                                    vec![]
                                                };
                                                let merged = crate::store::Store::merge_refreshed_chapters(&source.id, &s.chapters, chapters);
                                                s.chapters = Arc::new(merged);
                                                if fresh.is_empty() {
                                                    return vec![];
                                                }
                                                fresh.sort_by(|(ia, a), (ib, b)| {
                                                    let da = a["dateUpload"].as_i64().unwrap_or(0);
                                                    let db = b["dateUpload"].as_i64().unwrap_or(0);
                                                    let na = crate::migrate::chapter_number(a).unwrap_or(-1.);
                                                    let nb = crate::migrate::chapter_number(b).unwrap_or(-1.);
                                                    db.cmp(&da)
                                                        .then_with(|| nb.total_cmp(&na))
                                                        .then_with(|| ia.cmp(ib))
                                                });
                                                let visible = s.visible();
                                                let mut picked: Vec<Value> = fresh
                                                    .into_iter()
                                                    .map(|(_, c)| c)
                                                    .filter(|c: &Value| {
                                                        let c_scan = crate::store::scanlator(c);
                                                        visible.iter().any(|v| {
                                                            v["url"] == c["url"]
                                                                && crate::store::scanlator(v) == c_scan
                                                                && v["_sourceId"].as_str().filter(|x| !x.is_empty()).unwrap_or(&source.id) == source.id
                                                        })
                                                    })
                                                    .take(AUTO_DL_CAP)
                                                    .collect();
                                                picked.reverse();
                                                picked
                                            })
                                        });
                                        if !new.is_empty() {
                                            let title = manga["title"].as_str().unwrap_or_default().to_string();
                                            let reg = this.registry.read(cx);
                                            let jobs: Vec<_> = new
                                                .into_iter()
                                                .filter_map(|chapter| {
                                                    let ch_src = reg.source_for_chapter(&source, &chapter);
                                                    ch_src.installed.then(|| crate::downloads::Job {
                                                        source: ch_src,
                                                        title: title.clone(),
                                                        manga: manga.clone(),
                                                        chapter,
                                                    })
                                                })
                                                .collect();
                                            if !jobs.is_empty() {
                                                crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                            }
                                        }
                                    }
                                });
                            } else if let Err(message) = result {
                                let _ = this.update(&mut cx, |this, cx| {
                                    this.checking = Some((done, total));
                                    if !cancelled_now && this.store.read(cx).in_library(&source.id, &url) {
                                        this.errors.messages.insert((source.id, url), message.chars().take(512).collect());
                                        this.save_update_errors();
                                        this.errors_dirty = true;
                                    }
                                    if should_notify {
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    }
                });
            }
            futures::future::join_all(tasks).await;
            let _ = this.update(cx, |this, cx| {
                let keys = std::mem::take(&mut *checked.lock().unwrap_or_else(|e| e.into_inner()));
                let cancelled = cancel_flag.load(std::sync::atomic::Ordering::Relaxed);
                let reached = reached_any.load(std::sync::atomic::Ordering::Relaxed);
                let mut failing = std::mem::take(&mut *failing_all.lock().unwrap_or_else(|e| e.into_inner()));
                failing.retain(|f| f.run >= TRIES);
                match &retry {
                    Some(r) => {
                        if !cancelled && reached {
                            this.skipped.retain(|f| f.id != r.id);
                            this.skipped.extend(failing);
                        }
                    }
                    // If nothing was reached at all, the device is offline rather than every source being broken.
                    None if full && !cancelled => {
                        this.skipped = if reached { failing } else { vec![] };
                    }
                    None => {}
                }
                let now = now_ms();
                if !keys.is_empty() || (full && !cancelled && reached) {
                    this.store.update(cx, |store, cx| store.edit_prefs(cx, |p| {
                        if full && !cancelled && reached {
                            p.library_options.updated_at = now;
                            p.last_library_update = now;
                        }
                        for key in keys {
                            p.library_options.times.entry(key).or_default().checked = now;
                        }
                    }));
                }
                this.checking = None;
                this.cancel_update.store(false, std::sync::atomic::Ordering::Relaxed);
                cx.notify();
            });
        })
        .detach();
    }

    fn skipped_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.checking.is_some() {
            return None;
        }
        let store = self.store.read(cx);
        let area = if self.updates_page { crate::store::Area::Updates } else { crate::store::Area::Library };
        let shown: Vec<Failing> = self
            .skipped
            .iter()
            .filter(|f| !store.prefs().paused_sources.contains(&f.id) && !store.hides(area, &f.id))
            .cloned()
            .collect();
        if shown.is_empty() {
            return None;
        }
        let open = self.skipped_open;
        let lbl = if shown.len() == 1 {
            "1 skipped".to_string()
        } else {
            format!("{} skipped", shown.len())
        };
        let rows: Vec<_> = shown
            .into_iter()
            .enumerate()
            .map(|(i, f)| {
                let (id, name, error, left) = (f.id.clone(), f.name.clone(), f.error.clone(), f.left.len());
                let f_retry = f.clone();
                let r_row = crate::design::resolved();
                div()
                    .px(u(14.))
                    .py(u(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(rgb(theme::rule())))
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(div().text_size(u(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(format!("{name} was skipped")))
                    .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(if left == 0 {
                        "Failed 3 times in a row. Stopped checking this source.".to_string()
                    } else {
                        format!("Failed 3 times in a row. {left} series weren't checked.")
                    }))
                    .child(
                        div()
                            .px(u(8.))
                            .py(u(6.))
                            .rounded(u(r_row.radii.btn))
                            .bg(rgb(theme::bg()))
                            .font_family(crate::fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::danger_text()))
                            .child(error),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(6.))
                            .child(
                                crate::ui::action_button_compact(("skip-retry", i), "Try again", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.skipped_open = false;
                                        this.retry_skipped(f_retry.clone(), cx);
                                    })),
                            )
                            .child(
                                crate::ui::action_button_compact(("skip-pause", i), format!("Pause {name}"), crate::ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.skipped_open = false;
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| crate::store::flip(&mut p.paused_sources, id.clone())));
                                        cx.notify();
                                    })),
                            ),
                    )
            })
            .collect();
        let panel = open.then(|| {
            let r_sk = crate::design::resolved();
            let box_el = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("skipped-menu")
                    .w(u(320.))
                    .max_h(u(380.))
                    .overflow_y_scroll()
                    .rounded(u(r_sk.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg()
                    .occlude(),
                &r_sk,
            )
            .children(rows)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.skipped_open = false;
                this.skipped_closed = Some(Instant::now());
                cx.notify();
            }));
            gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(box_el)).with_priority(3)
        });
        Some(
            div()
                .relative()
                .child(
                    crate::ui::action_button_compact("skipped-btn", lbl, crate::ui::ButtonTone::Danger)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let just_closed = this.skipped_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                            this.update_menu_open = false;
                            this.skipped_open = !this.skipped_open && !just_closed;
                            cx.notify();
                        })),
                )
                .children(panel.map(|p| div().absolute().right_0().top(u(34.)).child(p)))
                .into_any_element(),
        )
    }

    fn resume(&mut self, ix: usize, chapter: Option<usize>, cx: &mut Context<Self>) {
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        let target = match chapter {
            Some(c) => Some((c, 0)),
            None => self.store.read(cx).get(&s.source, s.url()).and_then(|full| full.resume_at(&s.chapters)),
        };
        let Some((index, page)) = target.filter(|_| !s.chapters.is_empty() && source.installed) else {
            return cx.emit(OpenManga { source, manga: s.manga.clone() });
        };
        cx.emit(Resume { source, manga: s.manga.clone(), chapters: s.chapters.clone(), index, page });
    }

    /// Remembers the top visible row and the opened card before opening the panel or reflowing.
    fn hold(&mut self, opened: Option<usize>) {
        if self.items.is_empty() {
            return;
        }
        let top = self.list.logical_scroll_top();
        let bottom = self.list.viewport_bounds().bottom();
        let seen = (top.item_ix..self.items.len())
            .take_while(|&ix| self.list.bounds_for_item(ix).is_some_and(|b| b.top() < bottom));
        let opened_spot = opened.and_then(|s_ix| {
            let key = self.key_of(s_ix);
            let target = Spot::Card(key);
            seen.into_iter().any(|ix| self.items[ix].holds(&target, self)).then_some(target)
        });
        let first = self.items.get(top.item_ix).and_then(|i| i.spot(self));
        self.held = Some(Held { top, first, opened: opened_spot, width: self.width, cols: self.cols, tall: self.tall });
        self.rest = Some(top);
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.hold(Some(ix));
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        cx.emit(OpenManga { source, manga: s.manga.clone() });
    }

    fn menu(&self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        if !self.updates_page && ix < self.library_len {
            crate::menu::show_with_select(source, s.manga.clone(), at, cx);
        } else {
            crate::menu::show(source, s.manga.clone(), None, at, cx);
        }
    }

    fn cover_of(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Arc<gpui::RenderImage>> {
        let s = &self.series[ix];
        let custom_cover = self.store.read(cx).override_cover(&s.source, s.url());
        if let Some(path) = custom_cover {
            let key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
            return self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |l: &mut Library| &mut l.covers, cx);
        }
        let source = self.registry.read(cx).source(&s.source);
        let url = s.manga["thumbnailUrl"].as_str().map(str::to_string);
        self.covers.get(&self.cache, source.map(Fetch::Cover), url.as_deref(), |l: &mut Library| &mut l.covers, cx)
    }

    pub fn dial_open(&self, cx: &App) -> bool {
        self.dial.read(cx).is_open()
    }

    pub fn close_all_overlays(&mut self, cx: &mut Context<Self>) {
        self.smart_open = false;
        self.smart_err.clear();
        self.presets_open = false;
        self.preset_err.clear();
        self.dupes_open = false;
        self.dupes_note.clear();
        self.pin_open = false;
        self.pin_err.clear();
        self.errors.open = false;
        self.panels.close();
        self.sort_open = false;
        self.display_open = false;
        self.filter_open = false;
        self.update_menu_open = false;
        self.skipped_open = false;
        self.bulk_cat_open = false;
        self.ac_matches.clear();
        self.ac_index = 0;
        self.search.update(cx, |i, _| i.clear_on_escape = true);
        self.clear_bulk(cx);
        cx.notify();
    }

    pub fn close_errors(&mut self, cx: &mut Context<Self>) -> bool {
        if self.smart_open {
            self.smart_open = false;
            self.smart_err.clear();
            cx.notify();
            return true;
        }
        if self.presets_open {
            self.presets_open = false;
            self.preset_err.clear();
            cx.notify();
            return true;
        }
        if self.dupes_open {
            self.dupes_open = false;
            self.dupes_note.clear();
            cx.notify();
            return true;
        }
        if self.pin_open {
            self.pin_open = false;
            self.pin_err.clear();
            cx.notify();
            return true;
        }
        if self.errors.open {
            self.errors.open = false;
            cx.notify();
            return true;
        }
        if self.panels.close() {
            cx.notify();
            return true;
        }
        if self.sort_open || self.display_open || self.filter_open || self.update_menu_open || self.skipped_open || self.bulk_cat_open {
            self.sort_open = false;
            self.display_open = false;
            self.filter_open = false;
            self.update_menu_open = false;
            self.skipped_open = false;
            self.bulk_cat_open = false;
            cx.notify();
            return true;
        }
        if !self.ac_matches.is_empty() {
            self.ac_matches.clear();
            self.ac_index = 0;
            self.search.update(cx, |i, _| i.clear_on_escape = true);
            cx.notify();
            return true;
        }
        if self.bulk_mode {
            self.clear_bulk(cx);
            return true;
        }
        false
    }

    fn save_smart_category(&mut self, cx: &mut Context<Self>) {
        let name = self.smart_name.read(cx).text.trim().to_string();
        let query = self.smart_query.read(cx).text.trim().to_string();
        if name.is_empty() || query.is_empty() {
            self.smart_err = "Enter both a name and a query.".into();
            return cx.notify();
        }
        if let Err(err) = options::validate_smart_query(&query) {
            self.smart_err = err;
            return cx.notify();
        }
        let lower = name.to_lowercase();
        if self.store.read(cx).prefs().library_options.dynamic_categories.iter().any(|x| x.name.to_lowercase() == lower) {
            self.smart_err = format!("A smart category named \"{name}\" already exists.");
            return cx.notify();
        }
        self.smart_err.clear();
        let mut created_id = 0;
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                let next_id = p.library_options.dynamic_categories.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                created_id = next_id;
                p.library_options.dynamic_categories.push(crate::store::DynamicCategory { id: next_id, name, query });
            });
        });
        self.smart_name.update(cx, |i, cx| i.clear(cx));
        self.smart_query.update(cx, |i, cx| i.clear(cx));
        self.category = None;
        self.dynamic_cat = Some(created_id);
        self.smart_open = false;
        self.held = None;
        self.relayout = true;
        cx.notify();
    }

    fn save_view_preset(&mut self, cx: &mut Context<Self>) {
        let name = self.preset_name.read(cx).text.trim().to_string();
        if name.is_empty() {
            self.preset_err = "Enter a preset name.".into();
            return cx.notify();
        }
        let lower = name.to_lowercase();
        if self.store.read(cx).prefs().library_options.presets.iter().any(|x| x.name.to_lowercase() == lower) {
            self.preset_err = format!("A preset named \"{name}\" already exists.");
            return cx.notify();
        }
        let smart_q = self.dynamic_cat.and_then(|id| {
            self.store.read(cx).prefs().library_options.dynamic_categories.iter().find(|d| d.id == id).map(|d| d.query.clone())
        });
        let combined_query = match (smart_q.as_deref(), self.query.trim()) {
            (Some(sq), "") => sq.to_string(),
            (Some(sq), q) => format!("({sq}) && ({q})"),
            (None, q) => q.to_string(),
        };
        if !combined_query.is_empty()
            && let Err(err) = options::validate_smart_query(&combined_query)
        {
            self.preset_err = err;
            return cx.notify();
        }
        let preset = crate::store::LibraryPreset {
            id: 0,
            name,
            sort: self.sort.key().into(),
            reversed: self.reversed,
            display: self.display.key().into(),
            size: self.card_size.key().into(),
            filter: self.filter_key(),
            filter_or: self.filter_or,
            tracker_statuses: self.tracker_statuses.clone(),
            query: combined_query,
        };
        self.preset_err.clear();
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                let next_id = p.library_options.presets.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                let mut pr = preset;
                pr.id = next_id;
                p.library_options.presets.push(pr);
            });
        });
        self.preset_name.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    /// Groups duplicates using union-find over normalized title keys (raw + override) AND shared tracker IDs.
    fn duplicate_groups(&self, cx: &App) -> Vec<(String, String, Vec<usize>)> {
        let n = self.library_len;
        let store = self.store.read(cx);
        let ov_titles: Vec<Option<String>> = self.series[..n]
            .iter()
            .map(|s| {
                store
                    .override_for(&s.source, s.url())
                    .map(|o| o.title.trim())
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
            })
            .collect();
        let groups = duplicate_indices_union(&self.series[..n], &ov_titles);
        let mut out: Vec<(String, String, Vec<usize>)> = groups
            .into_iter()
            .map(|indices| {
                let reason = duplicate_reason(&self.series[..n], &ov_titles, &indices);
                let first = &self.series[indices[0]];
                let disp = store.display_title(&first.source, first.url(), first.title());
                let key = Series::title_key(disp);
                let key = if key.is_empty() {
                    format!("id:{}:{}", first.source, first.url())
                } else {
                    format!("{key}:{}:{}", first.source, first.url())
                };
                (key, reason, indices)
            })
            .collect();
        out.sort_by(|a, b| {
            let sa = &self.series[a.2[0]];
            let sb = &self.series[b.2[0]];
            let ta = store.display_title(&sa.source, sa.url(), sa.title());
            let tb = store.display_title(&sb.source, sb.url(), sb.title());
            b.2.len().cmp(&a.2.len()).then_with(|| crate::chapter_num::natural_cmp(ta, tb))
        });
        out
    }

    fn dupes_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dupes_open {
            return None;
        }
        let groups = self.duplicate_groups(cx);
        let total_entries: usize = groups.iter().map(|(_, _, v)| v.len()).sum();
        let cat_names: HashMap<i64, String> = {
            let store = self.store.read(cx);
            let hidden = &store.prefs().hidden_categories;
            store
                .categories()
                .into_iter()
                .filter(|c| !store.hides_category(c.id) && (self.show_hidden_cats || !hidden.contains(&c.id)))
                .map(|c| (c.id, c.name))
                .collect()
        };
        let mut cards: Vec<AnyElement> = Vec::with_capacity(groups.len());
        for (gi, (norm_key, reason, indices)) in groups.iter().enumerate() {
            let entries: Vec<Series> = indices.iter().map(|&i| self.series[i].clone()).collect();
            let dl_counts: Vec<usize> = indices.iter().map(|&i| self.downloads_of(i)).collect();
            let installed_flags: Vec<bool> = {
                let reg = self.registry.read(cx);
                entries.iter().map(|s| reg.source_or_saved(&s.source, &s.source_name).installed).collect()
            };
            let best_idx = Store::best_duplicate_index(&entries, &|src_id| {
                entries.iter().position(|e| e.source == src_id).is_some_and(|p| installed_flags[p])
            }, &dl_counts);
            let default_keep = (entries[best_idx].source.clone(), entries[best_idx].url().to_string());
            let chosen_keep = self
                .dupes_keep
                .get(norm_key)
                .filter(|k| entries.iter().any(|e| e.source == k.0 && e.url() == k.1))
                .cloned()
                .unwrap_or(default_keep);
            let group_title = self
                .store
                .read(cx)
                .display_title(&entries[best_idx].source, entries[best_idx].url(), entries[best_idx].title())
                .to_string();
            let all_keys: Vec<(String, String)> = entries.iter().map(|e| (e.source.clone(), e.url().to_string())).collect();
            let keep_for_merge = chosen_keep.clone();
            let title_for_merge = group_title.clone();
            let mut rows = Vec::with_capacity(entries.len());
            for (ei, &si) in indices.iter().enumerate() {
                let s = &entries[ei];
                let entry_title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
                let key = (s.source.clone(), s.url().to_string());
                let is_kept = key == chosen_keep;
                let is_best = ei == best_idx;
                let is_installed = installed_flags[ei];
                let dl = dl_counts[ei];
                let read_n = s.read_flags(&s.chapters).into_iter().filter(|&r| r).count();
                let ch_n = s.chapters.len();
                let track_n = s.tracks.len();
                let cats_txt = if s.categories.is_empty() {
                    "No category".to_string()
                } else {
                    s.categories.iter().filter_map(|id| cat_names.get(id).cloned()).collect::<Vec<_>>().join(", ")
                };
                let thumb = self.cover_of(si, cx);
                let norm_pick = norm_key.clone();
                let pick_key = key.clone();
                let stats_line = format!(
                    "{ch_n} ch · {read_n} read · {dl} dl · {track_n} tracked · {cats_txt}"
                );
                let r_d = crate::design::resolved();
                rows.push(
                    div()
                        .id(SharedString::from(format!("dupe-row-{gi}-{ei}")))
                        .p(u(8.))
                        .rounded(u(r_d.radii.ctrl))
                        .bg(if is_kept { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                        .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_color(if is_kept && r_d.allows_colored_outer_ring {
                                theme::with_alpha(
                                    theme::accent(),
                                    (r_d.max_accent_border_alpha * 255.).round() as u8,
                                )
                            } else if is_kept {
                                theme::rim_strong()
                            } else {
                                rgb(theme::rule())
                            })
                        })
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .cursor_pointer()
                        .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            d.hover(|st| st.border_color(theme::rim_strong()))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dupes_keep.insert(norm_pick.clone(), pick_key.clone());
                            cx.notify();
                        }))
                        .child(crate::ui::radio(is_kept, crate::ui::ControlState::Normal))
                        .child(crate::covers::cover(thumb, &entry_title, 32., 44., 0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).truncate().child(s.source_name.clone()))
                                        .when(is_best, |d| d.child(crate::ui::status_pill("Best", crate::ui::StatusTone::Accent)))
                                        .when(!is_installed, |d| d.child(crate::ui::status_pill("Uninstalled", crate::ui::StatusTone::Neutral))),
                                )
                                .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).truncate().child(entry_title))
                                .child(div().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).truncate().child(stats_line)),
                        )
                        .child(
                            crate::ui::action_button_compact(SharedString::from(format!("dupe-open-{gi}-{ei}")), "Open", crate::ui::ButtonTone::Secondary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.dupes_open = false;
                                    this.dupes_note.clear();
                                    this.open(si, cx);
                                })),
                        ),
                );
            }
            let r_dp = crate::design::resolved();
            cards.push(
                crate::ui::apply_surface_rim(
                    div()
                        .p(u(12.))
                        .rounded(u(r_dp.radii.ctrl))
                        .bg(rgb(theme::surface())),
                    &r_dp,
                    r_dp.radii.ctrl,
                )
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_1().min_w_0().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).truncate().child(group_title))
                            .child(crate::ui::status_pill(reason.clone(), crate::ui::StatusTone::Neutral))
                            .child(crate::ui::badge_count(format!("{} entries", entries.len()), false))
                            .child(
                                crate::ui::action_button_compact(SharedString::from(format!("dupe-merge-{gi}")), "Merge & keep", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let count = this.store.update(cx, |s, cx| s.merge_duplicate_group(&keep_for_merge, &all_keys, cx));
                                        this.dupes_note = format!("Merged {count} duplicate(s) into kept entry for \"{title_for_merge}\". Downloads were untouched.");
                                        this.relayout = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .children(rows)
                    .into_any_element(),
            );
        }

        Some(
            crate::ui::modal_backdrop("dupes-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dupes_open = false;
                    this.dupes_note.clear();
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell("dupes-panel", 780.)
                        .max_h(u(680.))
                        .bg(rgb(theme::bg()))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                .child(
                                    div()
                                        .font_family(crate::fonts::display())
                                        .font_weight(FontWeight::EXTRA_BOLD)
                                        .text_size(u(22.))
                                        .text_color(rgb(theme::text()))
                                        .child("DUPLICATES"),
                                )
                                .child(
                                    div()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(12.))
                                        .text_color(rgb(theme::muted()))
                                        .child(format!("{} groups · {total_entries} entries", groups.len())),
                                )
                                .child(
                                    div()
                                        .id("dupes-close")
                                        .ml_auto()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_open = false;
                                            this.dupes_note.clear();
                                            cx.notify();
                                        }))
                                        .child(crate::ui::kbd("Esc")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(u(12.5))
                                .text_color(rgb(theme::muted()))
                                .child("Pick the entry to keep in each group. Read marks, bookmarks, categories, trackers, and newer progress merge by chapter number. Downloads on disk are never deleted."),
                        )
                        .when(self.disk_scan.is_some(), |d| {
                            d.child(
                                div()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.5))
                                    .text_color(rgb(theme::accent_text()))
                                    .child("Scanning downloads… Best picks update when complete."),
                            )
                        })
                        .when(!self.dupes_note.is_empty(), |d| {
                            let r_dn = crate::design::resolved();
                            d.child(
                                crate::ui::apply_surface_rim(
                                    div()
                                        .px(u(10.))
                                        .py(u(7.))
                                        .rounded(u(r_dn.radii.ctrl))
                                        .bg(theme::wash_rgba(theme::accent()))
                                        .text_size(u(12.))
                                        .text_color(rgb(theme::accent_text()))
                                        .child(self.dupes_note.clone()),
                                    &r_dn,
                                    r_dn.radii.ctrl,
                                ),
                            )
                        })
                        .child(
                            div()
                                .id("dupes-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&self.dupes_scroll)
                                .flex()
                                .flex_col()
                                .gap(u(10.))
                                .when(cards.is_empty(), |d| {
                                    d.child(crate::ui::empty_state(
                                        "icons/icon-folder.svg",
                                        "No duplicate titles left",
                                        "Every library entry has a unique normalized title and tracker ID.",
                                        None,
                                    ))
                                })
                                .children(cards),
                        )
                )
                .into_any_element(),
        )
    }

    fn error_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let key = self.key_of(i);
        let s = &self.series[i];
        let message = self.errors.messages.get(&key).cloned().unwrap_or_default();
        let retry_key = key.clone();
        let busy = self.checking.is_some();
        let r = crate::design::resolved();
        crate::ui::apply_row_rail(
            div()
                .id(("err-row", i))
                .h(u(142.))
                .py(u(10.))
                .px(u(8.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .flex()
                .flex_col()
                .gap(u(4.)),
            crate::ui::RowRail::Failed,
            &r,
        )
            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string()))
            .child(div().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(s.source_name.clone()))
            .child(div().id(("failure", i)).text_size(u(13.)).line_height(u(17.)).line_clamp(2).text_color(rgb(theme::danger_text()))
                .child(message.clone()).tooltip(move |_, cx| cx.new(|_| crate::Tip(message.clone().into())).into()))
            .child(div().mt_auto().flex().gap(u(6.))
                .child(crate::ui::action_button_compact(("retry-update", i), "Retry", crate::ui::ButtonTone::Primary).when(busy, |d| d.opacity(0.45))
                    .on_click(cx.listener(move |this, _, _, cx| this.check_targets(Some([retry_key.clone()].into()), cx))))
                .child(crate::ui::action_button_compact(("move-update", i), "Migrate", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.open = false;
                    let show_hidden = this.show_hidden_cats;
                    let area = if this.updates_page {
                        crate::store::Area::Updates
                    } else {
                        crate::store::Area::Library
                    };
                    let series = {
                        let store = this.store.read(cx);
                        store
                            .get(&key.0, &key.1)
                            .filter(|s| s.in_library && store.is_visible(area, s, show_hidden))
                            .cloned()
                    };
                    if let Some(series) = series {
                        cx.emit(BulkMigrate(vec![series]));
                    }
                    cx.notify();
                })))
                .child(crate::ui::action_button_compact(("open-update", i), "Open", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.open = false;
                    this.open(i, cx);
                })))
                .child(crate::ui::action_button_compact(("clear-update", i), "Clear", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.errors.messages.remove(&this.key_of(i));
                    this.save_update_errors();
                    this.errors_dirty = true;
                    cx.notify();
                }))))
            .into_any_element()
    }

    fn error_drawer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.errors.open {
            return None;
        }
        let rows = self.error_rows.clone();
        let empty = rows.is_empty();
        let busy = self.checking.is_some();
        let drawer = crate::ui::drawer_shell("error-drawer", 460.)
            .p(u(20.)).gap(u(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().flex().items_center().justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(u(18.)).child("Library update errors"))
                .child(crate::ui::action_button_compact("close-errors", "Close", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    this.errors.open = false;
                    cx.notify();
                }))))
            .when(!empty, |d| d.child(div().flex().gap(u(8.))
                .child(crate::ui::action_button_compact("retry-errors", "Retry all", crate::ui::ButtonTone::Primary).when(busy, |d| d.opacity(0.45))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let keys = this.error_rows.iter().map(|&i| this.key_of(i)).collect();
                        this.check_targets(Some(keys), cx);
                    })))
                .child(crate::ui::action_button_compact("clear-errors", "Clear all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    this.errors.messages.clear();
                    this.save_update_errors();
                    this.errors_dirty = true;
                    cx.notify();
                })))))
            .when(empty, |d| d.child(if busy { "Checking for updates…" } else { "No errors to show." }))
            .when(!empty, |d| d.child(gpui::uniform_list("update-failures", rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.map(|r| this.error_row(rows[r], cx)).collect::<Vec<_>>())
            ).flex_1()));
        Some(div().id("errors-overlay").absolute().inset_0().occlude().bg(theme::scrim(0x70))
            .flex().justify_end().on_click(cx.listener(|this, _, _, cx| {
                this.errors.open = false;
                cx.notify();
            }))
            .child(drawer).into_any_element())
    }

    fn refresh_button(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.checking.is_some();
        let icon = gpui::svg()
            .path("icons/refresh.svg")
            .size(u(15.))
            .text_color(rgb(theme::muted()))
            .group_hover(id, |s| s.text_color(rgb(theme::text())));
        let icon = if busy {
            icon.with_animation("lib-refresh-spin", Animation::new(Duration::from_millis(900)).repeat(), |s, t| {
                s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::TAU * t)))
            })
            .into_any_element()
        } else {
            icon.into_any_element()
        };
        let r_rb = crate::design::resolved();
        div()
            .id(id)
            .group(id)
            .flex_none()
            .size(u(34.))
            .rounded(u(crate::ui::button_radius(&r_rb, 34.)))
            .when(r_rb.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_rb))
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::surface())))
            .child(icon)
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(if busy { "Stop checking updates" } else { "Update library" }.into())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if busy {
                    this.cancel_updates(cx);
                } else {
                    this.check_for_updates(cx);
                }
            }))
            .into_any_element()
    }

    fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.items.get(ix).cloned() {
            Some(Item::Heading) => {
                if self.updates_page {
                    let note = match self.checking {
                        Some((done, total)) => format!("CHECKING {done}/{total}"),
                        None if self.smart_skipped > 0 => {
                            format!("{} NEW · {} UNREAD · {} smart-skipped", self.library_new_total, self.fresh_total, self.smart_skipped)
                        }
                        None => format!("{} NEW · {} UNREAD", self.library_new_total, self.fresh_total),
                    };
                    let p = self.store.read(cx).prefs();
                    let last = p.library_options.updated_at.max(p.last_library_update);
                    let count = self.today_count;
                    let when = if last > 0 { ago(last, now_ms()) } else { "never".into() };
                    let note = format!("{note} · Library last updated {when}");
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
                    return div()
                        .px(u(PAD))
                        .pt(u(crate::ui::TOP_PAD))
                        .pb(u(6.))
                        .flex()
                        .flex_col()
                        .gap(u(12.))
                        .child(crate::ui::page_header_bar(
                            "Updates",
                            Some((format!("Today {count}").into(), if count > 0 { crate::ui::StatusTone::Accent } else { crate::ui::StatusTone::Neutral })),
                            Some(note.into()),
                            actions,
                        ))
                        .children(progress_bar)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(10.))
                                .child(self.updates_view_switch.render("updates-view", cx.listener(|this, i: &usize, _, cx| {
                                    this.updates_view_switch.pick(*i);
                                    let v = [UpdatesView::Compact, UpdatesView::Cards, UpdatesView::Grouped, UpdatesView::Panorama][*i];
                                    this.updates_view = v;
                                    this.preserve_updates_scroll = false;
                                    this.relayout = true;
                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.updates_view = v.key().into()));
                                    cx.notify();
                                })))
                                .child(div().w(px(1.)).h(u(20.)).bg(rgb(theme::rule())))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .children([
                                            (UpdatesFilter::All, "All"),
                                            (UpdatesFilter::Unread, "Unread"),
                                            (UpdatesFilter::Started, "Started"),
                                            (UpdatesFilter::Downloaded, "Downloaded"),
                                            (UpdatesFilter::Bookmarked, "Bookmarked"),
                                        ].into_iter().map(|(f, label)| {
                                            crate::ui::filter_chip(SharedString::from(format!("upd-f-{label}")), label, self.updates_filter == f).on_click(cx.listener(move |this, _, _, cx| {
                                                this.updates_filter = f;
                                                this.preserve_updates_scroll = false;
                                                this.relayout = true;
                                                cx.notify();
                                            }))
                                        })),
                                )
                                .child(div().flex_1())
                                .child(
                                    crate::ui::toggle_switch("exclude-groups", exclude, Some("Filter excluded scanlators".into()))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.preserve_updates_scroll = true;
                                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_excluded_updates = exclude));
                                            cx.notify();
                                        })),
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
                    Some((done, total)) => format!("{count_txt} · checking {done}/{total}"),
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
                                    .child(gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2)),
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
                if self.library_len > 0 {
                    actions.push(
                        crate::ui::action_button(
                            "lib-select",
                            if self.bulk_mode { "Done" } else { "Select" },
                            if self.bulk_mode { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.bulk_mode {
                                this.clear_bulk(cx);
                            } else {
                                this.bulk_mode = true;
                                cx.notify();
                            }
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
                                this.skipped_open = false;
                                this.update_menu_open = false;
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
                let text = if self.updates_page {
                    if self.updates_filter == UpdatesFilter::All {
                        "No new chapters yet. Series you add to your library show up here when they update."
                    } else {
                        "No updates match this filter."
                    }
                } else if self.filter.state(Filter::Orphaned) != 0 && !self.registry.read(cx).ready {
                    "Loading extensions…"
                } else {
                    "Nothing here with this filter."
                };
                let r_nm = crate::design::resolved();
                crate::ui::apply_surface_rim(
                    div()
                        .mx(u(PAD))
                        .mt(u(24.))
                        .p(u(40.))
                        .rounded(u(r_nm.radii.card))
                        .flex()
                        .justify_center()
                        .text_color(rgb(theme::muted()))
                        .child(text),
                    &r_nm,
                    r_nm.radii.card,
                )
                .into_any_element()
            }
            Some(Item::Line(row)) => self.line(row, cx),
            Some(Item::Empty) => div()
                .px(u(PAD))
                .pt(u(24.))
                .flex()
                .flex_col()
                .items_start()
                .gap_4()
                .child(div().text_color(rgb(theme::muted())).child("Nothing saved yet. Open a series in Browse and add it to your library."))
                .child(pill("go-browse", "Browse sources", true).on_click(cx.listener(|_, _, _, cx| cx.emit(GoBrowse))))
                .into_any_element(),
            Some(Item::Row(row)) => {
                let start = row * self.cols;
                let end = (start + self.cols).min(self.shown.len());
                let cards: Vec<AnyElement> = (start..end).map(|i| self.card(self.shown[i], cx)).collect();
                let pt = (22. * crate::design::resolved().density_pad_scale).round();
                div().h(self.tall).flex().gap(u(GAP)).px(u(PAD)).pt(u(pt)).children(cards).into_any_element()
            }
            Some(Item::Day(i)) => {
                let d = &self.drops[i];
                let (series_n, total_n, unread_n) = self.day_stats.get(&d.day).copied().unwrap_or((1, d.chapters.len(), d.chapters.len()));
                self.updates_day_header(d.at, series_n, total_n, unread_n, false)
            }
            Some(Item::Drops(indices)) => {
                let w = self.drop_w;
                let pano = self.updates_view == UpdatesView::Panorama;
                let row_h = if pano { (w * 0.56).clamp(130., 210.) + 56. } else { 164. };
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
                .child(
                    crate::ui::action_button("upd-load-more", format!("Load older updates ({rem} more)"), crate::ui::ButtonTone::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates_limit = this.updates_limit.saturating_add(UPDATES);
                            this.preserve_updates_scroll = true;
                            this.built_data = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn section_title(text: &'static str) -> impl IntoElement {
        crate::ui::section_label(text, None)
    }

    fn page_continue_read(&mut self, dir: i32, cx: &mut Context<Self>) {
        if let Some(slide) = page_shelf(self.shelf_scroll.clone(), dir, cx) {
            self.shelf_anim = Some(slide);
        }
    }

    fn shelf(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let avail = self.width / crate::zoom() - 2. * PAD;
        let n = ((avail + 14.) / 390.).floor().clamp(1., 3.) as usize;
        let w = ((avail - 14. * (n - 1) as f32) / n as f32).max(260.);
        let cards: Vec<AnyElement> = self
            .shelf
            .clone()
            .into_iter()
            .take(CONTINUE_READING_SIZE)
            .map(|ix| {
                let image = self.cover_of(ix, cx);
                let s = &self.series[ix];
                let disp_title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
                let p = s.progress.clone().unwrap_or_else(|| unreachable!());
                let st_s = if ix < self.stats.len() { self.stats[ix] } else { s.stats() };
                let total_ch = if s.chapters_loaded { st_s.total_chapters } else { s.chapter_count };
                let read_ch = total_ch.saturating_sub(st_s.not_read);
                let page = if p.pages == 0 { 0. } else { ((p.page + 1) as f32 / p.pages as f32).min(1.) };
                let sub_right = if s.chapters_loaded && total_ch > 0 {
                    format!("· {read_ch} / {total_ch} · {}", ago(p.at, now_ms()))
                } else if p.pages > 0 {
                    format!("· p.{}/{} · {}", p.page + 1, p.pages, ago(p.at, now_ms()))
                } else {
                    format!("· p.{} · {}", p.page + 1, ago(p.at, now_ms()))
                };
                let r = crate::design::resolved();
                let resume_rad = r.radii.btn;
                crate::ui::continue_card_frame(("shelf", ix), &r)
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let s = &this.series[ix];
                        let source = this.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                        crate::menu::show(source, s.manga.clone(), None, ev.position, cx);
                    }))
                    .group("shelf-card")
                    .w(u(w))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::hover())))
                    .child(
                        div()
                            .id(("shelf-cover", ix))
                            .flex_none()
                            .rounded(u(r.radii.ctrl))
                            .overflow_hidden()
                            .child(cover(image, &disp_title, 74., 106., 0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open(ix, cx);
                                cx.stop_propagation();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(5.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(6.))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            div()
                                                .id(("shelf-title", ix))
                                                .self_start()
                                                .max_w_full()
                                                .text_size(u(14.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate()
                                                .child(disp_title)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open(ix, cx);
                                                    cx.stop_propagation();
                                                })),
                                        ),
                                    )
                                    .child(
                                        crate::remove_history_button(("shelf-rm", ix), "shelf-card", false).on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let (source, url) = {
                                                let s = &this.series[ix];
                                                (s.source.clone(), s.url().to_string())
                                            };
                                            this.store.update(cx, |store, cx| {
                                                store.remove_from_history(&source, &url, cx);
                                            });
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(4.))
                                    .min_w_0()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .child(div().min_w_0().flex_1().truncate().child(p.chapter_name.clone()))
                                    .child(div().min_w_0().truncate().child(sub_right)),
                            )
                            .child(div().flex_1())
                            .child(crate::ui::progress_bar(page, theme::accent()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(8.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(crate::fonts::mono())
                                            .text_size(u(11.))
                                            .text_color(rgb(theme::accent_text()))
                                            .child(s.source_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .id(("shelf-resume", ix))
                                            .flex_none()
                                            .h(u(24.))
                                            .px(u(10.))
                                            .rounded(u(resume_rad))
                                            .bg(if theme::is_light() {
                                                rgb(theme::mix(theme::accent(), theme::surface(), 0.84))
                                            } else {
                                                theme::wash_rgba(theme::accent())
                                            })
                                            .hover(|d| d.bg(rgb(theme::accent())).text_color(rgb(theme::on(theme::accent()))))
                                            .flex()
                                            .items_center()
                                            .text_size(u(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(theme::accent_text()))
                                            .cursor_pointer()
                                            .child("Resume")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.resume(ix, None, cx);
                                            })),
                                    ),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.resume(ix, None, cx)))
                    .into_any_element()
            })
            .collect();

        let undo_count = self.undo_count;

        let overflows = cards.len() > n;
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(18.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .when(!cards.is_empty(), |d| {
                d.child(Self::section_title("CONTINUE READING")).child(
                    div()
                        .w_full()
                        .relative()
                        .flex()
                        .flex_row()
                        .group("continue-reading")
                        .child(
                            div()
                                .id("continue-reading-scroll")
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .gap(u(14.))
                                .pb(u(6.))
                                .overflow_x_scroll()
                                .restrict_scroll_to_axis()
                                .track_scroll(&self.shelf_scroll)
                                .children(cards),
                        )
                        .when(overflows, |d| {
                            d.child(shelf_arrow(
                                "continue-reading-prev",
                                "‹",
                                true,
                                "continue-reading",
                                cx.listener(move |this, _, _, cx| {
                                    this.page_continue_read(-1, cx);
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            ))
                            .child(shelf_arrow(
                                "continue-reading-next",
                                "›",
                                false,
                                "continue-reading",
                                cx.listener(move |this, _, _, cx| {
                                    this.page_continue_read(1, cx);
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            ))
                        }),
                )
            })
            .when(undo_count > 0, |d| {
                let seq = self.store.read(cx).history_undo_gen();
                d.child(crate::history_undo_banner("lib", self.store.clone(), undo_count, false, seq))
            })
            .into_any_element()
    }

    fn has_effective_filters(&self) -> bool {
        self.filter.active().next().is_some()
            || !self.tracker_statuses.is_empty()
            || !self.query.is_empty()
            || self.dynamic_cat.is_some()
            || self.show_dupes
    }

    fn has_active_filters(&self) -> bool {
        self.has_effective_filters() || self.filter_or
    }

    fn matches_filters_for(&self, i: usize, dupe_set: Option<&HashSet<usize>>, cx: &App) -> bool {
        if dupe_set.is_some_and(|set| !set.contains(&i)) {
            return false;
        }
        let s = &self.series[i];
        let store = self.store.read(cx);
        let ov = store.override_for(&s.source, s.url());
        if !matches_smart_query_ov(s, ov, &self.query) {
            return false;
        }
        let active: Vec<_> = self.filter.active().collect();
        let tr_active = !self.tracker_statuses.is_empty();
        if active.is_empty() && !tr_active {
            return true;
        }
        let registry = self.registry.read(cx);
        let check = |(f, include): &(Filter, bool)| *include == match f {
            Filter::All => true,
            Filter::New => self.stats[i].unread > 0,
            Filter::Unread => self.stats[i].not_read > 0,
            Filter::Started => s.progress.is_some() || s.marks.values().any(|&read| read),
            Filter::Done => self.stats[i].caught_up,
            Filter::Orphaned => registry.orphaned(&s.source),
            Filter::Downloaded => self.downloads_of(i) > 0,
            Filter::Tracked => !s.tracks.is_empty(),
            Filter::Ongoing => store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()) == Some(1),
            Filter::Bookmarked => !s.bookmarks.is_empty(),
            Filter::Categorized => !s.categories.is_empty(),
            Filter::Mature => {
                let prefs = store.prefs();
                prefs.nsfw_sources.contains(&s.source)
                    || s.categories.iter().any(|id| prefs.nsfw_categories.contains(id))
            }
            Filter::Completed => matches!(store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()), Some(2 | 4)),
        };
        let tr_match = s
            .tracks
            .iter()
            .filter_map(|t| crate::track::status_bucket(t.tracker, t.status))
            .any(|b| self.tracker_statuses.contains(&b));
        if self.filter_or {
            active.iter().any(check) || (tr_active && tr_match)
        } else {
            active.iter().all(check) && (!tr_active || tr_match)
        }
    }

    fn category_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let (all_count, ref counts, ref smart_counts) = self.tab_counts;
        let all_on = self.category.is_none() && self.dynamic_cat.is_none();
        let all_chip = crate::ui::scope_tab("cat-tab-all", "All", Some(all_count), all_on)
            .on_click(cx.listener(|this, _, _, cx| {
                this.category = None;
                this.dynamic_cat = None;
                this.held = None;
                this.shelf_dirty = true;
                this.built_view = None;
                this.relayout = true;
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
            Some(crate::ui::scope_tab(SharedString::from(format!("cat-tab-{i}")), c.name.clone(), Some(n), on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.category = Some(id);
                    this.dynamic_cat = None;
                    this.held = None;
                    this.shelf_dirty = true;
                    this.built_view = None;
                    this.relayout = true;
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
                    crate::ui::scope_tab_icon(
                        SharedString::from(format!("smart-tab-{i}")),
                        "icons/sparkle.svg",
                        dc.name,
                        Some(n),
                        on,
                    )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.category = None;
                            this.dynamic_cat = if on { None } else { Some(dc_id) };
                            this.held = None;
                            this.shelf_dirty = true;
                            this.built_view = None;
                            this.relayout = true;
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect();
        let has_hidden = !self.store.read(cx).prefs().hidden_categories.is_empty();
        div()
            .id("cat-tabs")
            .w_full()
            .flex()
            .items_center()
            .gap(u(6.))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.cat_scroll)
            .child(all_chip)
            .children(tabs)
            .children(smart_tabs)
            .child(
                crate::ui::filter_chip("cat-smart-add", "+ Smart", self.smart_open)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.smart_err.clear();
                        this.smart_open = true;
                        this.smart_name.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    })),
            )
            .when(has_hidden, |d| {
                d.child(
                    crate::ui::filter_chip("cat-hidden-toggle", if self.show_hidden_cats { "Hide hidden" } else { "Show hidden" }, self.show_hidden_cats)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_hidden_cats(Some(window), cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let use_dial = crate::design::resolved().overrides.use_dial_picker;
        let show_tabs = self.group == Group::Categories && !self.shelves.is_empty() && !use_dial;
        let has_hidden = !self.store.read(cx).prefs().hidden_categories.is_empty();
        let top = if show_tabs { Some(self.category_tabs(cx)) } else { None };
        let picker = if show_tabs || self.group != Group::Categories {
            div().into_any_element()
        } else if self.shelves.is_empty() {
            Self::section_title("EVERYTHING").into_any_element()
        } else {
            if let Some((labels, at)) = self.dial_labels.take() {
                self.dial.update(cx, |d, _| d.set(labels, at));
            }
            let hidden_btn = has_hidden.then(|| {
                crate::ui::filter_chip("cat-hidden-dial", if self.show_hidden_cats { "Hidden: shown" } else { "Hidden" }, self.show_hidden_cats)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_hidden_cats(Some(window), cx)))
            });
            div().flex().items_center().gap(u(8.)).child(self.dial.clone()).children(hidden_btn).into_any_element()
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
        let dupe_count = self.dupe_count;
        let dupe_chip = (dupe_count > 0 || self.show_dupes).then(|| {
            crate::ui::filter_chip("qf-dupes", format!("Duplicates · {dupe_count}"), self.show_dupes)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_dupes = !this.show_dupes;
                    this.held = None;
                    this.relayout = true;
                    cx.notify();
                }))
        });
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(16.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(div().flex().flex_wrap().items_center().gap(u(8.))
                .child(div().flex_1().min_w(u(280.)).child(self.group_bar(cx)))
                .when(self.category.is_some(), |d| {
                    d.child(crate::ui::action_button("update-shelf", "Update shelf", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        let Some(cat) = this.category else { return };
                        let keys: BTreeSet<SeriesKey> = this.series[..this.library_len]
                            .iter()
                            .filter(|s| s.categories.contains(&cat) && s.source != crate::local::SOURCE_ID)
                            .map(|s| (s.source.clone(), s.url().to_string()))
                            .collect();
                        if !keys.is_empty() {
                            this.check_targets(Some(keys), cx);
                        }
                    })))
                })
                .child(self.upcoming(cx))
                .child(crate::ui::action_button("batch-add", "Batch add", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, window, cx| {
                    this.open_batch_add(window, cx);
                })))
                .child(crate::ui::action_button("by-source", "Migrate", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    this.panels.migration = true;
                    cx.notify();
                }))))
            .children(top)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(picker)
                    .children(quick)
                    .children(orphan_chip)
                    .children(dupe_chip)
                    .child(self.filter_menu(cx))
                    .child(
                        crate::ui::action_button_compact("lib-presets-btn", presets_label, crate::ui::ButtonTone::Secondary)
                            .h(u(crate::ui::CHIP_H))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.preset_err.clear();
                                this.presets_open = true;
                                this.preset_name.update(cx, |i, cx| i.focus(window, cx));
                                cx.notify();
                            })),
                    )
                    .when(self.has_active_filters(), |d| {
                        d.child(crate::ui::action_button_compact("lib-reset-filters", "Reset", crate::ui::ButtonTone::Ghost).h(u(crate::ui::CHIP_H)).on_click(cx.listener(|this, _, _, cx| {
                            this.reset_filters(cx);
                        })))
                    })
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(self.direction_button(cx))
                            .child(self.sort_menu(cx))
                            .child(self.display_menu(cx)),
                    ),
            )
            .when(self.show_dupes && dupe_count > 0, |d| {
                let gcount = self.duplicate_groups(cx).len();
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
                                .child(format!("{gcount} duplicate title groups across {dupe_count} library entries.")),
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
            (false, false) => "More filters".into(),
        };
        let r_d = crate::design::resolved();
        let button = div()
            .id("lib-filter-btn")
            .h(u(crate::ui::CHIP_H))
            .px(u(12.))
            .rounded(u(crate::ui::button_radius(&r_d, crate::ui::CHIP_H)))
            .when(extra_on, |d| {
                d.bg(theme::wash_rgba(theme::accent()))
                    .when(r_d.allows_colored_outer_ring, |d| {
                        d.border_1().border_color(theme::with_alpha(
                            theme::accent(),
                            (r_d.max_accent_border_alpha * 255.).round() as u8,
                        ))
                    })
            })
            .when(!extra_on && r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_d))
            })
            .flex()
            .items_center()
            .gap(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .text_size(u(12.5))
            .text_color(rgb(if extra_on { theme::accent_text() } else { theme::body() }))
            .child(label)
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.filter_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.filter_open = !this.filter_open && !just_closed;
                this.sort_open = false;
                this.display_open = false;
                cx.notify();
            }));
        let current = self.filter;
        let r_fm = crate::design::resolved();
        let mf_rad = r_fm.radii.btn;
        let items = Filter::ALL.map(|f| {
            let state = current.state(f);
            let fg = if state > 0 {
                theme::accent_text()
            } else if state < 0 {
                theme::danger_text()
            } else {
                theme::body()
            };
            let bg = if state > 0 {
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
                .max_h(u(465.))
                .overflow_y_scroll()
                .mt(u(6.))
                .w(u(196.))
                .p(u(6.))
                .rounded(u(r_fm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_fm,
        )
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
            .child(div().px(u(10.)).py(u(5.)).text_size(u(11.)).text_color(rgb(theme::muted())).child("+ Include   − Exclude"))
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
            )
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
                d.child(div().absolute().left_0().top(u(36.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

    fn direction_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let r = crate::design::resolved();
        div()
            .id("sort-direction")
            .h(u(crate::ui::CHIP_H))
            .px(u(12.))
            .flex_none()
            .rounded(u(crate::ui::button_radius(&r, crate::ui::CHIP_H)))
            .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r))
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::surface())))
            .text_size(u(12.5))
            .text_color(rgb(theme::body()))
            .child(self.sort.directions()[usize::from(self.reversed)])
            .on_click(cx.listener(|this, _, _, cx| {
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
            .h(u(crate::ui::CHIP_H))
            .w(u(148.))
            .px(u(12.))
            .rounded(u(crate::ui::button_radius(&r, crate::ui::CHIP_H)))
            .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r))
            })
            .flex()
            .items_center()
            .gap(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::surface())))
            .child(div().flex_1().min_w_0().truncate().text_size(u(12.5)).text_color(rgb(theme::body())).child(self.sort.label()))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .when(open, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.sort_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.sort_open = !this.sort_open && !just_closed;
                this.display_open = false;
                this.filter_open = false;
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
                d.child(div().absolute().right_0().top(u(36.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

    fn display_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.display_open;
        let r_db = crate::design::resolved();
        let button = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("display-btn")
                .h(u(crate::ui::CHIP_H))
                .px(u(12.))
                .rounded(u(crate::ui::button_radius(&r_db, crate::ui::CHIP_H))),
            &r_db,
        )
            .flex()
            .items_center()
            .gap(u(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::surface())))
            .child(gpui::svg().path("icons/layout.svg").size(u(14.)).text_color(rgb(theme::muted())))
            .child(div().text_size(u(12.5)).text_color(rgb(theme::body())).child(self.display.label()))
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.display_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                this.display_open = !this.display_open && !just_closed;
                this.sort_open = false;
                this.filter_open = false;
                cx.notify();
            }));
        let current = self.display;
        let size_now = self.card_size;
        let (unread_badge, lang_badge, status_badge, src_badge, dl_badge) = {
            let p = self.store.read(cx).prefs();
            (!p.hide_unread_badge, p.show_lang_badge, p.show_status_badge, p.show_source_badge, p.download_badge)
        };
        let r_dm = crate::design::resolved();
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("display-menu")
                .mt(u(4.))
                .w(u(268.))
                .max_h(u(382.))
                .overflow_y_scroll()
                .p(u(10.))
                .rounded(u(r_dm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_dm,
        )
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("LAYOUT"))
                    .child(
                        div().flex().flex_wrap().gap(u(4.)).children(Display::ALL.map(|d| {
                            crate::ui::filter_chip_compact(SharedString::from(format!("disp-{}", d.key())), d.label(), d == current)
                                .on_click(cx.listener(move |this, _, _, cx| this.set_display(d, cx)))
                        })),
                    ),
            )
            .when(current != Display::List, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("CARD SIZE"))
                        .child(
                            div().flex().flex_wrap().gap(u(4.)).children(CardSize::ALL.map(|sz| {
                                crate::ui::filter_chip_compact(SharedString::from(format!("cs-{}", sz.key())), sz.label(), sz == size_now)
                                    .on_click(cx.listener(move |this, _, _, cx| this.set_card_size(sz, cx)))
                            })),
                        ),
                )
            })
            .child(
                div()
                    .pt(u(6.))
                    .border_t_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("COVER BADGES"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(4.))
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
                            }))),
                    ),
            )
            .child(self.card_options(cx))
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
                d.child(div().absolute().right_0().top(u(36.)).child(gpui::deferred(panel).with_priority(2)))
            })
            .into_any_element()
    }

    fn bulk_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.bulk_mode {
            return None;
        }
        let n = self.selected.len();
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let all_cats = self.store.read(cx).categories();
        let cat_menu = self.bulk_cat_open.then(|| {
            let rows = all_cats.into_iter().map(|c| {
                let id = c.id;
                div()
                    .id(("bulk-cat", id as usize))
                    .px(u(12.))
                    .py(u(7.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(c.name)
                    .on_click(cx.listener(move |this, _, _, cx| this.bulk_toggle_category(id, cx)))
            });
            let r_bc = crate::design::resolved();
            crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("bulk-cat-panel")
                    .occlude()
                    .absolute()
                    .when(top_strip, |d| d.top(relative(1.0)).mt(u(4.)))
                    .when(!top_strip, |d| d.bottom(relative(1.0)).mb(u(6.)))
                    .left(u(12.))
                    .w(u(220.))
                    .max_w_full()
                    .max_h(u(280.))
                    .overflow_y_scroll()
                    .p(u(5.))
                    .rounded(u(r_bc.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_bc,
            )
                .children(rows)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.bulk_cat_open = false;
                    cx.notify();
                }))
        })
        .map(|menu| gpui::deferred(menu).with_priority(2));
        let has_sel = n > 0;
        let has_cats = !self.store.read(cx).categories().is_empty();
        let dock = crate::ui::bulk_dock("bulk-bar")
                        .child(div().px(u(6.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(format!("{n} selected")))
                        .child(crate::ui::action_button_compact("bulk-all", "Select all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            for i in this.shown.clone() {
                                this.selected.insert(this.key_of(i));
                            }
                            this.bulk_confirm = None;
                            this.bulk_confirm_task = None;
                            cx.notify();
                        })))
                        .child(crate::ui::action_button_compact("bulk-invert", "Invert", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            for i in this.shown.clone() {
                                let k = this.key_of(i);
                                if !this.selected.remove(&k) {
                                    this.selected.insert(k);
                                }
                            }
                            this.bulk_confirm = None;
                            this.bulk_confirm_task = None;
                            cx.notify();
                        })))
                        .when(has_sel, |d| {
                            d.child(crate::ui::action_button_compact("bulk-read", "Mark read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(true, cx))))
                                .child(crate::ui::action_button_compact("bulk-unread", "Mark unread", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(false, cx))))
                                .child(crate::ui::action_button_compact("bulk-dl", "Download", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_download(cx))))
                                .child({
                                    let armed = self.bulk_confirm == Some("del-dl");
                                    crate::ui::confirm_button_compact("bulk-del-dl", "Delete dl", "Confirm del dl?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("del-dl") {
                                            this.arm_bulk_confirm("del-dl", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_delete_downloads(cx);
                                    }))
                                })
                                .child({
                                    let armed = self.bulk_confirm == Some("reset-info");
                                    crate::ui::confirm_button_compact("bulk-reset-info", "Reset info", "Confirm reset?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("reset-info") {
                                            this.arm_bulk_confirm("reset-info", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_reset_info(cx);
                                    }))
                                })
                                .child(crate::ui::action_button_compact("bulk-upd", "Update", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_update(cx))))
                                .child(crate::ui::action_button_compact("bulk-mig", "Migrate", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_migrate(cx))))
                                .when(n >= 2, |d| {
                                    let armed = self.bulk_confirm == Some("merge");
                                    d.child(crate::ui::confirm_button_compact("bulk-merge", "Merge", "Confirm merge?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("merge") {
                                            this.arm_bulk_confirm("merge", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_merge(cx);
                                    })))
                                })
                                .when(has_cats, |d| {
                                    d.child(crate::ui::action_button_compact("bulk-cats", "Categories", if self.bulk_cat_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| {
                                        this.bulk_cat_open = !this.bulk_cat_open;
                                        cx.notify();
                                    })))
                                })
                                .child({
                                    let armed = self.bulk_confirm == Some("remove");
                                    crate::ui::confirm_button_compact("bulk-rm", "Remove", "Confirm remove?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("remove") {
                                            this.arm_bulk_confirm("remove", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_remove(cx);
                                    }))
                                })
                        })
                        .child(crate::ui::action_button_compact("bulk-cancel", "Done", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.clear_bulk(cx))))
                        .children(cat_menu);
        if top_strip {
            return Some(dock.into_any_element());
        }
        Some(
            div()
                .absolute()
                .bottom(u(22.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(dock)
                .into_any_element(),
        )
    }

    fn line(&mut self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        // Keep the first row cover aligned vertically with the grid (upstream 3ffe2b3).
        let above = if row == 0 { 16. } else { 0. };
        let i = self.shown[row];
        let image = self.cover_of(i, cx);
        let badge_on = self.store.read(cx).prefs().download_badge;
        let on_disk = if badge_on { self.downloads_of(i) } else { 0 };
        let selected = self.is_selected(i);
        let bulk = self.bulk_mode;
        let (count, word) = self.count_of(i, cx);
        let s = &self.series[i];
        let st = self.stats[i];
        let (disp_title, status_code) = match self.store.read(cx).view_model(&s.source, s.url()) {
            Some(vm) => (vm.display_title.clone(), vm.status),
            None => (
                self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string(),
                self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
            ),
        };
        let finished = st.caught_up && matches!(status_code, Some(2 | 4));
        let total_ch = if s.chapters_loaded { st.total_chapters } else { s.chapter_count };
        let chapter = s.progress.as_ref().map_or_else(|| format!("{total_ch} chapters"), |p| p.chapter_name.clone());
        let when = s.progress.as_ref().map_or(String::new(), |p| ago(p.at, now_ms()));
        let r = crate::design::resolved();
        let cov_h = list_cover_h(&r);
        let cov_w = (cov_h * 40. / 56.).round();
        let pad_x = (10. * r.density_pad_scale).round();
        let pad_y = (8. * r.density_pad_scale).round();
        let rail = if count > 0 {
            crate::ui::RowRail::Unread
        } else if on_disk > 0 {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::None
        };
        let row = crate::ui::apply_row_rail(
            div()
                .id(("line", i))
                .min_h(u((cov_h + 2. * pad_y).max(r.row_height_px)))
                .px(u(pad_x))
                .py(u(pad_y))
                .flex()
                .items_center()
                .gap(u(14.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .when(selected, |d| d.bg(rgb(theme::wash())))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(if selected { theme::wash() } else { theme::surface() }))),
            rail,
            &r,
        )
            .when(bulk, |d| d.child(select_box(selected)))
            .child(div().flex_none().child(cover(image, "", cov_w, cov_h, 0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).truncate().child(disp_title))
                    .when(!self.cards.hide_subtitle, |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).truncate().child(chapter))),
            )
            .child(div().w(u(150.)).flex_none().truncate().text_size(u(13.)).text_color(rgb(theme::muted())).child(s.source_name.clone()))
            .child(div().w(u(105.)).flex_none().text_size(u(13.)).text_color(rgb(theme::muted())).child(when))
            .children(badge_on.then(|| {
                let column = div().w(u(56.)).flex_none().flex().items_center().justify_end().gap(u(4.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::muted()));
                column.when(on_disk > 0, |d| d.child(download_icon(theme::muted())).child(on_disk.to_string()))
            }))
            .child(
                div()
                    .w(u(86.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(crate::fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::accent_text()))
                    .map(|d| {
                        if count > 0 {
                            d.child(format!("{count} {word}"))
                        } else if finished {
                            d.child(crate::ui::status_pill("Finished", crate::ui::StatusTone::Ok))
                        } else {
                            d.child(crate::check(16., theme::accent_text()))
                        }
                    }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if !this.bulk_mode {
                    this.menu(i, ev.position, cx);
                }
            }))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                if this.bulk_mode {
                    this.toggle_selected(i, ev.modifiers().shift, cx);
                } else if ev.modifiers().control || ev.modifiers().platform {
                    let key = this.key_of(i);
                    this.pick_first(key, cx);
                } else {
                    this.open(i, cx);
                }
            }));
        div().w_full().px(u(PAD)).pt(u(above)).child(row).into_any_element()
    }

    fn count_of(&self, i: usize, cx: &App) -> (usize, &'static str) {
        if self.sort == Sort::Unread || self.store.read(cx).prefs().library_count_mode == "total" {
            (self.stats[i].not_read, "unread")
        } else {
            (self.stats[i].unread, "new")
        }
    }

    pub fn invalidate_downloads(&mut self) {
        self.disk_scan = None;
        self.disk_dirty = true;
        self.disk_refresh_all = false;
        self.on_disk.clear();
        self.built_view = None;
    }

    fn refresh_downloads(&mut self) {
        self.disk_scan = None;
        self.disk_dirty = true;
        self.disk_refresh_all = true;
    }

    fn scan_downloads(&mut self, cx: &mut Context<Self>) {
        if !self.disk_dirty || self.disk_scan.is_some() { return }
        let needed = if self.updates_page {
            true
        } else {
            self.dupes_open || self.filter.state(Filter::Downloaded) != 0 || self.store.read(cx).prefs().download_badge
        };
        if !needed { return }
        self.disk_dirty = false;
        let full_rescan = std::mem::take(&mut self.disk_refresh_all);
        let registry = self.registry.read(cx);
        let mut seen_keys: HashSet<(String, String)> = HashSet::new();
        let mut pending: Vec<((String, String), Source)> = Vec::new();
        for s in &self.series[..self.library_len] {
            let title = s.title().to_owned();
            let primary_key = (s.source.clone(), title.clone());
            if seen_keys.insert(primary_key.clone()) && (full_rescan || !self.on_disk.contains_key(&primary_key)) {
                pending.push((primary_key, registry.source_or_saved(&s.source, &s.source_name)));
            }
            if self.updates_page {
                for ch in s.chapters.iter() {
                    if let Some(src_id) = ch["_sourceId"].as_str().filter(|id| !id.is_empty() && *id != s.source) {
                        let key = (src_id.to_owned(), title.clone());
                        if seen_keys.insert(key.clone()) && (full_rescan || !self.on_disk.contains_key(&key)) {
                            let src_name = ch["_sourceName"].as_str().unwrap_or(&s.source_name);
                            pending.push((key, registry.source_or_saved(src_id, src_name)));
                        }
                    }
                }
            }
        }
        if pending.is_empty() {
            if full_rescan {
                self.on_disk.clear();
            }
            return;
        }
        self.disk_scan = Some(cx.spawn(async move |this, cx| {
            let entries = cx.background_executor().spawn(async move {
                pending.into_iter().map(|(key, source)| {
                    let files = crate::downloads::downloaded(&source, &key.1);
                    let budget = crate::downloads::chapter_budget_for(&source, &key.1);
                    (key, (files, budget))
                }).collect::<Vec<_>>()
            }).await;
            let _ = this.update(cx, |this, cx| {
                if full_rescan {
                    this.on_disk = entries.into_iter().collect();
                } else {
                    this.on_disk.extend(entries);
                }
                this.disk_scan = None;
                let affects_filter = if this.updates_page {
                    this.updates_filter == UpdatesFilter::Downloaded
                } else {
                    this.filter.state(Filter::Downloaded) != 0
                };
                if affects_filter {
                    this.built_view = None;
                    if this.updates_page {
                        this.preserve_updates_scroll = true;
                    } else {
                        this.relayout = true;
                    }
                }
                cx.notify();
            });
        }));
    }

    fn downloads_of(&self, i: usize) -> usize {
        let s = &self.series[i];
        self.on_disk.get(&(s.source.clone(), s.title().into())).map_or(0, |(f, _)| f.len())
    }

    fn on_disk(&self, s: &Series, ci: usize) -> bool {
        let ch = &s.chapters[ci];
        let src_id = ch["_sourceId"].as_str().filter(|x| !x.is_empty()).unwrap_or(&s.source);
        self.on_disk
            .get(&(src_id.to_owned(), s.title().into()))
            .is_some_and(|(files, budget)| crate::downloads::contains_chapter(files, *budget, ch))
    }

    fn source_badge(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.series[i];
        let registry = self.registry.read(cx);
        let url = registry.sources.iter().find(|src| src.id == s.source).and_then(|src| registry.icon_url(&src.pkg)).map(str::to_string);
        let name = s.source_name.clone();
        let icon = self.covers.get(&self.cache, Some(Fetch::Icon), url.as_deref(), |l: &mut Library| &mut l.covers, cx);
        let r_sb = crate::design::resolved();
        div().id(("source-icon", i)).absolute().top(u(8.)).right(u(8.)).size(u(26.))
            .rounded(u(r_sb.radii.pill)).overflow_hidden().bg(rgb(theme::surface()))
            .when(r_sb.edge_style == crate::design::EdgeStyle::ElevatedDot, |d| d.shadow_sm())
            .when(r_sb.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(theme::with_alpha(theme::text(), 0x28))
            })
            .flex().items_center().justify_center()
            .map(|d| match icon {
                Some(image) => d.child(gpui::img(image).size(u(20.)).object_fit(gpui::ObjectFit::Contain)),
                None => d.text_size(u(12.)).font_weight(FontWeight::BOLD).text_color(rgb(theme::accent_text()))
                    .child(name.chars().next().unwrap_or('?').to_uppercase().to_string()),
            })
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(name.clone().into())).into())
            .into_any_element()
    }

    fn card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let image = self.cover_of(i, cx);
        let (badge_on, show_source, hide_unread, show_lang, show_status) = {
            let p = self.store.read(cx).prefs();
            (p.download_badge, p.show_source_badge, p.hide_unread_badge, p.show_lang_badge, p.show_status_badge)
        };
        let on_disk = if badge_on { self.downloads_of(i) } else { 0 };
        let (count, word) = self.count_of(i, cx);
        let icon = show_source.then(|| self.source_badge(i, cx));
        let cover_badge = if hide_unread { 0 } else { count };
        let selected = self.is_selected(i);
        let bulk = self.bulk_mode;
        let display = self.display;
        let s = &self.series[i];
        let st = self.stats[i];
        let (title, status_code) = match self.store.read(cx).view_model(&s.source, s.url()) {
            Some(vm) => (vm.display_title.clone(), vm.status),
            None => (
                self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string(),
                self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
            ),
        };
        let finished = st.caught_up && matches!(status_code, Some(2 | 4));
        let total_ch = if s.chapters_loaded { st.total_chapters } else { s.chapter_count };
        let read_ch = total_ch.saturating_sub(st.not_read);
        let meta_left = if s.chapters_loaded && total_ch > 0 {
            format!("{read_ch} / {total_ch}")
        } else if count > 0 {
            format!("{count} {word}")
        } else if total_ch > 0 {
            format!("{total_ch} ch")
        } else if finished {
            "Finished".to_string()
        } else if st.caught_up {
            "Caught up".to_string()
        } else {
            "0 ch".to_string()
        };
        let is_local = s.source == crate::local::SOURCE_ID;
        let local_tag = is_local.then(|| {
            if self.local_cbz_indices.contains(&i) { "CBZ" } else { "LOCAL" }
        });
        let source_name = s.source_name.clone();
        let lang_code = self.registry.read(cx).source_lang(&s.source).filter(|l| !l.is_empty() && *l != "all" && *l != "local").map(str::to_string);
        let status_lbl = match status_code {
            Some(1) => Some("ONGOING"),
            Some(2 | 4) => Some("DONE"),
            Some(5) => Some("CANCEL"),
            Some(6) => Some("HIATUS"),
            _ => None,
        };
        let r = crate::design::resolved();
        let card_var = r.families.cards;
        let framed = matches!(card_var, crate::design::Variant::B | crate::design::Variant::D);
        let scrim = card_var == crate::design::Variant::C;
        let (_, _, cover_w, card_h, _) = card_layout_metrics(self.card_w, display, self.cards.hide_subtitle, &r);
        let base_cover = cover_with_downloads(image, &title, cover_w, card_h, cover_badge, on_disk, show_source);
        let top_right_busy = show_source || cover_badge > 0 || on_disk > 0;
        let art_rad = if framed || card_var == crate::design::Variant::A { r.radii.ctrl } else { r.radii.card };
        let min_resume_h = if scrim && !self.cards.hide_subtitle { 145. } else { 130. };
        let show_resume = self.cards.resume_button && !bulk && !s.chapters.is_empty() && card_h >= min_resume_h;
        let status_pill_label = (display != Display::Cover && (st.read_fraction.is_some() || st.caught_up)).then_some(
            if finished { "FINISHED" } else if st.caught_up { "CAUGHT UP" } else { "READING" }
        );
        let has_inline_chips = display == Display::Compact && !scrim && ((show_lang && lang_code.is_some()) || (show_status && status_lbl.is_some()));
        let top_left_below_counts = show_source && (cover_badge > 0 || on_disk > 0);
        let counts_wrap = cover_badge > 0 && on_disk > 0 && ((show_source && cover_w < 175.) || cover_w < 140.);
        let suppress_top_left = display == Display::Panorama && scrim && card_h < 118.;
        let status_pill_label = status_pill_label.filter(|_| !suppress_top_left);
        let show_local_left = local_tag.is_some() && !suppress_top_left && (top_right_busy || (cover_w < 140. && status_pill_label.is_some()));
        let scrim_accent = if theme::is_light() {
            theme::mix(theme::accent(), 0xFFFFFF, 0.55)
        } else {
            theme::accent_text()
        };
        let art = div()
            .relative()
            .rounded(u(art_rad))
            .overflow_hidden()
            .child(card_cover(base_cover, st.read_fraction, st.caught_up))
            .when(selected, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(u(art_rad))
                        .bg(theme::with_alpha(theme::accent(), 0x22))
                        .when(r.allows_colored_outer_ring, |b| {
                            b.border_2().border_color(theme::with_alpha(
                                theme::accent(),
                                (r.max_accent_border_alpha * 255.).round() as u8,
                            ))
                        })
                        .when(!r.allows_colored_outer_ring && r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                            b.border_1().border_color(theme::rim_strong())
                        }),
                )
            })
            .children(icon)
            .when(status_pill_label.is_some() || (show_local_left && display != Display::Cover), |d| {
                let top_y = if top_left_below_counts {
                    if counts_wrap { 62. } else { 38. }
                } else {
                    8.
                };
                d.child(
                    div()
                        .absolute()
                        .top(u(top_y))
                        .left(u(8.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(u(4.))
                        .when_some(status_pill_label, |col, lbl| {
                            let pill_bg = if st.caught_up { theme::with_alpha(theme::surface(), 0xCC) } else { rgb(theme::accent()) };
                            let pill_fg = if st.caught_up { theme::muted() } else { theme::on(theme::accent()) };
                            col.child(
                                div()
                                    .h(u(20.))
                                    .px(u(6.))
                                    .rounded(u(r.status_badge_radius))
                                    .flex()
                                    .items_center()
                                    .bg(pill_bg)
                                    .when(st.caught_up && r.edge_style != crate::design::EdgeStyle::SolidFill, |b| b.border_1().border_color(theme::rim()))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(9.5))
                                    .text_color(rgb(pill_fg))
                                    .child(lbl),
                            )
                        })
                        .when_some(local_tag.filter(|_| show_local_left && display != Display::Cover), |col, tag| {
                            col.child(
                                div()
                                    .px(u(5.))
                                    .py(u(2.))
                                    .rounded(u(r.status_badge_radius))
                                    .bg(theme::with_alpha(theme::surface(), 0xE6))
                                    .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| b.border_1().border_color(theme::rim()))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(9.5))
                                    .text_color(rgb(theme::accent_text()))
                                    .child(tag),
                            )
                        }),
                )
            })
            .when_some(local_tag.filter(|_| !show_local_left && !suppress_top_left && display != Display::Cover), |d, tag| {
                d.child(
                    div()
                        .absolute()
                        .top(u(8.))
                        .right(u(8.))
                        .px(u(5.))
                        .py(u(2.))
                        .rounded(u(r.status_badge_radius))
                        .bg(theme::with_alpha(theme::surface(), 0xE6))
                        .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| b.border_1().border_color(theme::rim()))
                        .font_family(crate::fonts::mono())
                        .text_size(u(9.5))
                        .text_color(rgb(theme::accent_text()))
                        .child(tag),
                )
            })
            .when(((show_lang && lang_code.is_some()) || (show_status && status_lbl.is_some())) && display != Display::Cover && display != Display::Compact && !scrim, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(u(8.))
                        .left(u(8.))
                        .right(u(if show_resume { 42. } else { 8. }))
                        .flex()
                        .flex_wrap()
                        .gap(u(4.))
                        .when_some(show_lang.then_some(lang_code.clone()).flatten(), |d, l| {
                            d.child(div().px(u(5.)).py(u(2.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.5)).text_color(rgb(theme::accent_text())).child(l.to_uppercase()))
                        })
                        .when_some(show_status.then_some(status_lbl).flatten(), |d, st_l| {
                            d.child(div().px(u(5.)).py(u(2.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::muted())).child(st_l))
                        }),
                )
            })
            .when((display == Display::Compact) || (scrim && display != Display::Cover), |d| {
                let grad_top = gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgba(0x00000000), 0.),
                    gpui::linear_color_stop(gpui::rgba(0x000000B0), 1.),
                );
                let grad_low = gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgba(0x00000078), 0.),
                    gpui::linear_color_stop(gpui::rgba(0x000000E8), 1.),
                );
                let scrim_h = if scrim { card_h.min(96.) } else { card_h.min(82.) };
                let show_inline_chips = has_inline_chips;
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(u(scrim_h))
                        .bg(grad_top)
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(gpui::relative(0.72))
                                .bg(grad_low),
                        )
                        .flex()
                        .flex_col()
                        .justify_end()
                        .gap(u(2.))
                        .p(u(8.))
                        .when(show_inline_chips, |b| {
                            b.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(u(4.))
                                    .pb(u(2.))
                                    .when_some(show_lang.then_some(lang_code).flatten(), |d, l| {
                                        d.child(div().px(u(4.)).py(u(1.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::accent_text())).child(l.to_uppercase()))
                                    })
                                    .when_some(show_status.then_some(status_lbl).flatten(), |d, st_l| {
                                        d.child(div().px(u(4.)).py(u(1.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::muted())).child(st_l))
                                    }),
                            )
                        })
                        .child(div().w_full().text_size(u(12.5)).font_weight(FontWeight::SEMIBOLD).line_clamp(2).text_color(rgb(0xFAF7F2)).child(title.clone()))
                        .when(scrim && !self.cards.hide_subtitle, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(6.))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(10.5))
                                    .child(div().flex_none().text_color(gpui::rgba(0xFAF7F2CC)).child(meta_left.clone()))
                                    .child(div().min_w_0().truncate().text_color(rgb(scrim_accent)).child(source_name.clone())),
                            )
                        }),
                )
            })
            .when(show_resume, |d| {
                let resume_bottom = if scrim && !self.cards.hide_subtitle {
                    70.
                } else if has_inline_chips {
                    74.
                } else if display == Display::Compact || scrim {
                    54.
                } else {
                    8.
                };
                d.child(div().absolute().right(u(6.)).bottom(u(resume_bottom))
                    .child(div().id(("resume-cover", i)).size(u(30.)).rounded(u(r.radii.pill)).flex().items_center().justify_center()
                        .bg(rgb(theme::accent())).child(
                            gpui::svg()
                                .path("icons/play.svg")
                                .flex_none()
                                .size(u(12.))
                                .text_color(rgb(theme::on(theme::accent()))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.resume(i, None, cx);
                        }))))
            })
            .when(bulk, |d| {
                d.child(div().absolute().bottom(u(8.)).right(u(8.)).child(select_box(selected)))
            });
        let show_footer = matches!(display, Display::Comfortable | Display::Panorama) && !scrim;
        crate::ui::series_card_frame(("lib", i), &r)
            .w(u(self.card_w))
            .cursor_pointer()
            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
            .child(art)
            .when(show_footer, |d| {
                d.child(div().px(u(if framed { 2. } else { 0. })).h(u(36.)).text_size(u(13.5)).line_height(u(18.)).font_weight(FontWeight::MEDIUM).line_clamp(2).text_ellipsis().child(title))
                    .when(!self.cards.hide_subtitle, |d| {
                        d.child(
                            div()
                                .px(u(if framed { 2. } else { 0. }))
                                .when(card_var == crate::design::Variant::A, |b| {
                                    b.h(u(22.)).pt(u(4.)).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                        b.border_t_1().border_color(rgb(theme::rule()))
                                    })
                                })
                                .when(card_var != crate::design::Variant::A, |b| b.h(u(16.)).line_height(u(16.)).mt(u(-2.)))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(6.))
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.))
                                .child(div().flex_none().text_color(rgb(theme::muted())).child(meta_left))
                                .child(div().min_w_0().truncate().text_color(rgb(theme::accent_text())).child(source_name)),
                        )
                    })
            })
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if !this.bulk_mode {
                    this.menu(i, ev.position, cx);
                }
            }))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                if this.bulk_mode {
                    this.toggle_selected(i, ev.modifiers().shift, cx);
                } else if ev.modifiers().control || ev.modifiers().platform {
                    let key = this.key_of(i);
                    this.pick_first(key, cx);
                } else {
                    this.open(i, cx);
                }
            }))
            .into_any_element()
    }

    fn mark_update(&self, src: &str, name: &str, manga: &Value, chapters: &[Value], cx: &mut Context<Self>) {
        let url = manga["url"].as_str().unwrap_or_default();
        self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            let keys: Vec<String> = match store.get(src, url) {
                Some(s) => s.chapter_keys_in(chapters),
                None => chapters.iter().filter_map(|c| c["url"].as_str().map(str::to_string)).collect(),
            };
            store.update(src, name, manga, cx, |s| s.mark_chapters(&keys, true, duplicates));
        });
    }

    fn updates_day_header(&self, at: i64, series_n: usize, total_n: usize, unread_n: usize, sticky: bool) -> AnyElement {
        let day = crate::manga::local_day(at);
        let today = crate::manga::local_day(now_ms());
        let label = if day == today {
            "TODAY".to_string()
        } else if day == today - 1 {
            "YESTERDAY".to_string()
        } else {
            day_label(at)
        };
        let count_txt = if unread_n > 0 {
            format!("{unread_n} new {}", if unread_n == 1 { "chapter" } else { "chapters" })
        } else {
            format!("{total_n} {}", if total_n == 1 { "chapter" } else { "chapters" })
        };
        div()
            .w_full()
            .px(u(PAD))
            .when(!sticky, |d| d.pt(u(22.)).pb(u(8.)))
            .when(sticky, |d| {
                d.h(u(34.))
                    .bg(rgb(theme::bg()))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .occlude()
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(u(10.))
            .font_family(crate::fonts::mono())
            .text_size(u(11.))
            .child(div().min_w_0().truncate().text_color(rgb(theme::muted())).child(format!("{label} · {series_n} SERIES")))
            .child(div().flex_none().text_color(rgb(theme::faint())).child(count_txt))
            .into_any_element()
    }

    fn update_row(&mut self, u_ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (si, ci) = self.updates[u_ix];
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Compact;
        let image = (!dense).then(|| self.cover_of(si, cx)).flatten();
        let s = &self.series[si];
        let saved = self.on_disk(s, ci);
        let read = self.read_flags[&si][ci];
        let ch = &s.chapters[ci];
        let ch_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
        let ch_val = ch.clone();
        let when = ch["dateUpload"].as_i64().filter(|d| *d > 0).map(|d| ago(d, now_ms())).unwrap_or_default();
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let source_name = s.source_name.clone();
        let ch_installed = {
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            reg.source_for_chapter(&base, ch).installed
        };
        let rail = if read {
            crate::ui::RowRail::None
        } else if saved {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::Unread
        };
        let dl_or_saved = if saved {
            crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).into_any_element()
        } else if ch_installed {
            crate::ui::action_button_compact(SharedString::from(format!("upd-dl-{u_ix}")), "DL", crate::ui::ButtonTone::Secondary)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let s = &this.series[si];
                    let ch = s.chapters[ci].clone();
                    let source = {
                        let reg = this.registry.read(cx);
                        let base = reg.source_or_saved(&s.source, &s.source_name);
                        reg.source_for_chapter(&base, &ch)
                    };
                    if !source.installed {
                        return;
                    }
                    let job = crate::downloads::Job { source, title: s.title().to_string(), manga: s.manga.clone(), chapter: ch };
                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(vec![job], cx));
                }))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let row_h = if dense { r.row_height_px.max(34.) } else { 48. };
        div()
            .w_full()
            .px(u(PAD))
            .child(
                crate::ui::apply_row_rail(
                    div()
                        .id(("upd-row", u_ix))
                        .h(u(row_h))
                        .px(u(10.))
                        .flex()
                        .items_center()
                        .gap(u(if dense { 10. } else { 12. }))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .when(read, |d| d.opacity(0.55))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::surface()))),
                    rail,
                    &r,
                )
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                    .child(div().flex_none().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(if read { theme::line() } else if saved { theme::success() } else { theme::accent() })))
                    .when(!dense, |d| d.child(div().flex_none().child(cover(image, "", 28., 40., 0))))
                    .child(div().w(u(if dense { 200. } else { 220. })).flex_none().truncate().text_size(u(if dense { 12.5 } else { 13.5 })).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().flex_1().min_w_0().truncate().text_size(u(if dense { 12. } else { 13. })).text_color(rgb(theme::body())).child(ch_name))
                    .child(div().w(u(110.)).flex_none().truncate().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(source_name))
                    .child(div().w(u(78.)).flex_none().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(when))
                    .when(!read, |d| {
                        let ch_val = ch_val.clone();
                        d.child(crate::ui::action_button_compact(SharedString::from(format!("upd-mk-{u_ix}")), "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let s = &this.series[si];
                            let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                            this.mark_update(&src, &sname, &manga, std::slice::from_ref(&ch_val), cx);
                        })))
                    })
                    .child(dl_or_saved)
                    .on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx))),
            )
            .into_any_element()
    }

    fn grouped_drop_row(&mut self, gi: usize, cx: &mut Context<Self>) -> AnyElement {
        let (si, chapters, latest_at, day_key) = self.grouped_drops[gi].clone();
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Grouped;
        let image = (!dense).then(|| self.cover_of(si, cx)).flatten();
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| !read[ci]).collect();
        let open_ci = drop_open_target(s, &chapters, read);
        let subtitle_ch = open_ci
            .and_then(|ci| s.chapters[ci]["name"].as_str())
            .or_else(|| {
                chapters
                    .iter()
                    .copied()
                    .max_by_key(|&ci| s.chapters[ci]["dateUpload"].as_i64().unwrap_or(0))
                    .and_then(|ci| s.chapters[ci]["name"].as_str())
            })
            .unwrap_or("Chapter")
            .to_string();
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let source_name = s.source_name.clone();
        let when = if latest_at > 0 { ago(latest_at, now_ms()) } else { String::new() };
        let sub = if when.is_empty() {
            format!("{subtitle_ch} · {source_name}")
        } else {
            format!("{subtitle_ch} · {source_name} · {when}")
        };
        let total = chapters.len();
        let fresh_n = fresh.len();
        let all_saved = !chapters.is_empty() && chapters.iter().all(|&ci| self.on_disk(s, ci));
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let exp_key = if day_key.is_empty() {
            format!("{}\u{1}{}", s.source, s.url())
        } else {
            format!("{}\u{1}{}\u{1}{day_key}", s.source, s.url())
        };
        let expanded = self.expanded_drops.contains(&exp_key);
        let dl_chapters = chapters.clone();
        let mark_chapters = fresh.clone();
        let rail = if fresh_n > 0 {
            crate::ui::RowRail::Unread
        } else if all_saved {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::None
        };
        let dl_label = if total > 1 { "DL all" } else { "DL" };
        let row_h = if dense { r.row_height_px.max(36.) } else { 62. };
        div()
            .w_full()
            .px(u(PAD))
            .child(
                crate::ui::apply_row_rail(
                    div()
                        .id(("gdrop", gi))
                        .h(u(row_h))
                        .px(u(12.))
                        .flex()
                        .items_center()
                        .gap(u(if dense { 10. } else { 12. }))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .when(fresh_n == 0, |d| d.opacity(0.65))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::surface()))),
                    rail,
                    &r,
                )
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                    .when(!dense, |d| d.child(div().flex_none().child(cover(image, "", 36., 50., 0))))
                    .when(dense, |d| {
                        d.child(div().w(u(200.)).flex_none().truncate().text_size(u(12.5)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                            .child(div().flex_1().min_w_0().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(sub.clone()))
                    })
                    .when(!dense, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(u(14.)).truncate().child(title))
                                .child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).truncate().child(sub)),
                        )
                    })
                    .when(total > 1, |d| {
                        let pill_txt = if expanded {
                            "Hide".to_string()
                        } else if fresh_n > 0 {
                            format!("+{fresh_n} new")
                        } else {
                            format!("{total} ch")
                        };
                        let key_toggle = exp_key.clone();
                        d.child(
                            div()
                                .id(("gd-exp", gi))
                                .flex_none()
                                .h(u(24.))
                                .px(u(9.))
                                .rounded(u(r.inline_count_pill_radius))
                                .bg(if expanded { rgb(theme::hover()) } else { theme::wash_rgba(theme::accent()) })
                                .hover(|st| st.bg(rgb(theme::hover())))
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.))
                                .text_color(rgb(if fresh_n > 0 && !expanded { theme::accent_text() } else { theme::muted() }))
                                .cursor_pointer()
                                .child(pill_txt)
                                .child(
                                    gpui::svg()
                                        .path("icons/chevron.svg")
                                        .size(u(10.))
                                        .text_color(rgb(theme::muted()))
                                        .when(expanded, |s| s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if !this.expanded_drops.remove(&key_toggle) {
                                        this.expanded_drops.insert(key_toggle.clone());
                                    }
                                    this.preserve_updates_scroll = true;
                                    this.relayout = true;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!mark_chapters.is_empty(), |d| {
                        d.child(crate::ui::action_button_compact(SharedString::from(format!("gd-mk-{gi}")), "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let s = &this.series[si];
                            let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                            let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                            this.mark_update(&src, &sname, &manga, &chs, cx);
                        })))
                    })
                    .child(if all_saved {
                        crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).into_any_element()
                    } else if any_installable {
                        crate::ui::action_button_compact(SharedString::from(format!("gd-dl-{gi}")), dl_label, crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let s = &this.series[si];
                                let reg = this.registry.read(cx);
                                let base = reg.source_or_saved(&s.source, &s.source_name);
                                let jobs: Vec<_> = dl_chapters
                                    .iter()
                                    .rev()
                                    .filter_map(|&ci| {
                                        let ch = s.chapters[ci].clone();
                                        let source = reg.source_for_chapter(&base, &ch);
                                        source.installed.then(|| crate::downloads::Job {
                                            source,
                                            title: s.title().to_string(),
                                            manga: s.manga.clone(),
                                            chapter: ch,
                                        })
                                    })
                                    .collect();
                                if !jobs.is_empty() {
                                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                }
                            }))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| match open_ci {
                        Some(ci) => this.resume(si, Some(ci), cx),
                        None => this.open(si, cx),
                    })),
            )
            .into_any_element()
    }

    fn grouped_sub_row(&mut self, gi: usize, ci: usize, cx: &mut Context<Self>) -> AnyElement {
        let si = self.grouped_drops[gi].0;
        let s = &self.series[si];
        let ch = &s.chapters[ci];
        let ch_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
        let ch_val = ch.clone();
        let when = ch["dateUpload"].as_i64().filter(|d| *d > 0).map(|d| ago(d, now_ms())).unwrap_or_default();
        let read = self.read_flags[&si][ci];
        let saved = self.on_disk(s, ci);
        let ch_installed = {
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            reg.source_for_chapter(&base, ch).installed
        };
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Grouped;
        let row = crate::ui::apply_row_rail(
            div()
                .id(SharedString::from(format!("gsub-{gi}-{ci}")))
                .h(u(if dense { 34. } else { 40. }))
                .pl(u(if dense { 28. } else { 60. }))
                .pr(u(12.))
                .flex()
                .items_center()
                .gap(u(10.))
                .bg(theme::with_alpha(theme::surface(), 0x80))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .when(read, |d| d.opacity(0.55))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::hover()))),
            if read { crate::ui::RowRail::None } else if saved { crate::ui::RowRail::Saved } else { crate::ui::RowRail::Unread },
            &r,
        )
            .child(div().flex_none().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(if read { theme::line() } else if saved { theme::success() } else { theme::accent() })))
            .child(div().flex_1().min_w_0().truncate().text_size(u(12.5)).text_color(rgb(theme::body())).child(ch_name))
            .child(div().w(u(76.)).flex_none().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(when))
            .when(!read, |d| {
                d.child(crate::ui::action_button_compact(SharedString::from(format!("gsub-mk-{gi}-{ci}")), "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let s = &this.series[si];
                    let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                    this.mark_update(&src, &sname, &manga, std::slice::from_ref(&ch_val), cx);
                })))
            })
            .child(if saved {
                crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).into_any_element()
            } else if ch_installed {
                crate::ui::action_button_compact(SharedString::from(format!("gsub-dl-{gi}-{ci}")), "DL", crate::ui::ButtonTone::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let s = &this.series[si];
                        let ch = s.chapters[ci].clone();
                        let source = {
                            let reg = this.registry.read(cx);
                            let base = reg.source_or_saved(&s.source, &s.source_name);
                            reg.source_for_chapter(&base, &ch)
                        };
                        if !source.installed {
                            return;
                        }
                        let job = crate::downloads::Job { source, title: s.title().to_string(), manga: s.manga.clone(), chapter: ch };
                        crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(vec![job], cx));
                    }))
                    .into_any_element()
            } else {
                div().into_any_element()
            })
            .on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx)));
        div().w_full().px(u(PAD)).child(row).into_any_element()
    }

    fn panorama_drop_card(&mut self, i: usize, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let si = self.drops[i].series;
        let chapters = self.filtered_drop_chapters.get(&i).unwrap_or(&self.drops[i].chapters).clone();
        let image = self.cover_of(si, cx);
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| !read[ci]).collect();
        let open = drop_open_target(s, &chapters, read);
        let latest_ch = open.map(|ci| s.chapters[ci]["name"].as_str().unwrap_or("Chapter").to_string()).unwrap_or_default();
        let extra = chapters.len().saturating_sub(1);
        let dl_chapters = chapters.clone();
        let mark_chapters = fresh.clone();
        let all_saved = !chapters.is_empty() && chapters.iter().all(|&ci| self.on_disk(s, ci));
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let src_name = s.source_name.clone();
        let banner_h = (w * 0.56).clamp(130., 210.);
        let r_pd = crate::design::resolved();
        crate::ui::apply_overlay_rim_stateful(
            div()
                .id(("pdrop", i))
                .h_full()
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                .flex()
                .flex_col()
                .rounded(u(r_pd.radii.card))
                .overflow_hidden()
                .bg(rgb(theme::surface())),
            &r_pd,
        )
            .cursor_pointer()
            .when(r_pd.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.hover(|st| st.border_color(theme::rim_strong()))
            })
            .when(fresh.is_empty(), |d| d.opacity(0.68))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(u(banner_h))
                    .overflow_hidden()
                    .bg(rgb(theme::bg()))
                    .when_some(image, |d, img_data| d.child(gpui::img(img_data).size_full().object_fit(gpui::ObjectFit::Cover)))
                    .child(div().absolute().inset_0().bg(gpui::rgba(0x00000028)))
                    .child(
                        div()
                            .absolute()
                            .top(u(8.))
                            .right(u(8.))
                            .h(u(22.))
                            .px(u(9.))
                            .rounded(u(r_pd.corner_unread_radius))
                            .flex()
                            .items_center()
                            .bg(rgb(if fresh.is_empty() { theme::surface() } else { theme::accent() }))
                            .font_family(crate::fonts::mono())
                            .text_size(u(10.5))
                            .text_color(rgb(if fresh.is_empty() { theme::faint() } else { theme::on(theme::accent()) }))
                            .child(if fresh.is_empty() { "READ".into() } else { format!("{} NEW", fresh.len()) }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .px(u(12.))
                            .pt(u(16.))
                            .pb(u(10.))
                            .bg(gpui::rgba(0x0B0B0CCC))
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(div().truncate().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xFFFFFF)).child(title))
                            .child(div().truncate().text_size(u(11.5)).text_color(gpui::rgba(0xFFFFFFDD)).child(src_name)),
                    ),
            )
            .child(
                div()
                    .px(u(12.))
                    .py(u(10.))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(u(12.5))
                            .text_color(rgb(theme::body()))
                            .child(if extra > 0 { format!("{latest_ch}  +{extra} more") } else { latest_ch }),
                    )
                    .when(!mark_chapters.is_empty(), |d| {
                        d.child(crate::ui::action_button_compact(SharedString::from(format!("pdrop-mk-{i}")), "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let s = &this.series[si];
                            let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                            let (src, sn, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                            this.mark_update(&src, &sn, &manga, &chs, cx);
                        })))
                    })
                    .child(if all_saved {
                        crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).into_any_element()
                    } else if any_installable {
                        crate::ui::action_button_compact(SharedString::from(format!("pdrop-dl-{i}")), if chapters.len() > 1 { "DL all" } else { "DL" }, crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let s = &this.series[si];
                                let reg = this.registry.read(cx);
                                let base = reg.source_or_saved(&s.source, &s.source_name);
                                let jobs: Vec<_> = dl_chapters
                                    .iter()
                                    .rev()
                                    .filter_map(|&ci| {
                                        let ch = s.chapters[ci].clone();
                                        let source = reg.source_for_chapter(&base, &ch);
                                        source.installed.then(|| crate::downloads::Job {
                                            source,
                                            title: s.title().to_string(),
                                            manga: s.manga.clone(),
                                            chapter: ch,
                                        })
                                    })
                                    .collect();
                                if !jobs.is_empty() {
                                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                }
                            }))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            )
            .when_some(open, |d, ci| d.on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx))))
            .into_any_element()
    }

    fn drop_card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let si = self.drops[i].series;
        let chapters = self.filtered_drop_chapters.get(&i).unwrap_or(&self.drops[i].chapters).clone();
        let image = self.cover_of(si, cx);
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let is_new = |ci: usize| !read[ci];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| is_new(ci)).collect();
        let open = drop_open_target(s, &chapters, read);
        let shown = 3;
        let lines: Vec<AnyElement> = chapters
            .iter()
            .take(shown)
            .map(|&ci| {
                let new = is_new(ci);
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .text_size(u(13.5))
                    .text_color(rgb(if new { theme::body() } else { theme::faint() }))
                    .child(div().flex_none().size(u(5.)).rounded(u(crate::design::resolved().radii.pill)).bg(rgb(if new { theme::accent() } else { theme::line() })))
                    .child(div().min_w_0().truncate().child(s.chapters[ci]["name"].as_str().unwrap_or("Chapter").to_string()))
                    .into_any_element()
            })
            .collect();
        let more = chapters.len().saturating_sub(shown);
        let badge = if fresh.is_empty() {
            div().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child("READ")
        } else {
            div()
                .h(u(22.))
                .px(u(9.))
                .rounded(u(crate::design::resolved().corner_unread_radius))
                .flex()
                .items_center()
                .bg(rgb(theme::accent()))
                .font_family(crate::fonts::mono())
                .text_size(u(11.))
                .text_color(rgb(theme::on(theme::accent())))
                .child(format!("{} NEW", fresh.len()))
        };
        let dl_chapters = chapters.clone();
        let mark_chapters = fresh.clone();
        let all_saved = !chapters.is_empty() && chapters.iter().all(|&ci| self.on_disk(s, ci));
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let r_dr = crate::design::resolved();
        let dr_pill = r_dr.radii.pill;
        let dr_border = crate::ui::control_border_color(&r_dr);
        let dr_solid = r_dr.edge_style == crate::design::EdgeStyle::SolidFill;
        let action_btn = move |id: SharedString, icon: &'static str, tip: &'static str| {
            div()
                .id(id)
                .size(u(26.))
                .rounded(u(dr_pill))
                .when(!dr_solid, |d| {
                    d.border_1().border_color(dr_border)
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(gpui::svg().path(icon).size(u(13.)).text_color(rgb(theme::muted())))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
        };
        let card = crate::ui::apply_surface_rim(
            div()
                .id(("drop", i))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                .flex()
                .gap(u(16.))
                .p(u(12.))
                .rounded(u(r_dr.radii.card))
                .overflow_hidden()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::surface()))),
            &r_dr,
            r_dr.radii.card,
        )
            .when(fresh.is_empty(), |d| d.opacity(0.65))
            .child(div().flex_none().child(cover(image, "", 52., 74., 0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(5.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(u(10.))
                            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string()))
                            .child(div().flex_none().text_size(u(12.)).text_color(rgb(theme::faint())).child(s.source_name.clone())),
                    )
                    .children(lines)
                    .when(more > 0, |d| d.child(div().pl(u(13.)).text_size(u(12.5)).text_color(rgb(theme::faint())).child(format!("+{more} more")))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(u(8.))
                    .child(badge)
                    .child(
                        div()
                            .flex()
                            .gap(u(4.))
                            .when(!mark_chapters.is_empty(), |d| {
                                d.child(action_btn(format!("drop-mark-{i}").into(), "icons/check.svg", "Mark read").on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let s = &this.series[si];
                                    let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                                    let (src, url, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                                    this.mark_update(&src, &url, &manga, &chs, cx);
                                })))
                            })
                            .child(if all_saved {
                                crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).into_any_element()
                            } else if any_installable {
                                action_btn(format!("drop-dl-{i}").into(), "icons/download.svg", "Download")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let s = &this.series[si];
                                        let reg = this.registry.read(cx);
                                        let base = reg.source_or_saved(&s.source, &s.source_name);
                                        let title = s.title().to_string();
                                        let jobs: Vec<_> = dl_chapters
                                            .iter()
                                            .rev()
                                            .filter_map(|&ci| {
                                                let ch = s.chapters[ci].clone();
                                                let source = reg.source_for_chapter(&base, &ch);
                                                source.installed.then(|| crate::downloads::Job {
                                                    source,
                                                    title: title.clone(),
                                                    manga: s.manga.clone(),
                                                    chapter: ch,
                                                })
                                            })
                                            .collect();
                                        if !jobs.is_empty() {
                                            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                        }
                                    }))
                                    .into_any_element()
                            } else {
                                div().into_any_element()
                            }),
                    ),
            )
            .when_some(open, |d, ci| d.on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx))));
        card.h_full().into_any_element()
    }
}

fn select_box(on: bool) -> impl IntoElement {
    crate::ui::checkbox(on, crate::ui::ControlState::Normal)
}

/// "SUN 16 NOV" for a date in milliseconds (local timezone).
pub(crate) fn day_label(ms: i64) -> String {
    day_label_from_ymd(&crate::manga::ymd(ms), crate::manga::local_day(ms))
}

fn day_label_from_ymd(ymd: &str, local_day: i64) -> String {
    const DAYS: [&str; 7] = ["THU", "FRI", "SAT", "SUN", "MON", "TUE", "WED"];
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let mut parts = ymd.rsplitn(3, '-');
    let day = parts.next().unwrap_or("").trim_start_matches('0');
    let month = parts.next().unwrap_or("1").parse::<usize>().unwrap_or(1).clamp(1, 12);
    let idx = local_day.rem_euclid(7) as usize;
    format!("{} {day} {}", DAYS[idx], MONTHS[month - 1])
}

fn has_archive_ext(url: &str) -> bool {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    base.rsplit('.').next().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("cbz") || ext.eq_ignore_ascii_case("zip")
    })
}

fn list_cover_h(r: &crate::design::ResolvedDesign) -> f32 {
    if r.density_pad_scale < 0.95 {
        48.
    } else if r.density_pad_scale > 1.05 {
        64.
    } else {
        56.
    }
}

fn card_layout_metrics(card_w: f32, display: Display, hide_subtitle: bool, r: &crate::design::ResolvedDesign) -> (f32, f32, f32, f32, f32) {
    let card_var = r.families.cards;
    let framed = matches!(card_var, crate::design::Variant::B | crate::design::Variant::D);
    let scrim = card_var == crate::design::Variant::C;
    let pad_px = if framed { (6. * r.density_pad_scale).round() } else { 0. };
    let border_px = if card_var == crate::design::Variant::D && r.edge_style != crate::design::EdgeStyle::SolidFill { 2. } else { 0. };
    let cover_w = (card_w - 2. * pad_px - border_px).max(40.);
    let card_h = cover_w * display.aspect();
    let row_pt = (22. * r.density_pad_scale).round();
    let footer_h = if !matches!(display, Display::Comfortable | Display::Panorama) || scrim {
        0.
    } else {
        let gap_px = if framed { (6. * r.density_pad_scale).round() } else { (8. * r.density_pad_scale).round() };
        if hide_subtitle {
            36. + gap_px
        } else if card_var == crate::design::Variant::A {
            36. + 22. + 2. * gap_px
        } else {
            36. + 16. + 2. * gap_px
        }
    };
    let row_tall = card_h + 2. * pad_px + border_px + footer_h + row_pt;
    (pad_px, border_px, cover_w, card_h, row_tall)
}

/// Cover dimmed when caught up with a thin progress bar along the bottom (badges are stacked by `card()`).
fn card_cover(cover: AnyElement, read: Option<f32>, caught_up: bool) -> impl IntoElement {
    let r = crate::design::resolved();
    div().relative().child(cover).when_some(read.or(caught_up.then_some(1.)), |d, f| {
        d.when(caught_up, |d| d.child(div().absolute().inset_0().rounded(u(r.radii.ctrl)).bg(theme::with_alpha(theme::bg(), 0x44))))
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(crate::ui::progress_bar(f, theme::accent())),
            )
    })
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.zoom_seen != crate::zoom() {
            self.zoom_seen = crate::zoom();
            self.list.remeasure();
        }
        let width = crate::content_width(window);
        if self.settle == 0 && self.held.is_some() {
            let now = self.list.logical_scroll_top();
            if *self.rest.get_or_insert(now) != now {
                self.held = None;
            }
        }
        let width_changed = self.width != width && self.width > 0.;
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
            self.dupe_count = dupe_groups.iter().map(Vec::len).sum();
            self.dupe_indices = dupe_groups.into_iter().flatten().collect();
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
                let today = crate::manga::local_day(now_ms());
                self.today_count = updates.iter().filter(|u| crate::manga::local_day(u.2) == today).count();
                self.fresh_total = updates
                    .iter()
                    .filter(|(si, ci, _)| !flags_cache.get(si).and_then(|f| f.get(*ci)).copied().unwrap_or(false))
                    .count();
                self.updates_total_available = updates.len();
                let lim = self.updates_limit.max(UPDATES);
                if updates.len() > lim {
                    updates.select_nth_unstable_by_key(lim, |u| (-u.2, u.0, u.1));
                    updates.truncate(lim);
                }
                updates.sort_by_key(|u| (-u.2, u.0, u.1));
                self.updates = updates.iter().map(|&(s, c, _)| (s, c)).collect();
                self.read_flags = flags_cache;
                let mut drops: Vec<Drop> = vec![];
                for (si, ci, at) in updates {
                    let day = crate::manga::ymd(at);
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
        let cols = self.cards.columns.min(10);
        let (new_cols, new_card_w) = if !self.updates_page && self.display == Display::List {
            (1, (width / crate::zoom() - 2. * PAD).max(1.))
        } else if cols == 0 {
            grid(width, PAD, GAP, self.card_size.width())
        } else {
            let inner = width / crate::zoom() - 2. * PAD - GAP * (cols - 1) as f32;
            (cols, (inner / cols as f32).max(1.))
        };
        if width_changed && new_cols != self.cols {
            self.settle = SCROLL_SETTLE;
        }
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
            let dupe_set = self.show_dupes.then_some(&self.dupe_indices);
            let matching_indices: Vec<usize> = (0..self.library_len)
                .filter(|&i| self.matches_filters_for(i, dupe_set, cx))
                .collect();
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
                let ch_matches = |si: usize, ci: usize| -> bool {
                    let s = &self.series[si];
                    match self.updates_filter {
                        UpdatesFilter::All => true,
                        UpdatesFilter::Unread => !self.read_flags[&si][ci],
                        UpdatesFilter::Started => s.progress.is_some() || s.marks.values().any(|&r| r),
                        UpdatesFilter::Downloaded => self.on_disk(s, ci),
                        UpdatesFilter::Bookmarked => self
                            .store
                            .read(cx)
                            .get(&s.source, s.url())
                            .is_some_and(|full| full.is_chapter_bookmarked(&s.chapters[ci])),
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
                        let day = crate::manga::ymd(at);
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
                updates_tall_hint = if use_dense {
                    crate::design::resolved().row_height_px.max(30.)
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
                let cols = ((avail + 12.) / 380.).floor().clamp(1., 3.) as usize;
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
                updates_tall_hint = if self.updates_view == UpdatesView::Panorama {
                    (self.drop_w * 0.56).clamp(130., 210.) + 68.
                } else {
                    176.
                };
            }
            if self.updates_total_available > self.updates_limit {
                items.push(Item::LoadMoreUpdates(self.updates_total_available - self.updates_limit));
            }
        } else {
            let density_key = (crate::design::resolved().density_pad_scale * 100.).round() as u32;
            let shape = (!self.shelf.is_empty(), undo_count > 0, density_key);
            if self.shelf_shape != shape {
                self.shelf_shape = shape;
                self.list.remeasure();
            }
            if shape.0 || shape.1 {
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
            (list_cover_h(&r_tall) + 2. * pad_y_list).max(r_tall.row_height_px) + 1.
        } else {
            card_layout_metrics(self.card_w, self.display, self.cards.hide_subtitle, &r_tall).4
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
            self.list.splice(1..self.kept - 1, keep - 2);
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
                        .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Unlock hidden categories"))
                        .child(self.pin_input.clone())
                        .when(!self.pin_err.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.pin_err.clone())))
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
            crate::ui::modal_backdrop("smart-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.smart_open = false;
                    this.smart_err.clear();
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell("smart-dialog", 420.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Dynamic smart categories"))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Auto-populated shelves using Library query syntax (&&, ||, !, genre:, status:, src:, tracked:, author:, artist:)."))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("NAME"))
                        .child(self.smart_name.clone())
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("QUERY"))
                        .child(self.smart_query.clone())
                        .when(!self.smart_err.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::danger_text())).child(self.smart_err.clone())))
                        .when(!existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("smart-list")
                                    .max_h(u(260.))
                                    .overflow_y_scroll()
                                    .pt(u(6.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(6.))
                                    .children(existing.into_iter().map(|dc| {
                                        let del_id = dc.id;
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(8.))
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
                                            .child(crate::ui::action_button_compact(SharedString::from(format!("smart-del-{del_id}")), "Delete", crate::ui::ButtonTone::Danger).on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |s, cx| {
                                                    s.edit_prefs(cx, |p| {
                                                        p.library_options.dynamic_categories.retain(|x| x.id != del_id);
                                                        p.library_options.categories.remove(&(-del_id));
                                                    });
                                                });
                                                if this.dynamic_cat == Some(del_id) {
                                                    this.dynamic_cat = None;
                                                }
                                                this.built_view = None;
                                                this.relayout = true;
                                                cx.notify();
                                            })))
                                    })),
                            )
                        })
                        .child(
                            div()
                                .pt(u(4.))
                                .flex()
                                .justify_end()
                                .gap(u(8.))
                                .child(crate::ui::action_button("smart-cancel", "Close", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.smart_open = false;
                                    this.smart_err.clear();
                                    cx.notify();
                                })))
                                .child(crate::ui::action_button("smart-save", "Add category", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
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
                    crate::ui::modal_shell("presets-dialog", 440.)
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Saved view presets"))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Save the active search query, filters, sort order, and layout as a reusable preset."))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("PRESET NAME"))
                        .child(self.preset_name.clone())
                        .when(!self.preset_err.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::danger_text())).child(self.preset_err.clone())))
                        .when(!existing.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("presets-list")
                                    .max_h(u(260.))
                                    .overflow_y_scroll()
                                    .pt(u(6.))
                                    .border_t_1()
                                    .border_color(rgb(theme::rule()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(6.))
                                    .children(existing.into_iter().map(|pr| {
                                        let del_id = pr.id;
                                        let apply_pr = pr.clone();
                                        let mut parts = vec![
                                            Sort::from_key(&pr.sort).label().to_string(),
                                            if pr.reversed { "rev" } else { "std" }.into(),
                                            Display::from_key(&pr.display).label().into(),
                                            CardSize::from_key(&pr.size).label().into(),
                                        ];
                                        if !pr.filter.is_empty() {
                                            parts.push(pr.filter.clone());
                                        }
                                        if pr.filter_or {
                                            parts.push("OR".into());
                                        }
                                        if !pr.tracker_statuses.is_empty() {
                                            parts.push(format!("{} trk", pr.tracker_statuses.len()));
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
                                                    .child(div().truncate().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(summary)),
                                            )
                                            .child(crate::ui::action_button_compact(SharedString::from(format!("preset-apply-{del_id}")), "Apply", crate::ui::ButtonTone::Primary).on_click(cx.listener(move |this, _, _, cx| {
                                                this.apply_preset(&apply_pr, cx);
                                                this.presets_open = false;
                                                cx.notify();
                                            })))
                                            .child(crate::ui::action_button_compact(SharedString::from(format!("preset-del-{del_id}")), "Delete", crate::ui::ButtonTone::Danger).on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |s, cx| {
                                                    s.edit_prefs(cx, |p| p.library_options.presets.retain(|x| x.id != del_id));
                                                });
                                                cx.notify();
                                            })))
                                    })),
                            )
                        })
                        .child(
                            div()
                                .pt(u(4.))
                                .flex()
                                .justify_end()
                                .gap(u(8.))
                                .child(crate::ui::action_button("presets-cancel", "Close", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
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
        if top_ix > 0 && (self.skipped_open || self.update_menu_open) {
            self.skipped_open = false;
            self.update_menu_open = false;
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
                    .children(bot_bulk),
            )
            .children(pin_modal)
            .children(smart_modal)
            .children(presets_modal)
            .children(self.dupes_modal(cx))
            .children(self.error_drawer(cx))
            .children(self.panel(cx))
    }
}

/// Union-find grouping library series by normalized title key (raw + override) OR shared `(tracker > 0, media_id > 0)`.
fn duplicate_indices_union(series: &[Series], ov_titles: &[Option<String>]) -> Vec<Vec<usize>> {
    let n = series.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let union = |p: &mut [usize], a: usize, b: usize| {
        let (ra, rb) = (find(p, a), find(p, b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            p[hi] = lo;
        }
    };
    let mut by_title: HashMap<String, usize> = HashMap::new();
    let mut by_track: HashMap<(i64, i64), usize> = HashMap::new();
    for (i, s) in series.iter().enumerate() {
        let raw_key = Series::title_key(s.title());
        if !raw_key.is_empty() {
            if let Some(&prev) = by_title.get(&raw_key) {
                union(&mut parent, prev, i);
            } else {
                by_title.insert(raw_key.clone(), i);
            }
        }
        if let Some(ov_t) = ov_titles.get(i).and_then(|o| o.as_deref()) {
            let ov_key = Series::title_key(ov_t);
            if !ov_key.is_empty() && ov_key != raw_key {
                if let Some(&prev) = by_title.get(&ov_key) {
                    union(&mut parent, prev, i);
                } else {
                    by_title.insert(ov_key, i);
                }
            }
        }
        for t in &s.tracks {
            if t.tracker > 0 && t.media_id > 0 {
                let tk = (t.tracker, t.media_id);
                if let Some(&prev) = by_track.get(&tk) {
                    union(&mut parent, prev, i);
                } else {
                    by_track.insert(tk, i);
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }
    groups.into_values().filter(|v| v.len() > 1).collect()
}

fn duplicate_reason(series: &[Series], ov_titles: &[Option<String>], indices: &[usize]) -> String {
    let mut same_title = false;
    let mut same_track = false;
    let mut titles = HashSet::new();
    let mut tracks = HashSet::new();
    for &i in indices {
        let raw_key = Series::title_key(series[i].title());
        if !raw_key.is_empty() && !titles.insert(raw_key.clone()) {
            same_title = true;
        }
        if let Some(ov_t) = ov_titles.get(i).and_then(|o| o.as_deref()) {
            let ov_key = Series::title_key(ov_t);
            if !ov_key.is_empty() && ov_key != raw_key && !titles.insert(ov_key) {
                same_title = true;
            }
        }
        for t in &series[i].tracks {
            if t.tracker > 0 && t.media_id > 0 && !tracks.insert((t.tracker, t.media_id)) {
                same_track = true;
            }
        }
    }
    match (same_title, same_track) {
        (true, true) => "title + tracker".into(),
        (false, true) => "same tracker".into(),
        _ => "same title".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        r.families.cards = crate::design::Variant::D;
        let (pad_d, border_d, cover_d, h_d, tall_d) = card_layout_metrics(200., Display::Comfortable, false, &r);
        assert_eq!((pad_d, border_d, cover_d), (6., 2., 186.));
        assert!((tall_d - (h_d + 12. + 2. + 64. + 22.)).abs() < 0.01);

        r.edge_style = crate::design::EdgeStyle::SolidFill;
        let (_, border_solid, _, _, _) = card_layout_metrics(200., Display::Comfortable, false, &r);
        assert_eq!(border_solid, 0.);

        r.edge_style = crate::design::EdgeStyle::PureWash;
        r.families.cards = crate::design::Variant::A;
        let (pad_a, border_a, cover_a, h_a, tall_a) = card_layout_metrics(200., Display::Comfortable, false, &r);
        assert_eq!((pad_a, border_a, cover_a), (0., 0., 200.));
        assert!((tall_a - (h_a + 74. + 22.)).abs() < 0.01);

        r.families.cards = crate::design::Variant::C;
        let (_, _, _, h_c, tall_c) = card_layout_metrics(200., Display::Comfortable, false, &r);
        assert!((tall_c - (h_c + 22.)).abs() < 0.01);

        let (_, _, cover_p, h_p, _) = card_layout_metrics(200., Display::Panorama, false, &r);
        assert!((h_p - cover_p * 0.65).abs() < 0.01);
        assert_eq!(crate::ui::series_card_cover_w(200., &r), cover_p);
        r.families.cards = crate::design::Variant::D;
        assert_eq!(crate::ui::series_card_cover_w(200., &r), cover_d);
        r.density_pad_scale = 7. / 6.;
        assert_eq!(crate::ui::series_card_cover_w(200., &r), 184.);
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
}

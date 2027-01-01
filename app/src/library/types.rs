//! Shared types, constants, enums, and small helpers for the library screen.

use super::*;

pub(super) const PAD: f32 = crate::ui::PAGE_PAD;
/// Cap the combined feed after counting all releases today.
pub(super) const UPDATES: usize = 500;
pub(super) const CONTINUE_READING_SIZE: usize = 10;
/// Consecutive non-404/410 failures before a check skips the rest of a source.
pub(super) const TRIES: usize = 3;
/// Cap back-catalog auto-downloads per series per check so a broken source cannot flood the queue.
pub(super) const AUTO_DL_CAP: usize = 5;

#[derive(Clone)]
pub(super) struct Failing {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) run: usize,
    pub(super) error: String,
    pub(super) failed: Vec<String>,
    pub(super) left: Vec<String>,
}

impl Failing {
    pub(super) fn skips(all: &mut [Failing], source: &str, url: &str) -> bool {
        let Some(f) = all.iter_mut().find(|f| f.id == source && f.run >= TRIES) else {
            return false;
        };
        f.left.push(url.into());
        true
    }

    pub(super) fn note(all: &mut Vec<Failing>, id: &str, name: &str, url: &str, error: Option<&str>) {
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

pub(super) fn is_transient_rate_error(err: &str) -> bool {
    err == crate::RATE_LIMITED
        || err.contains("HTTP error 429")
        || err.contains("HTTP error 503")
        || err.contains("Too Many Requests")
        || err.contains("Service Unavailable")
}

/// Picks the earliest unread chapter by `(chapterNumber, dateUpload)` (or newest overall if all read).
pub(super) fn drop_open_target(s: &Series, chapters: &[usize], read: &[bool]) -> Option<usize> {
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

/// Picks the newest unread chapter by `(chapterNumber, dateUpload)` (or newest overall if all read)
/// so Updates Cards, Grouped, and Panorama all display the same headline chapter (`Lab v2` `target=newest`).
pub(super) fn drop_display_chapter(s: &Series, chapters: &[usize], read: &[bool]) -> Option<usize> {
    let key = |ci: usize| {
        let c = &s.chapters[ci];
        let num = crate::migrate::chapter_number(c).unwrap_or(-1.);
        let at = c["dateUpload"].as_i64().unwrap_or(0);
        (num, at, ci)
    };
    let pick_max = |iter: Box<dyn Iterator<Item = usize> + '_>| {
        iter.max_by(|&a, &b| {
            let (na, da, ia) = key(a);
            let (nb, db, ib) = key(b);
            na.total_cmp(&nb).then_with(|| da.cmp(&db)).then_with(|| ib.cmp(&ia))
        })
    };
    pick_max(Box::new(chapters.iter().copied().filter(|&ci| !read.get(ci).copied().unwrap_or(false))))
        .or_else(|| pick_max(Box::new(chapters.iter().copied())))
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

pub struct GoLibrarySettings;

pub struct OpenMangaChapters(pub crate::browse::OpenManga);

pub struct BulkMigrate(pub Vec<Series>);

pub struct Notice(pub String, pub bool);

#[derive(Clone)]
pub(super) enum Item {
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

pub(super) const SCROLL_SETTLE: u8 = 2;

/// What to keep in view when opening a panel changes columns or series come/go.
pub(super) struct Held {
    pub(super) top: ListOffset,
    pub(super) first: Option<Spot>,
    pub(super) opened: Option<Spot>,
    pub(super) width: f32,
    pub(super) cols: usize,
    pub(super) tall: Pixels,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Spot {
    Day(usize),
    Card(SeriesKey),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Filter {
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
    pub(super) const ALL: [Filter; 13] = [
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

    pub(super) fn key(self) -> &'static str {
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

    pub(super) fn from_key(s: &str) -> Self {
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

    pub(super) fn label(self) -> &'static str {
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
pub(super) enum UpdatesFilter {
    All,
    Unread,
    Started,
    Downloaded,
    Bookmarked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum UpdatesView {
    Compact,
    Cards,
    Grouped,
    Panorama,
}

impl UpdatesView {
    pub(super) fn from_key(s: &str) -> Self {
        match s {
            "compact" => UpdatesView::Compact,
            "cards" => UpdatesView::Cards,
            "panorama" => UpdatesView::Panorama,
            _ => UpdatesView::Grouped,
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            UpdatesView::Compact => "compact",
            UpdatesView::Cards => "cards",
            UpdatesView::Grouped => "grouped",
            UpdatesView::Panorama => "panorama",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            UpdatesView::Compact => 0,
            UpdatesView::Cards => 1,
            UpdatesView::Grouped => 2,
            UpdatesView::Panorama => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Display {
    Comfortable,
    Compact,
    Cover,
    Panorama,
    List,
}

impl Display {
    pub(super) const ALL: [Display; 5] = [Display::Comfortable, Display::Compact, Display::Cover, Display::Panorama, Display::List];

    pub(super) fn key(self) -> &'static str {
        match self {
            Display::Comfortable => "",
            Display::Compact => "compact",
            Display::Cover => "cover",
            Display::Panorama => "panorama",
            Display::List => "list",
        }
    }

    pub(super) fn from_key(s: &str) -> Self {
        match s {
            "compact" => Display::Compact,
            "cover" => Display::Cover,
            "panorama" => Display::Panorama,
            "list" => Display::List,
            _ => Display::Comfortable,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Display::Comfortable => "Standard",
            Display::Compact => "Dense",
            Display::Cover => "Cover only",
            Display::Panorama => "Panorama",
            Display::List => "List",
        }
    }

    pub(super) fn short_label(self) -> &'static str {
        match self {
            Display::Comfortable => "Std",
            Display::Compact => "Dense",
            Display::Cover => "Cover",
            Display::Panorama => "Pano",
            Display::List => "List",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CardSize {
    Small,
    Normal,
    Large,
}

impl CardSize {
    #[cfg(test)]
    pub(super) const ALL: [CardSize; 3] = [CardSize::Small, CardSize::Normal, CardSize::Large];

    pub(super) fn key(self) -> &'static str {
        match self {
            CardSize::Small => "small",
            CardSize::Normal => "",
            CardSize::Large => "large",
        }
    }

    pub(super) fn from_key(s: &str) -> Self {
        match s {
            "small" => CardSize::Small,
            "large" => CardSize::Large,
            _ => CardSize::Normal,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            CardSize::Small => "Small",
            CardSize::Normal => "Normal",
            CardSize::Large => "Large",
        }
    }

    pub(super) fn width(self) -> f32 {
        match self {
            CardSize::Small => 136.,
            CardSize::Normal => CARD_W,
            CardSize::Large => 206.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Sort {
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
    pub(super) fn key(self) -> &'static str {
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

    pub(super) fn from_key(s: &str) -> Self {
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

    pub(super) fn label(self) -> &'static str {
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

    pub(super) fn directions(self) -> [&'static str; 2] {
        match self {
            Sort::LastRead | Sort::LatestChapter | Sort::DateAdded | Sort::Checked | Sort::Fetched => ["Newest ↓", "Oldest ↑"],
            Sort::MostNew | Sort::Unread | Sort::Total | Sort::TagPriority => ["Most ↓", "Fewest ↑"],
            Sort::Random => ["Shuffle", "Reverse"],
            Sort::Title => ["A–Z ↑", "Z–A ↓"],
        }
    }

    pub(super) const ALL: [Sort; 11] = [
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
pub(super) struct Drop {
    pub(super) at: i64,
    pub(super) day: String,
    pub(super) series: usize,
    pub(super) chapters: Vec<usize>,
}

pub(super) type UpdateTarget = (Source, Value, Arc<Vec<Value>>, bool);
pub(super) type SeriesKey = (String, String);

pub(super) fn load_update_errors(path: &std::path::Path) -> HashMap<SeriesKey, String> {
    let Ok(bytes) = std::fs::read(path) else {
        return HashMap::new();
    };
    let Ok(entries) = serde_json::from_slice::<Vec<(String, String, String)>>(&bytes) else {
        return HashMap::new();
    };
    entries.into_iter().map(|(s, u, m)| ((s, u), m)).collect()
}

#[derive(Default)]
pub(super) struct UpdateErrors {
    pub(super) messages: HashMap<SeriesKey, String>,
    pub(super) open: bool,
}

impl UpdateErrors {
    pub(super) fn begin(&mut self, only: Option<&BTreeSet<SeriesKey>>) {
        if let Some(keys) = only {
            self.messages.retain(|key, _| !keys.contains(key));
        } else {
            self.messages.clear();
        }
    }
}


#[derive(PartialEq)]
pub(super) struct ViewKey {
    pub(super) category: Option<i64>,
    pub(super) dynamic_cat: Option<i64>,
    pub(super) group: Group,
    pub(super) group_key: String,
    pub(super) filter: Filters,
    pub(super) filter_or: bool,
    pub(super) tracker_statuses: Vec<i64>,
    pub(super) sort: Sort,
    pub(super) reversed: bool,
    pub(super) query: String,
    pub(super) updates_filter: UpdatesFilter,
    pub(super) updates_view: UpdatesView,
    pub(super) show_hidden_cats: bool,
    pub(super) show_dupes: bool,
    pub(super) smart_query_active: String,
    pub(super) dynamic_cats_key: Vec<(i64, String)>,
    pub(super) tag_sort_key: String,
    pub(super) updates_variant: crate::design::Variant,
}

impl Item {
    pub(super) fn cards(&self, cols: usize) -> std::ops::Range<usize> {
        match self {
            Item::Row(r) => r * cols..(r + 1) * cols,
            Item::Line(i) => *i..*i + 1,
            _ => 0..0,
        }
    }

    pub(super) fn spot(&self, lib: &Library) -> Option<Spot> {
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

    pub(super) fn holds(&self, spot: &Spot, lib: &Library) -> bool {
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


//! Migration, as in Mihon: move or copy a saved series to another source, keeping your place.

use crate::catalog::chip;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover};
use crate::ext_settings::{Close, ExtSettings};
use crate::extensions::{site_of, split_sites};
use crate::filters::{self, Filtered, Path};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::{Registry, SourceInfo};
use crate::store::{
    ChapterProgress, Progress, Series, Store, ago, default_visible_for, now_ms, scanlator,
    scanlator_counts,
};
use crate::{Source, design, theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, Window, div, prelude::FluentBuilder, rgb,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

const CARD: f32 = 0.7; // result covers at 70% of a library card
/// Maximum concurrent source searches to avoid memory spikes and rate limits.
const MAX_PARALLEL_SOURCES: usize = 5;
/// The side-by-side comparison sits beside results at least this wide.
const ROOMY: f32 = 800.;
const SIDE: f32 = 340.;
const ONLY_HERE: &str = "For this search only. Browse isn't affected.";

pub enum MigrateEvent {
    Cancel,
    Done { source: Source, manga: Value, migrated_count: usize },
}

enum Found {
    Searching,
    Results {
        items: Vec<Value>,
        page: u32,
        has_more: bool,
        loading_more: bool,
        load_more_error: Option<String>,
    },
    Failed(String),
}

struct Target {
    source: Source,
    found: Found,
    /// Counts searches so late RPC replies are ignored.
    asked: u64,
    /// Snapshot of the query and filters that produced page 1 (used by `load_more`).
    searched_query: String,
    searched_filters: Vec<Value>,
    shelf: ScrollHandle,
    slide: Option<Task<()>>,
    /// Filters in use for this source row, and their starting defaults.
    filters: Vec<Value>,
    defaults: Vec<Value>,
    filters_loaded: bool,
}

impl Target {
    fn new(source: Source) -> Self {
        Target {
            source,
            found: Found::Searching,
            asked: 0,
            searched_query: String::new(),
            searched_filters: vec![],
            shelf: ScrollHandle::new(),
            slide: None,
            filters: vec![],
            defaults: vec![],
            filters_loaded: false,
        }
    }
}

/// The open per-source filters drawer, applied when searching again.
struct Draft {
    source: Source,
    note: &'static str,
    error: Option<String>,
    filters: Vec<Value>,
    inputs: HashMap<Path, Entity<TextInput>>,
    _input_subs: Vec<Subscription>,
    scroll: ScrollHandle,
}

/// `(source_id, manga_url)` key identifying a candidate match preview.
type Key = (String, String);

enum Preview {
    Loading,
    Ready(Arc<Match>),
    Failed(String),
}

/// What a source has of a series.
struct Side {
    /// Releases of one chapter by several groups count once.
    count: usize,
    latest: String,
    date: i64,
    groups: Vec<String>,
}

impl Side {
    fn of(counted: &[Value], all: &[Value]) -> Self {
        let number = |c: &Value| chapter_number(c).unwrap_or(-1.);
        // The first of equals, since the newest comes first.
        let latest = counted
            .iter()
            .rev()
            .max_by(|a, b| number(a).total_cmp(&number(b)));
        Side {
            count: counted.len(),
            latest: latest.map(label).unwrap_or_default(),
            date: latest.and_then(|c| c["dateUpload"].as_i64()).unwrap_or(0),
            groups: scanlator_counts(all).into_iter().map(|(g, _)| g).collect(),
        }
    }
}

/// A picked candidate series and what would carry over to it.
struct Match {
    source: Source,
    manga: Value,
    chapters: Vec<Value>,
    side: Side,
    carried: Carried,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CarryPlan {
    read: Vec<String>,
    unread: Vec<String>,
    bookmarks: Vec<String>,
    chapter_progress: Vec<(String, ChapterProgress)>,
    matched_read: usize,
    total_read: usize,
}

struct Carried {
    progress: Option<Progress>,
    plan: CarryPlan,
    /// Summary of the read chapters carried over (e.g. "Chapters 1–29").
    note: Option<String>,
}

impl Carried {
    fn new(from: &Series, new_src: &str, chapters: &[Value], count: usize) -> Self {
        let plan = carry_scoped(from, new_src, chapters);
        let urls: HashSet<&str> = plan.read.iter().map(String::as_str).collect();
        let new_col = crate::store::colliding_chapter_urls(new_src, chapters);
        let mut read_nums: Vec<f64> = Vec::new();
        let mut unnumbered = 0usize;
        let mut matched_buckets: HashSet<String> = HashSet::new();
        for c in chapters {
            let k = crate::store::chapter_state_key_with(new_src, c, new_col.as_ref());
            if urls.contains(k.as_ref()) {
                let b = if let Some(n) = chapter_num_key(c) {
                    format!("n:{n}")
                } else {
                    unnumbered += 1;
                    format!("s:{}", c["name"].as_str().unwrap_or("").trim().to_lowercase())
                };
                if matched_buckets.insert(b)
                    && let Some(n) = chapter_number(c)
                {
                    read_nums.push(n);
                }
            }
        }
        let matched_entries = matched_buckets.len();
        let note = if matched_entries == 0 {
            None
        } else if count > 1
            && plan.total_read > 0
            && plan.matched_read == plan.total_read
            && matched_entries >= count
        {
            Some(format!("All {count} chapters"))
        } else if plan.total_read > 0 && plan.matched_read < plan.total_read {
            Some(format!(
                "{} of {} read chapters",
                plan.matched_read, plan.total_read
            ))
        } else if unnumbered == 0 && !read_nums.is_empty() && plan.matched_read == 1 {
            Some(format!(
                "Chapter {}",
                fmt_num(read_nums[0])
            ))
        } else {
            let noun = if plan.matched_read == 1 { "chapter" } else { "chapters" };
            Some(format!("{} {noun}", plan.matched_read.max(matched_entries)))
        };
        let progress = from
            .progress
            .as_ref()
            .and_then(|p| map_progress_scoped(p, &from.source, &from.chapters, new_src, chapters));
        Carried { progress, plan, note }
    }
}

/// Whether reading progress carries over cleanly, and a short explanation.
fn verdict(
    from: &Series,
    new_src: &str,
    target_chapters: &[Value],
    carried: &Carried,
    with_chapters: bool,
) -> (bool, &'static str, String) {
    const KEPT: &str = "Your progress carries over";
    const PARTIAL: &str = "Partial progress carries over";
    const LOST: &str = "Your progress won't carry over";
    let has_read = from.marks.values().any(|read| *read);
    let has_unread = from.marks.values().any(|read| !*read);
    let has_bm_or_cp = !from.bookmarks.is_empty() || !from.chapter_progress.is_empty();
    if from.progress.is_none() && !has_read && !has_bm_or_cp {
        if has_unread {
            if !with_chapters {
                return (false, LOST, "Chapters isn't included below.".into());
            }
            if !carried.plan.unread.is_empty() {
                let n = carried.plan.unread.len();
                return (true, "Unread marks carry over", format!("{n} unread {} carry over.", if n == 1 { "mark" } else { "marks" }));
            }
            return (false, LOST, "None of the unread marks matched here.".into());
        }
        return (true, "Nothing read yet", "There's no progress to carry over.".into());
    }
    if !with_chapters {
        return (false, LOST, "Chapters isn't included below.".into());
    }
    if target_chapters.is_empty() {
        let why = match &from.progress {
            Some(p) => format!("No chapters returned (currently on {}). Existing chapters won't be overwritten.", reading(p, &from.source, &from.chapters)),
            None => "No chapters returned. Existing chapters won't be overwritten.".into(),
        };
        return (false, LOST, why);
    }
    let stay_verb = |n: &str| {
        if n.starts_with("Chapter ") || n == "1 chapter" {
            "stays"
        } else {
            "stay"
        }
    };
    let lost_extra = || {
        let lost_bm = !from.bookmarks.is_empty() && carried.plan.bookmarks.is_empty();
        let lost_cp = !from.chapter_progress.is_empty() && carried.plan.chapter_progress.is_empty();
        match (lost_bm, lost_cp) {
            (true, true) => " Bookmarks and saved page marks didn't match.",
            (true, false) => " Bookmarks didn't match.",
            (false, true) => " Saved page marks didn't match.",
            (false, false) => "",
        }
    };
    match (&from.progress, &carried.progress, &carried.note) {
        (Some(p), None, note) => {
            let marked = note
                .as_ref()
                .map(|n| format!(" {n} {} read.", stay_verb(n)))
                .unwrap_or_default();
            (false, LOST, format!("There's no {} here.{marked}", reading(p, &from.source, &from.chapters)))
        }
        (None, _, None) if carried.plan.total_read > 0 => {
            (false, LOST, "None of the chapters you've read are here.".into())
        }
        (None, _, None) => {
            let matched_extra = carried.plan.bookmarks.len() + carried.plan.chapter_progress.len();
            if matched_extra > 0 {
                (true, "Bookmarks & progress carry over", format!("{matched_extra} matching {} carry over.", if matched_extra == 1 { "entry" } else { "entries" }))
            } else {
                (false, LOST, "None of the saved bookmarks or page marks matched here.".into())
            }
        }
        (_, _, Some(note)) if carried.plan.matched_read < carried.plan.total_read => {
            (false, PARTIAL, format!("{note} {} read.{}", stay_verb(note), lost_extra()))
        }
        (_, _, Some(note)) => {
            let extra = lost_extra();
            let title = if extra.is_empty() { KEPT } else { PARTIAL };
            (extra.is_empty(), title, format!("{note} {} read.{extra}", stay_verb(note)))
        }
        (_, Some(p), None) => {
            let extra = lost_extra();
            let title = if extra.is_empty() { KEPT } else { PARTIAL };
            (extra.is_empty(), title, format!("Continues from {}.{extra}", reading(p, new_src, target_chapters)))
        }
    }
}

pub struct Migrate {
    scroll: gpui::ScrollHandle,
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    from: Series,
    from_display_title: String,
    queue: Vec<Series>,
    done_count: usize,
    migrated_count: usize,
    total_count: usize,
    delete_downloads: bool,
    /// The source being left, and how many of its chapters are downloaded locally.
    old: Source,
    downloaded: usize,
    dl_gen: u64,
    /// What the old source has.
    side: Side,
    side_scroll: ScrollHandle,
    targets: Vec<Target>,
    picked: Option<(usize, usize)>,
    query: Entity<TextInput>,
    covers: Covers,
    previews: HashMap<Key, Preview>,
    preview_gen: u64,
    preview_tokens: HashMap<Key, u64>,
    draft: Option<Draft>,
    /// The open per-source settings drawer, and its source info.
    settings: Option<(Entity<ExtSettings>, SourceInfo, Subscription)>,
    /// Finishes migrating once the picked series' chapters load (`keep_old`).
    pending: Option<(Key, bool)>,
    status: SharedString,
    busy: bool,
    confirm_del_dl: Option<std::time::Instant>,
    confirm_del_dl_task: Option<Task<()>>,
    confirm_cancel_q: Option<std::time::Instant>,
    confirm_cancel_q_task: Option<Task<()>>,
    debounce_task: Option<Task<()>>,
    last_query: String,
    _subs: Vec<Subscription>,
}

impl EventEmitter<MigrateEvent> for Migrate {}

impl Migrate {
    #[allow(dead_code)]
    pub fn new(from: Series, registry: &Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        Self::mass(from, vec![], registry, store, cache, cx)
    }

    pub fn mass(mut from: Series, queue: Vec<Series>, registry: &Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        ensure_from_chapters(&mut from, &store, cx);
        from.migrate_read_marks();
        let total_count = queue.len() + 1;
        let title = from.title().to_string();
        let from_display_title = store.read(cx).display_title(&from.source, from.url(), &title).to_string();
        let query = cx.new(|cx| {
            let mut t = TextInput::new("Search for…", cx);
            t.text = title.clone();
            t
        });
        let targets = others(registry, &store, &from.source, cx).into_iter().map(Target::new).collect();
        let old = registry.read(cx).source_or_saved(&from.source, &from.source_name);
        let side = Side::of(&from.counted(), &from.chapters);
        let last_query = title.trim().to_string();
        let subs = vec![
            cx.subscribe(&query, |this, _, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Submit) {
                    return;
                }
                this.debounce_task = None;
                if this.draft.is_some() || this.settings.is_some() {
                    return;
                }
                let q = this.query.read(cx).text.trim().to_string();
                this.last_query = q;
                if !this.busy {
                    this.search(cx);
                }
            }),
            cx.observe(&query, |this, input, cx| {
                if this.busy || this.draft.is_some() || this.settings.is_some() {
                    this.debounce_task = None;
                    return;
                }
                let q = input.read(cx).text.trim().to_string();
                if q.is_empty() {
                    this.debounce_task = None;
                    this.last_query.clear();
                    return;
                }
                if q == this.last_query {
                    return;
                }
                this.last_query = q;
                this.debounce_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(350)).await;
                    let _ = this.update(cx, |this, cx| {
                        this.debounce_task = None;
                        if !this.busy {
                            this.search(cx);
                        }
                    });
                }));
            }),
        ];
        let mut this = Migrate {
            scroll: Default::default(),
            registry: registry.clone(),
            store,
            cache,
            from,
            from_display_title,
            queue,
            done_count: 0,
            migrated_count: 0,
            total_count,
            delete_downloads: false,
            old,
            downloaded: 0,
            dl_gen: 0,
            side,
            side_scroll: ScrollHandle::new(),
            targets,
            picked: None,
            query,
            covers: Covers::default(),
            previews: HashMap::new(),
            preview_gen: 0,
            preview_tokens: HashMap::new(),
            draft: None,
            settings: None,
            pending: None,
            status: "".into(),
            busy: false,
            confirm_del_dl: None,
            confirm_del_dl_task: None,
            confirm_cancel_q: None,
            confirm_cancel_q_task: None,
            debounce_task: None,
            last_query,
            _subs: subs,
        };
        this.refresh_downloaded(cx);
        this.search(cx);
        this
    }

    fn refresh_downloaded(&mut self, cx: &mut Context<Self>) {
        self.dl_gen = self.dl_gen.wrapping_add(1);
        let dl_gen = self.dl_gen;
        let title = self.from.title().to_string();
        let (sources, chapters_for_dl): (Vec<Source>, Vec<Value>) = {
            let reg = self.registry.read(cx);
            let mut seen_ids = HashSet::new();
            let mut srcs = Vec::new();
            if seen_ids.insert(self.old.id.clone()) {
                srcs.push(self.old.clone());
            }
            for ch in self.from.chapters.iter() {
                let s = reg.source_for_chapter(&self.old, ch);
                if seen_ids.insert(s.id.clone()) {
                    srcs.push(s);
                }
            }
            (srcs, self.from.chapters.iter().cloned().collect())
        };
        cx.spawn(async move |this, cx| {
            let count = cx
                .background_executor()
                .spawn(async move {
                    if sources.len() <= 1 {
                        sources.first().map_or(0, |s| crate::downloads::downloaded(s, &title).len())
                    } else {
                        let mut total = 0usize;
                        let mut matched = HashSet::new();
                        for s in &sources {
                            let on_disk = crate::downloads::downloaded(s, &title);
                            let budget = crate::downloads::chapter_budget_for(s, &title);
                            for ch in &chapters_for_dl {
                                if crate::store::effective_chapter_source(&s.id, ch) == s.id
                                    && crate::downloads::contains_chapter(&on_disk, budget, ch)
                                {
                                    let name = crate::downloads::chapter_name_in(ch, budget);
                                    if matched.insert((s.id.clone(), name)) {
                                        total += 1;
                                    }
                                }
                            }
                        }
                        total
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.dl_gen == dl_gen {
                    this.downloaded = count;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Flushes any dirty unsubmitted text fields in Migrate's open `ExtSettings` drawer.
    pub fn flush_settings(&mut self, cx: &mut Context<Self>) {
        if let Some((es, _, _)) = self.settings.as_ref() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
    }

    /// Closes any open Filters or Settings drawer inside Migrate without leaving Migrate.
    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.draft.take().is_some() {
            cx.notify();
            return true;
        }
        if let Some((es, _, _)) = self.settings.as_ref() {
            let es = es.clone();
            es.update(cx, |v, cx| v.close_with_flush(cx));
            return true;
        }
        false
    }

    /// Cancels an in-flight wait for chapters if pending, confirms aborting a multi-series queue, or closes Migrate.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.debounce_task = None;
        if self.pending.take().is_some() {
            self.busy = false;
            self.status = "Canceled.".into();
            cx.notify();
            return;
        }
        if self.busy {
            self.busy = false;
            self.status = "Canceled.".into();
            cx.notify();
            return;
        }
        if !self.queue.is_empty() {
            let armed = self.confirm_cancel_q.is_some_and(|t| t.elapsed() < ui::CONFIRM_FOR);
            if !armed {
                let stamp = std::time::Instant::now();
                self.confirm_cancel_q = Some(stamp);
                self.confirm_cancel_q_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(ui::CONFIRM_FOR).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.confirm_cancel_q == Some(stamp) {
                            this.confirm_cancel_q = None;
                            this.confirm_cancel_q_task = None;
                            cx.notify();
                        }
                    });
                }));
                cx.notify();
                return;
            }
            self.confirm_cancel_q = None;
            self.confirm_cancel_q_task = None;
        }
        cx.emit(MigrateEvent::Cancel);
    }

    fn advance_queue(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return false;
        }
        let mut next = loop {
            if self.queue.is_empty() {
                return false;
            }
            let mut cand = self.queue.remove(0);
            self.done_count += 1;
            if cand.url().is_empty() {
                continue;
            }
            let still_exists = {
                let st = self.store.read(cx);
                st.get(&cand.source, cand.url()).is_some()
            };
            if !still_exists {
                continue;
            }
            refresh_from_store(&mut cand, &self.store, cx);
            break cand;
        };
        next.migrate_read_marks();
        let title = next.title().to_string();
        self.from_display_title = self.store.read(cx).display_title(&next.source, next.url(), &title).to_string();
        self.draft = None;
        if let Some((es, _, _)) = self.settings.take() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        self.targets = others(&self.registry, &self.store, &next.source, cx).into_iter().map(Target::new).collect();
        self.old = self.registry.read(cx).source_or_saved(&next.source, &next.source_name);
        self.side = Side::of(&next.counted(), &next.chapters);
        self.side_scroll = ScrollHandle::new();
        self.scroll.set_offset(Default::default());
        self.from = next;
        self.downloaded = 0;
        self.picked = None;
        self.previews.clear();
        self.preview_tokens.clear();
        self.pending = None;
        self.covers = Covers::default();
        self.status = "".into();
        self.debounce_task = None;
        self.last_query = title.trim().to_string();
        self.query.update(cx, |q, cx| q.set_text(title, cx));
        self.refresh_downloaded(cx);
        self.search(cx);
        true
    }

    fn page(&mut self, t: usize, dir: i32, cx: &mut Context<Self>) {
        let Some(target) = self.targets.get_mut(t) else { return };
        if let Some(slide) = crate::library::page_shelf(target.shelf.clone(), dir, cx) {
            target.slide = Some(slide);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.debounce_task = None;
        self.picked = None;
        self.previews.clear();
        self.preview_tokens.clear();
        let query = self.query.read(cx).text.trim().to_string();
        let mut jobs = VecDeque::with_capacity(self.targets.len());
        for target in &mut self.targets {
            target.found = Found::Searching;
            target.asked = target.asked.wrapping_add(1);
            target.searched_query = query.clone();
            target.searched_filters = target.filters.clone();
            target.shelf = ScrollHandle::new();
            target.slide = None;
            jobs.push_back((target.source.clone(), target.asked, query.clone(), target.filters.clone()));
        }
        let workers = jobs.len().min(MAX_PARALLEL_SOURCES);
        let queue = Arc::new(Mutex::new(jobs));
        for _ in 0..workers {
            let queue = queue.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                    let Some((source, asked, query, filters)) = next else { break };
                    let still_wanted = this
                        .read_with(cx, |this, _| {
                            this.targets.iter().any(|t| t.source.id == source.id && t.asked == asked)
                        })
                        .unwrap_or(false);
                    if !still_wanted {
                        continue;
                    }
                    let mut params = json!({ "page": 1, "query": query });
                    if !filters.is_empty() {
                        params["filters"] = json!(filters);
                    }
                    let result = source.call(cx, "search", params).await;
                    let _ = this.update(cx, |this, cx| {
                        let Some(target) = this.targets.iter_mut().find(|t| t.source.id == source.id && t.asked == asked) else {
                            return;
                        };
                        target.found = match result {
                            Ok(v) => {
                                let items = dedup_manga_items(
                                    v["mangas"].as_array().cloned().unwrap_or_default(),
                                    &mut HashSet::new(),
                                );
                                let has_more = v["hasNextPage"].as_bool().unwrap_or(false) && !items.is_empty();
                                Found::Results {
                                    items,
                                    page: 1,
                                    has_more,
                                    loading_more: false,
                                    load_more_error: None,
                                }
                            }
                            Err(e) => Found::Failed(e),
                        };
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn search_one(&mut self, t: usize, cx: &mut Context<Self>) {
        if self.busy || t >= self.targets.len() {
            return;
        }
        self.debounce_task = None;
        if self.picked.is_some_and(|(at, _)| at == t) {
            self.picked = None;
            self.status = "".into();
        }
        let query = self.query.read(cx).text.trim().to_string();
        let target = &mut self.targets[t];
        target.found = Found::Searching;
        target.asked = target.asked.wrapping_add(1);
        target.searched_query = query.clone();
        target.searched_filters = target.filters.clone();
        target.shelf = ScrollHandle::new();
        target.slide = None;
        let (source, asked, filters) = (target.source.clone(), target.asked, target.filters.clone());
        let mut params = json!({ "page": 1, "query": query });
        if !filters.is_empty() {
            params["filters"] = json!(filters);
        }
        self.previews.retain(|(id, _), _| *id != source.id);
        self.preview_tokens.retain(|(id, _), _| *id != source.id);
        self.pending.take_if(|((id, _), _)| *id == source.id);
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "search", params).await;
            let _ = this.update(cx, |this, cx| {
                let Some(target) = this.targets.iter_mut().find(|t| t.source.id == source.id && t.asked == asked) else {
                    return;
                };
                target.found = match result {
                    Ok(v) => {
                        let items = dedup_manga_items(
                            v["mangas"].as_array().cloned().unwrap_or_default(),
                            &mut HashSet::new(),
                        );
                        let has_more = v["hasNextPage"].as_bool().unwrap_or(false) && !items.is_empty();
                        Found::Results {
                            items,
                            page: 1,
                            has_more,
                            loading_more: false,
                            load_more_error: None,
                        }
                    }
                    Err(e) => Found::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_more(&mut self, t: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (source, next_page, query, filters, asked) = match self.targets.get_mut(t) {
            Some(target) => match &mut target.found {
                Found::Results { page, has_more, loading_more, load_more_error, .. } if *has_more && !*loading_more => {
                    *loading_more = true;
                    *load_more_error = None;
                    (
                        target.source.clone(),
                        *page + 1,
                        target.searched_query.clone(),
                        target.searched_filters.clone(),
                        target.asked,
                    )
                }
                _ => return,
            },
            None => return,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut params = json!({ "page": next_page, "query": query });
            if !filters.is_empty() {
                params["filters"] = json!(filters);
            }
            let result = source.call(cx, "search", params).await;
            let _ = this.update(cx, |this, cx| {
                let Some(target) = this.targets.iter_mut().find(|t| t.source.id == source.id && t.asked == asked) else {
                    return;
                };
                if let Found::Results { items, page, has_more, loading_more, load_more_error } = &mut target.found {
                    *loading_more = false;
                    match result {
                        Ok(v) => {
                            let mut existing: HashSet<String> = items
                                .iter()
                                .filter_map(|m| m["url"].as_str().map(|u| u.trim().to_owned()))
                                .collect();
                            let new_items = dedup_manga_items(
                                v["mangas"].as_array().cloned().unwrap_or_default(),
                                &mut existing,
                            );
                            let added = new_items.len();
                            items.extend(new_items);
                            *page = next_page;
                            *load_more_error = None;
                            *has_more = v["hasNextPage"].as_bool().unwrap_or(added > 0) && added > 0;
                        }
                        Err(e) => {
                            // Keep `has_more` true so the user can retry after transient errors.
                            *has_more = true;
                            *load_more_error = Some(e);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Closes any open sub-drawer, flushing unsubmitted edits without triggering stale searches.
    fn settle(&mut self, t: usize, cx: &mut Context<Self>) -> Option<usize> {
        let id = self.targets.get(t)?.source.id.clone();
        self.debounce_task = None;
        self.draft = None;
        if let Some((es, _, _)) = self.settings.take() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        cx.notify();
        self.targets.iter().position(|t| t.source.id == id)
    }

    fn open_filters(&mut self, t: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(t) = self.settle(t, cx) else { return };
        let target = &self.targets[t];
        let (source, filters, already_loaded) = (target.source.clone(), target.filters.clone(), target.filters_loaded);
        let known = already_loaded;
        let note = if !already_loaded {
            "Loading…"
        } else if filters.is_empty() && target.defaults.is_empty() {
            "This source has no filters."
        } else {
            ONLY_HERE
        };
        let filters_open = if filters.is_empty() { target.defaults.clone() } else { filters };
        let (inputs, input_subs) = filters::text_inputs(&filters_open, cx);
        self.draft = Some(Draft {
            source: source.clone(),
            note,
            error: None,
            filters: filters_open,
            inputs,
            _input_subs: input_subs,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
        if known {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "filters", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                let Some(draft) = this.draft.as_mut().filter(|d| d.source.id == source.id) else { return };
                match result {
                    Ok(Value::Array(list)) if !list.is_empty() => {
                        draft.note = ONLY_HERE;
                        draft.error = None;
                        let (inputs, input_subs) = filters::text_inputs(&list, cx);
                        draft.inputs = inputs;
                        draft._input_subs = input_subs;
                        draft.filters = list.clone();
                        if let Some(target) = this.targets.iter_mut().find(|t| t.source.id == source.id) {
                            target.defaults = list;
                            target.filters_loaded = true;
                        }
                    }
                    Ok(_) => {
                        draft.note = "This source has no filters.";
                        draft.error = None;
                        if let Some(target) = this.targets.iter_mut().find(|t| t.source.id == source.id) {
                            target.filters_loaded = true;
                        }
                    }
                    Err(e) => {
                        tracing::warn!(target: "migrate", "filters for {}: {e}", source.name);
                        draft.note = "";
                        draft.error = Some(format!("Couldn't load filters: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_settings(&mut self, t: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(t) = self.settle(t, cx) else { return };
        let site_data = {
            let r = self.registry.read(cx);
            let Some(info) = r.sources.iter().find(|s| s.id == self.targets[t].source.id).cloned() else {
                return;
            };
            let site = site_of(&info.name);
            let names: Vec<_> = r
                .sources
                .iter()
                .filter(|s| s.pkg == info.pkg)
                .map(|s| (s.lang.clone(), s.name.clone()))
                .collect();
            let split = !split_sites(&names).is_empty();
            (info, split.then_some(site))
        };
        let (info, site) = site_data;
        let Some(view) = ExtSettings::open(&self.registry, &self.store, &info.pkg, site.as_deref(), Some(&info.id), cx) else {
            return;
        };
        view.update(cx, |v, _| {
            v.note = format!("The same settings as in Extensions. {} is searched again if you change any.", info.name).into();
        });
        let sub = cx.subscribe(&view, |this, _, _: &Close, cx| this.close_settings(cx));
        self.settings = Some((view, info, sub));
        cx.notify();
    }

    /// Re-searches affected package sources if any setting or language changed.
    fn close_settings(&mut self, cx: &mut Context<Self>) {
        let Some((view, info, _)) = self.settings.take() else { return };
        cx.notify();
        if !view.read(cx).changed {
            return;
        }
        let picked = self.picked.and_then(|(t, r)| {
            let target = self.targets.get(t)?;
            let Found::Results { items, .. } = &target.found else { return None };
            let url = items.get(r)?["url"].as_str()?.to_string();
            Some((target.source.id.clone(), url))
        });
        let mut old = std::mem::take(&mut self.targets);
        self.targets = others(&self.registry, &self.store, &self.from.source, cx)
            .into_iter()
            .map(|s| match old.iter().position(|t| t.source.id == s.id) {
                Some(i) => old.swap_remove(i),
                None => Target::new(s),
            })
            .collect();
        self.picked = picked.and_then(|(id, url)| {
            let t = self.targets.iter().position(|t| t.source.id == id)?;
            let Found::Results { items, .. } = &self.targets[t].found else { return None };
            let r = items.iter().position(|m| m["url"].as_str() == Some(url.as_str()))?;
            Some((t, r))
        });
        let changed: HashSet<String> = self
            .registry
            .read(cx)
            .sources
            .iter()
            .filter(|s| s.pkg == info.pkg)
            .map(|s| s.id.clone())
            .collect();
        for t in 0..self.targets.len() {
            if changed.contains(&self.targets[t].source.id) {
                self.search_one(t, cx);
            }
        }
    }

    fn picked(&self) -> Option<(Key, &Source, &Value)> {
        let (t, r) = self.picked?;
        let Target { source, found: Found::Results { items, .. }, .. } = self.targets.get(t)? else {
            return None;
        };
        let manga = items.get(r)?;
        let url = manga["url"].as_str().filter(|u| !u.is_empty())?;
        Some(((source.id.clone(), url.to_string()), source, manga))
    }

    fn pick(&mut self, t: usize, r: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.picked = Some((t, r));
        self.status = "".into();
        let known = self
            .picked()
            .is_some_and(|(key, ..)| matches!(self.previews.get(&key), Some(Preview::Loading | Preview::Ready(_))));
        if !known {
            self.load_preview(cx);
        }
        cx.notify();
    }

    /// Fetches the picked candidate's chapters to compare before moving anything.
    fn load_preview(&mut self, cx: &mut Context<Self>) {
        let Some((key, source, manga)) = self.picked() else { return };
        let (source, manga) = (source.clone(), manga.clone());
        self.preview_gen = self.preview_gen.wrapping_add(1);
        let tok = self.preview_gen;
        self.preview_tokens.insert(key.clone(), tok);
        self.previews.insert(key.clone(), Preview::Loading);
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "update", json!({ "manga": manga, "chapters": [] })).await;
            let _ = this.update(cx, |this, cx| {
                // Token guard prevents ABA overwrites after search/advance/re-pick.
                if this.preview_tokens.get(&key) != Some(&tok) {
                    return;
                }
                let pending = this.pending.take_if(|(k, _)| *k == key).map(|(_, keep_old)| keep_old);
                let preview = match result {
                    Ok(v) => {
                        let fetched_manga = if v["manga"].is_object() && v["manga"]["url"].as_str().is_some_and(|u| !u.is_empty()) {
                            v["manga"].clone()
                        } else {
                            manga.clone()
                        };
                        let chapters = v["chapters"].as_array().cloned().unwrap_or_default();
                        let (t_reading, t_marks, t_hidden, t_chosen) = {
                            let url = fetched_manga["url"].as_str().unwrap_or_default();
                            this.store
                                .read(cx)
                                .get(&source.id, url)
                                .map(|s| {
                                    (
                                        s.progress.as_ref().map(|p| p.chapter_url.clone()),
                                        s.marks.clone(),
                                        s.hidden_scanlators.clone(),
                                        s.scanlators_chosen,
                                    )
                                })
                                .unwrap_or_default()
                        };
                        let vis_source = if t_chosen && !t_hidden.is_empty() {
                            chapters
                                .iter()
                                .filter(|c| !t_hidden.iter().any(|h| h == scanlator(c)))
                                .cloned()
                                .collect::<Vec<_>>()
                        } else {
                            chapters.clone()
                        };
                        let side = Side::of(
                            &default_visible_for(&source.id, &vis_source, t_reading.as_deref(), &t_marks),
                            &chapters,
                        );
                        let carried = Carried::new(&this.from, &source.id, &chapters, side.count);
                        let found = Arc::new(Match {
                            source: source.clone(),
                            manga: fetched_manga,
                            chapters,
                            side,
                            carried,
                        });
                        if let Some(keep_old) = pending {
                            this.previews.insert(key.clone(), Preview::Ready(found.clone()));
                            this.finish(&found, keep_old, cx);
                            return cx.notify();
                        }
                        Preview::Ready(found)
                    }
                    Err(e) => {
                        if pending.is_some() {
                            this.busy = false;
                            this.status = format!("Couldn't load it: {e}").into();
                        }
                        Preview::Failed(e)
                    }
                };
                if let Some(p) = this.previews.get_mut(&key) {
                    *p = preview;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves or copies to the picked series once its chapters are loaded.
    fn migrate(&mut self, keep_old: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some((key, source, _)) = self.picked() else { return };
        let name = source.name.clone();
        self.draft = None;
        if let Some((es, _, _)) = self.settings.take() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        self.debounce_task = None;
        self.busy = true;
        let loading = match self.previews.get(&key) {
            Some(Preview::Ready(found)) => {
                let found = found.clone();
                return self.finish(&found, keep_old, cx);
            }
            preview => matches!(preview, Some(Preview::Loading)),
        };
        self.status = format!("Fetching chapters from {name}…").into();
        self.pending = Some((key, keep_old));
        if !loading {
            self.load_preview(cx);
        }
        cx.notify();
    }

    /// Commits the matched series and updates/clears the old record unless `keep_old` is set.
    fn finish(&mut self, found: &Match, keep_old: bool, cx: &mut Context<Self>) {
        let Match { source, manga, chapters, .. } = found;
        let to_url = manga["url"].as_str().unwrap_or_default().to_string();
        if to_url.is_empty() {
            self.busy = false;
            self.status = "The selected series has no valid address.".into();
            return cx.notify();
        }
        let from_key = (self.from.source.clone(), self.from.url().to_string());
        let to_key = (source.id.clone(), to_url.clone());
        if from_key == to_key {
            self.busy = false;
            self.status = "Choose a different series.".into();
            return cx.notify();
        }
        let prefs = self.store.read(cx).prefs();
        let (with_chapters, with_categories) = (!prefs.migrate_skip_chapters, !prefs.migrate_skip_categories);
        let delete = !keep_old && self.delete_downloads && self.downloaded > 0;

        // Re-read the latest `from` state from Store so edits/syncs made while Migrate was open survive.
        let exists = self.store.read(cx).get(&from_key.0, &from_key.1).is_some();
        if !exists {
            self.busy = false;
            self.status = "This series is no longer in your library.".into();
            return cx.notify();
        }
        refresh_from_store(&mut self.from, &self.store, cx);
        self.from.migrate_read_marks();
        let from = self.from.clone();
        let delete_jobs: Vec<(Source, String, Value)> = if delete {
            let reg = self.registry.read(cx);
            let old_title = from.title().to_string();
            from.chapters
                .iter()
                .map(|ch| (reg.source_for_chapter(&self.old, ch), old_title.clone(), ch.clone()))
                .collect()
        } else {
            vec![]
        };

        let incoming_chapters = chapters.clone();
        let incoming_manga = manga.clone();
        let new_src_id = source.id.clone();
        let mut target_track_pairs: HashSet<(i64, i64)> = HashSet::new();

        self.store.update(cx, |store, cx| {
            store.update_for_migrate(&source.id, &source.name, &incoming_manga, cx, |s| {
                apply_migration_to_target(
                    s,
                    &from,
                    &new_src_id,
                    &incoming_manga,
                    &incoming_chapters,
                    with_chapters,
                    with_categories,
                );
                for t in &s.tracks {
                    target_track_pairs.insert((t.tracker, t.media_id));
                }
            });
            store.merge_overrides(&to_key, std::slice::from_ref(&from_key));
            store.migrate_series_sort(&from_key, &to_key);
            if !keep_old {
                // Note: `Series::kept()` retains the old record if it still has marks, bookmarks,
                // reader prefs, tracks, unsynced changes, or merged-source references.
                store.update_for_migrate(&from.source, &from.source_name, &from.manga, cx, |s| {
                    s.in_library = false;
                    if with_chapters {
                        let prev_at = s.progress.as_ref().map_or(0, |p| p.at);
                        s.clear_progress();
                        s.history_cleared_at = s.history_cleared_at.max(now_ms()).max(prev_at);
                    }
                    // Only remove tracker links whose exact `(tracker, media_id)` target now holds.
                    s.tracks.retain(|t| !target_track_pairs.contains(&(t.tracker, t.media_id)));
                });
                store.clear_override_if_missing(&from_key);
            }
        });
        crate::sync::run(self.store.clone(), cx);

        if !delete_jobs.is_empty() {
            let store = self.store.clone();
            let dl = crate::downloads::get(cx);
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .spawn(async move {
                        for (src, title, chapter) in delete_jobs {
                            crate::downloads::delete(&src, &title, &chapter);
                        }
                        crate::downloads::bump_disk_gen();
                    })
                    .await;
                store.update(cx, |s, cx| {
                    s.bump_downloads_gen();
                    cx.notify();
                });
                dl.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }

        self.busy = false;
        self.migrated_count += 1;
        if !self.advance_queue(cx) {
            self.done_count += 1;
            cx.emit(MigrateEvent::Done {
                source: source.clone(),
                manga: incoming_manga,
                migrated_count: self.migrated_count,
            });
        }
    }

    fn summary(&self, with_chapters: bool) -> (Option<bool>, SharedString, SharedString) {
        match self.picked().and_then(|(key, ..)| self.previews.get(&key)) {
            None => (None, "Pick a match to compare".into(), "Its chapters show up here before anything moves.".into()),
            Some(Preview::Loading) => (None, "Checking its chapters…".into(), "".into()),
            Some(Preview::Failed(e)) => (Some(false), "Couldn't load its chapters".into(), e.clone().into()),
            Some(Preview::Ready(found)) => {
                let (good, title, why) = verdict(&self.from, &found.source.id, &found.chapters, &found.carried, with_chapters);
                (Some(good), title.into(), why.into())
            }
        }
    }

    fn ready(&self) -> Option<Arc<Match>> {
        match self.previews.get(&self.picked()?.0)? {
            Preview::Ready(found) => Some(found.clone()),
            _ => None,
        }
    }

    fn failed(&self) -> bool {
        self.picked().is_some_and(|(key, ..)| matches!(self.previews.get(&key), Some(Preview::Failed(_))))
    }

    fn retry(&self, id: &'static str, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        (self.failed() && !self.busy).then(|| {
            ui::action_button_compact(id, "Try again", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                if !this.busy {
                    this.load_preview(cx);
                    cx.notify();
                }
            }))
        })
    }

    /// The old series beside the picked candidate match.
    fn compare(&mut self, with_chapters: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let spare = f32::from(crate::titlebar::viewport(window).height) / crate::zoom().max(0.1) - 665.;
        let w = (spare * CARD_W / CARD_H).clamp(104., 145.);
        let h = w * CARD_H / CARD_W;
        let picked = self.picked().map(|(_, source, manga)| (source.clone(), manga.clone()));
        let (old, old_manga) = (self.old.clone(), self.from.manga.clone());
        let old_ov_cover = self.store.read(cx).override_cover(&self.from.source, self.from.url());
        let ov_gen = self.store.read(cx).overrides_gen();
        let old_title = self.from_display_title.clone();
        let before = {
            let image = if let Some(path) = old_ov_cover {
                let key = format!("ovcover:{ov_gen}:{}", path.display());
                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |m: &mut Migrate| &mut m.covers, cx)
            } else {
                let how = old.installed.then(|| Fetch::Cover(old.clone()));
                self.covers.get(&self.cache, how, old_manga["thumbnailUrl"].as_str(), |m: &mut Migrate| &mut m.covers, cx)
            };
            half()
                .child(cover(image, &old_title, w, h, 0))
                .child(caption("now", format!("{} · NOW", self.from.source_name.to_uppercase()), theme::muted()))
        };
        let after = match &picked {
            Some((source, manga)) => {
                let url = manga["url"].as_str().unwrap_or_default();
                let ov_cov = self.store.read(cx).override_cover(&source.id, url);
                let image = if let Some(path) = ov_cov {
                    let key = format!("ovcover:{ov_gen}:{}", path.display());
                    self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |m: &mut Migrate| &mut m.covers, cx)
                } else {
                    let how = source.installed.then(|| Fetch::Cover(source.clone()));
                    self.covers.get(&self.cache, how, manga["thumbnailUrl"].as_str(), |m: &mut Migrate| &mut m.covers, cx)
                };
                let title = manga["title"].as_str().unwrap_or("Untitled");
                half()
                    .child(cover(image, title, w, h, 0))
                    .child(caption("then", source.name.to_uppercase(), theme::text()))
            }
            None => half()
                .child(
                    div()
                        .w(u(w))
                        .h(u(h))
                        .rounded(u(design::resolved().radii.badge))
                        .when(design::resolved().edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_dashed().border_color(ui::control_border_color(&design::resolved()))
                        })
                        .when(design::resolved().edge_style == design::EdgeStyle::SolidFill, |d| {
                            d.bg(ui::solid_fill_control_bg())
                        }),
                )
                .child(caption("empty", "NOT PICKED".into(), theme::faint())),
        };
        let (good, title, why) = self.summary(with_chapters);
        let found = self.ready();
        let then = found.as_ref().map(|f| &f.side);
        let now = now_ms();
        let when = |s: &Side| if s.date > 0 { ago(s.date, now) } else { String::new() };
        let groups = |s: &Side| {
            let more = s.groups.len().saturating_sub(2);
            s.groups
                .iter()
                .take(2)
                .cloned()
                .chain((more > 0).then(|| format!("+{more} more")))
                .collect::<Vec<_>>()
        };
        let mut facts = vec![
            fact(
                "Chapters",
                vec![self.side.count.to_string()],
                then.map(|s| vec![s.count.to_string(), difference(self.side.count, s.count)]).unwrap_or_default(),
                then.is_some_and(|s| s.count < self.side.count),
            ),
            fact(
                "Latest",
                vec![self.side.latest.clone(), when(&self.side)],
                then.map(|s| vec![s.latest.clone(), when(s)]).unwrap_or_default(),
                false,
            ),
            fact("Scanlators", groups(&self.side), then.map(groups).unwrap_or_default(), false),
        ];
        if let Some(p) = &self.from.progress {
            let at = reading(p, &self.from.source, &self.from.chapters);
            let page = p.page + 1;
            let (lines, bad) = match &found {
                None => (vec![], false),
                Some(_) if !with_chapters => (vec!["Not included".into()], true),
                Some(f) => match &f.carried.progress {
                    Some(mp) => (vec![reading(mp, &f.source.id, &f.chapters), format!("page {page}")], false),
                    None => (vec![format!("No {at}")], true),
                },
            };
            let of = if p.pages > 0 { format!("page {page} of {}", p.pages) } else { String::new() };
            facts.push(fact("Progress", vec![at, of], lines, bad));
        }
        let r = design::resolved();
        let panel_r = r.radii.card;
        ui::apply_surface_rim(
            div()
                .id("compare-wrap")
                .occlude()
                .absolute()
                .top(u(16.))
                .right(u(40.))
                .bottom(u(16.))
                .w(u(SIDE))
                .rounded(u(panel_r))
                .bg(rgb(theme::panel_bg()))
                .overflow_hidden(),
            &r,
            panel_r,
        )
        .child(
            div()
                .id("compare")
                .track_scroll(&self.side_scroll)
                .size_full()
                .overflow_y_scroll()
                .p(u(16.))
                .pr(u(22.))
                // Scroll the main list beneath only when the compare card reaches an edge.
                .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, window, cx| {
                    let dy = f32::from(ev.delta.pixel_delta(window.line_height(), crate::titlebar::viewport(window)).y);
                    if dy.abs() < f32::EPSILON {
                        return;
                    }
                    let down = dy < 0.;
                    let (at, max) = (-this.side_scroll.offset().y, this.side_scroll.max_offset().y);
                    let more = if down { at < max - gpui::px(0.5) } else { at > gpui::px(0.5) };
                    if more {
                        cx.stop_propagation();
                    }
                }))
                .child(div().flex().gap(u(12.)).child(before).child(after))
                .child(
                    div()
                        .pt(u(12.))
                        .pb(u(14.))
                        .flex()
                        .gap(u(10.))
                        .children(good.map(|g| div().pt(u(3.)).child(mark(g))))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(4.))
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(title))
                                .when(!why.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(why)))
                                .children(self.retry("compare-again", cx).map(|b| div().pt(u(6.)).flex().child(b))),
                        ),
                )
                .children(facts),
        )
        .child(crate::scrollbar("migrate-compare", self.side_scroll.clone()))
        .into_any_element()
    }

    /// Single-line comparison summary for narrow windows.
    fn strip(&self, with_chapters: bool, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.picked()?;
        let (good, title, why) = self.summary(with_chapters);
        let line = if good == Some(false) {
            why
        } else {
            self.ready().map_or(why, |f| {
                let mut parts = vec![
                    format!("{} chapter{}", f.side.count, if f.side.count == 1 { "" } else { "s" }),
                    difference(self.side.count, f.side.count),
                    f.side.latest.clone(),
                ];
                parts.extend((f.side.date > 0).then(|| ago(f.side.date, now_ms())));
                parts.extend(f.side.groups.first().map(|g| {
                    if f.side.groups.len() > 1 {
                        format!("{g} and {} more", f.side.groups.len() - 1)
                    } else {
                        g.clone()
                    }
                }));
                parts.retain(|p| !p.is_empty());
                parts.join(" · ").into()
            })
        };
        Some(
            div()
                .px(u(40.))
                .py(u(12.))
                .border_t_1()
                .border_color(rgb(theme::rule()))
                .bg(rgb(theme::panel_bg()))
                .flex()
                .items_center()
                .gap(u(10.))
                .children(good.map(mark))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(title))
                        .when(!line.is_empty(), |d| d.child(div().truncate().text_size(u(13.)).text_color(rgb(theme::muted())).child(line))),
                )
                .children(self.retry("strip-again", cx)),
        )
    }
}

impl Filtered for Migrate {
    fn set_filter(&mut self, p: Path, value: usize, cx: &mut Context<Self>) {
        if let Some(f) = self.draft.as_mut().and_then(|d| filters::get_mut(&mut d.filters, p)) {
            f["state"] = filters::next_state(f, value);
            cx.notify();
        }
    }

    fn set_filter_state(&mut self, p: Path, state: Value, cx: &mut Context<Self>) {
        if let Some(f) = self.draft.as_mut().and_then(|d| filters::get_mut(&mut d.filters, p)) {
            f["state"] = state;
            cx.notify();
        }
    }

    fn apply_filters(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(mut draft) = self.draft.take() else { return };
        cx.notify();
        let Some(t) = self.targets.iter().position(|t| t.source.id == draft.source.id) else {
            return;
        };
        filters::sync_texts(&mut draft.filters, &draft.inputs, cx);
        let target = &mut self.targets[t];
        let live_texts = HashMap::new();
        target.filters = if filters::changed_with_inputs(&draft.filters, &target.defaults, &live_texts) > 0 {
            draft.filters
        } else {
            vec![]
        };
        self.search_one(t, cx);
    }

    fn reset_filters(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.draft else { return };
        if let Some(target) = self.targets.iter().find(|t| t.source.id == draft.source.id) {
            draft.filters = target.defaults.clone();
            let (inputs, input_subs) = filters::text_inputs(&draft.filters, cx);
            draft.inputs = inputs;
            draft._input_subs = input_subs;
        }
        cx.notify();
    }

    fn close_filters(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        cx.notify();
    }

    fn retry_filters(&mut self, cx: &mut Context<Self>) {
        let Some(src_id) = self.draft.as_ref().map(|d| d.source.id.clone()) else { return };
        if let Some(t) = self.targets.iter().position(|t| t.source.id == src_id) {
            self.targets[t].filters_loaded = false;
            self.open_filters(t, cx);
        }
    }
}

fn ensure_from_chapters(from: &mut Series, store: &Entity<Store>, cx: &mut gpui::App) {
    if from.chapters_loaded {
        return;
    }
    let loaded = store.update(cx, |s, _| {
        s.ensure_chapters(&from.source, from.url());
        s.get(&from.source, from.url()).map(|cur| cur.chapters.clone())
    });
    if let Some(ch) = loaded {
        from.chapters = ch;
        from.chapters_loaded = true;
    }
}

fn refresh_from_store(from: &mut Series, store: &Entity<Store>, cx: &mut gpui::App) {
    let latest = store.update(cx, |s, _| {
        s.ensure_chapters(&from.source, from.url());
        s.get(&from.source, from.url()).cloned()
    });
    if let Some(cur) = latest {
        *from = cur;
    }
}

/// Every browsable source other than the one being left (and Local).
fn others(registry: &Entity<Registry>, store: &Entity<Store>, from: &str, cx: &gpui::App) -> Vec<Source> {
    let r = registry.read(cx);
    r.browsable(store.read(cx))
        .iter()
        .filter(|s| s.id != from && s.id != crate::local::SOURCE_ID)
        .filter_map(|s| r.source(&s.id))
        .collect()
}

fn dedup_manga_items(raw: Vec<Value>, seen: &mut HashSet<String>) -> Vec<Value> {
    let mut out = Vec::new();
    for m in raw {
        let u = m["url"].as_str().unwrap_or_default().trim();
        if !u.is_empty() && seen.insert(u.to_owned()) {
            out.push(m);
        }
    }
    out
}

/// The source's chapter number, or one read from the name when it's unset (as Mihon does).
pub fn chapter_number(c: &Value) -> Option<f64> {
    crate::chapter_num::chapter_number(c)
}

/// Reads the chapter number from a name string via the shared `chapter_num` parser.
pub fn name_number(name: &str) -> Option<f64> {
    crate::chapter_num::name_number(name)
}

fn chapter_num_key(c: &Value) -> Option<i64> {
    crate::chapter_num::number_key(c)
}

fn norm_scanlator(c: &Value) -> String {
    let s = scanlator(c).trim();
    if s.is_empty() || s.eq_ignore_ascii_case("Unknown") {
        String::new()
    } else {
        s.to_lowercase()
    }
}

fn fmt_num(n: f64) -> String {
    let r = (n * 1000.).round() / 1000.;
    if (r - r.round()).abs() < 1e-6 {
        format!("{}", r.round() as i64)
    } else {
        format!("{r}")
    }
}

/// Matches individual read marks, explicit unread marks, bookmarks (scanlator-scoped), and
/// partial `chapter_progress` without filling skipped chapters read.
fn carry_scoped(from: &Series, new_src: &str, chapters: &[Value]) -> CarryPlan {
    let mut plan = CarryPlan::default();
    if chapters.is_empty() {
        return plan;
    }
    struct TargetChap {
        key: String,
        scan: String,
        lang: Option<String>,
        name: String,
        part: Option<String>,
        kind: crate::chapter_num::ChapterKind,
    }
    let new_col = crate::store::colliding_chapter_urls(new_src, chapters);
    let mut t_chaps: Vec<TargetChap> = Vec::with_capacity(chapters.len());
    let mut by_num: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for c in chapters {
        if c["url"].as_str().is_none_or(|u| u.is_empty()) {
            continue;
        }
        let idx = t_chaps.len();
        let key = crate::store::chapter_state_key_with(new_src, c, new_col.as_ref()).into_owned();
        let scan = norm_scanlator(c);
        let lang = crate::chapter_num::group_language(scanlator(c));
        let name = c["name"].as_str().unwrap_or("").trim().to_lowercase();
        let parsed = crate::chapter_num::parse_value(c);
        t_chaps.push(TargetChap { key, scan, lang, name: name.clone(), part: parsed.part, kind: parsed.kind });
        if let Some(n) = chapter_num_key(c) {
            by_num.entry(n).or_default().push(idx);
        }
        if !name.is_empty() {
            by_name.entry(name).or_default().push(idx);
        }
    }
    if t_chaps.is_empty() {
        return plan;
    }
    let visible_keys: HashSet<String> = {
        let vis = default_visible_for(new_src, chapters, None, &Default::default());
        vis.iter()
            .filter(|c| c["url"].as_str().is_some_and(|u| !u.is_empty()))
            .map(|c| crate::store::chapter_state_key_with(new_src, c, new_col.as_ref()).into_owned())
            .collect()
    };

    let pick_target = |old_ch: &Value| -> Option<&str> {
        let old_parsed = crate::chapter_num::parse_value(old_ch);
        let old_name = old_ch["name"].as_str().unwrap_or("").trim().to_lowercase();
        let cands = chapter_num_key(old_ch)
            .and_then(|n| by_num.get(&n))
            .or_else(|| {
                if old_name.is_empty() {
                    return None;
                }
                by_name.get(&old_name)
            })?;
        let old_scan = norm_scanlator(old_ch);
        let old_lang = crate::chapter_num::group_language(scanlator(old_ch));
        let pick_best = |pool: &[usize]| -> Option<&str> {
            pool.iter()
                .max_by_key(|&&i| {
                    let tc = &t_chaps[i];
                    let same_scan = !old_scan.is_empty() && tc.scan == old_scan;
                    let same_lang = match (&old_lang, &tc.lang) {
                        (Some(ol), Some(tl)) => ol.eq_ignore_ascii_case(tl),
                        (None, None) => true,
                        _ => false,
                    };
                    let same_part = tc.part == old_parsed.part && tc.kind == old_parsed.kind;
                    let same_name = !old_name.is_empty() && tc.name == old_name;
                    let vis_ok = visible_keys.contains(&tc.key);
                    (same_scan, same_lang, same_part, same_name, vis_ok)
                })
                .map(|&i| t_chaps[i].key.as_str())
        };
        // Reject when source explicitly tags a language and every target release has a different explicit language.
        if let Some(ref ol) = old_lang {
            let compat: Vec<usize> = cands
                .iter()
                .copied()
                .filter(|&i| t_chaps[i].lang.as_ref().is_none_or(|tl| tl.eq_ignore_ascii_case(ol)))
                .collect();
            if compat.is_empty() {
                return None;
            }
            return pick_best(&compat);
        }
        pick_best(cands)
    };

    let from_col = from.colliding_urls();
    let is_hidden = |c: &Value| from.scanlators_chosen && from.hidden_scanlators.iter().any(|h| h == scanlator(c));
    let mut read_set = HashSet::new();
    let mut unread_set = HashSet::new();
    let mut bm_set = HashSet::new();
    let mut cp_map: HashMap<String, ChapterProgress> = HashMap::new();
    let mut counted_read_ids: HashSet<String> = HashSet::new();
    let mut matched_read_ids: HashSet<String> = HashSet::new();
    let chapter_bucket = |c: &Value| -> String {
        let p = crate::chapter_num::parse_value(c);
        if let Some(n) = chapter_num_key(c) {
            format!("n:{n}:{:?}:{:?}", p.part, p.kind)
        } else {
            let nm = c["name"].as_str().unwrap_or("").trim().to_lowercase();
            format!("s:{nm}")
        }
    };

    // Process visible releases first so hidden groups never override a visible decision.
    let mut decided_marks: HashMap<String, bool> = HashMap::new();
    let mut ordered_old: Vec<&Value> = from.chapters.iter().filter(|c| !is_hidden(c)).collect();
    ordered_old.extend(from.chapters.iter().filter(|c| is_hidden(c)));
    let vis_count = from.chapters.iter().filter(|c| !is_hidden(c)).count();

    for (pos, old_ch) in ordered_old.into_iter().enumerate() {
        let Some(_) = old_ch["url"].as_str().filter(|u| !u.is_empty()) else {
            continue;
        };
        let hidden_pass = pos >= vis_count;
        let fkey = crate::store::chapter_state_key_with(&from.source, old_ch, from_col.as_ref());
        let mark = from.marks.get(fkey.as_ref()).copied();
        let is_bm = from.bookmarks.contains(fkey.as_ref());
        let cp = from.chapter_progress.get(fkey.as_ref()).copied();
        if mark.is_none() && !is_bm && cp.is_none() {
            continue;
        }
        let bucket = chapter_bucket(old_ch);
        if let Some(m) = mark {
            let allow = !hidden_pass || !decided_marks.contains_key(&bucket);
            if allow {
                if m {
                    counted_read_ids.insert(bucket.clone());
                }
                let next_val = decided_marks.get(&bucket).copied().unwrap_or(false) || m;
                decided_marks.insert(bucket.clone(), next_val);
                if let Some(tk) = pick_target(old_ch) {
                    if m {
                        read_set.insert(tk.to_string());
                        unread_set.remove(tk);
                        matched_read_ids.insert(bucket.clone());
                    } else if !read_set.contains(tk) {
                        unread_set.insert(tk.to_string());
                    }
                }
            }
        }
        if is_bm
            && let Some(tk) = pick_target(old_ch)
        {
            bm_set.insert(tk.to_string());
        }
        if let Some(cp) = cp
            && let Some(tk) = pick_target(old_ch)
        {
            cp_map.entry(tk.to_string()).or_insert(cp);
        }
    }

    plan.read = read_set.into_iter().collect();
    plan.read.sort();
    plan.unread = unread_set.into_iter().collect();
    plan.unread.sort();
    plan.bookmarks = bm_set.into_iter().collect();
    plan.bookmarks.sort();
    let mut cps: Vec<(String, ChapterProgress)> = cp_map.into_iter().collect();
    cps.sort_by(|a, b| a.0.cmp(&b.0));
    plan.chapter_progress = cps;
    plan.total_read = counted_read_ids.len();
    plan.matched_read = matched_read_ids.len();
    plan
}

/// Applies a computed migration onto the target `Series` record without clobbering existing
/// non-empty chapters, `added_at`, categories, trackers, newer progress, or reader preferences.
fn apply_migration_to_target(
    s: &mut Series,
    from: &Series,
    new_src_id: &str,
    incoming_manga: &Value,
    incoming_chapters: &[Value],
    with_chapters: bool,
    with_categories: bool,
) {
    if incoming_manga.is_object() && incoming_manga["url"].as_str().is_some_and(|u| !u.is_empty()) {
        let mut merged = incoming_manga.clone();
        if let Some(obj) = merged.as_object_mut() {
            let incoming_has_memo = obj
                .get("memo")
                .is_some_and(|v| v.as_object().is_some_and(|o| !o.is_empty()));
            if !incoming_has_memo
                && let Some(memo) = s.manga.get("memo").filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
            {
                obj.insert("memo".into(), memo.clone());
            }
            let incoming_has_site = obj
                .get("siteUrl")
                .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
            if !incoming_has_site
                && let Some(site_url) = s.manga.get("siteUrl").filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            {
                obj.insert("siteUrl".into(), site_url.clone());
            }
        }
        s.manga = merged;
    }
    if !incoming_chapters.is_empty() {
        let prev_chapters = s.chapters.clone();
        let merged = Arc::new(Store::merge_refreshed_chapters(new_src_id, &prev_chapters, incoming_chapters.to_vec()));
        s.chapters = merged.clone();
        // Reconcile pre-existing bare secondary keys BEFORE writing migrated state keys!
        crate::store::reconcile_collision_keys(s, &prev_chapters, &merged);
    }
    s.in_library = from.in_library || s.in_library;
    s.added_at = match (s.added_at, from.added_at) {
        (0, b) => b,
        (a, 0) => a,
        (a, b) => a.min(b),
    };
    if with_chapters {
        s.migrate_read_marks();
        s.independent_chapters |= from.independent_chapters;
        // Recompute against the merged+reconciled `s.chapters` so collision-scoped keys always match.
        let carried = Carried::new(from, new_src_id, &s.chapters, s.chapters.len());
        let saved_active_pages = carried
            .progress
            .as_ref()
            .and_then(|p| {
                s.chapter_progress
                    .get(&p.chapter_url)
                    .map(|cp| cp.pages)
                    .filter(|&pg| pg > 0)
            })
            .unwrap_or(0);
        for k in &carried.plan.unread {
            s.marks.entry(k.clone()).or_insert(false);
        }
        for k in &carried.plan.read {
            s.marks.insert(k.clone(), true);
            s.chapter_progress.remove(k);
        }
        s.bookmarks.extend(carried.plan.bookmarks.iter().cloned());
        for (k, cp) in &carried.plan.chapter_progress {
            if !s.marks.get(k).copied().unwrap_or(false) {
                s.chapter_progress.entry(k.clone()).or_insert(*cp);
            }
        }
        if let Some(mut p) = carried.progress
            && s.progress.as_ref().is_none_or(|cur| p.at >= cur.at)
        {
            if p.pages == 0 && saved_active_pages > 0 {
                p.pages = saved_active_pages;
            }
            s.set_progress(p);
        }
        if from.scanlators_chosen && !from.hidden_scanlators.is_empty() && !s.chapters.is_empty() {
            let new_groups: HashSet<&str> = s.chapters.iter().map(scanlator).collect();
            let mut candidate_hidden: HashSet<String> = s.hidden_scanlators.iter().cloned().collect();
            let mut added = false;
            for g in &from.hidden_scanlators {
                if new_groups.contains(g.as_str()) && candidate_hidden.insert(g.clone()) {
                    added = true;
                }
            }
            let remaining = new_groups
                .iter()
                .filter(|&&g| !candidate_hidden.contains(g))
                .count();
            if added && remaining > 0 {
                for g in &from.hidden_scanlators {
                    if new_groups.contains(g.as_str()) && !s.hidden_scanlators.contains(g) {
                        s.hidden_scanlators.push(g.clone());
                    }
                }
                s.scanlators_chosen = true;
            }
        }
    }
    if with_categories {
        for c in &from.categories {
            if !s.categories.contains(c) {
                s.categories.push(*c);
            }
        }
    }
    let mut sanitized_reader = from.reader.clone();
    if let Some(r) = sanitized_reader.as_mut()
        && r.zoom.is_some_and(|z| !z.is_finite())
    {
        r.zoom = None;
    }
    crate::store::merge_reader_prefs_into(&mut s.reader, &sanitized_reader);
    s.auto_download = s.auto_download.or(from.auto_download);
    for track in &from.tracks {
        if !s.tracks.iter().any(|t| t.tracker == track.tracker) {
            s.tracks.push(track.clone());
        }
    }
}

/// Finds the chapter with the same number, or else the same name.
#[cfg(test)]
pub fn map_progress(p: &Progress, old: &[Value], new: &[Value]) -> Option<Progress> {
    map_progress_scoped(p, "", old, "", new)
}

/// Finds the matching chapter in `new`, resolving collision-scoped keys against `old_src`/`new_src`.
pub fn map_progress_scoped(
    p: &Progress,
    old_src: &str,
    old: &[Value],
    new_src: &str,
    new: &[Value],
) -> Option<Progress> {
    let old_col = crate::store::colliding_chapter_urls(old_src, old);
    let old_ch = old.iter().find(|c| {
        crate::store::chapter_state_key_with(old_src, c, old_col.as_ref()) == p.chapter_url.as_str()
            || (old_col.is_none() && c["url"] == p.chapter_url.as_str())
    });
    let number = old_ch.and_then(chapter_number).or_else(|| name_number(&p.chapter_name));
    let name = old_ch.and_then(|c| c["name"].as_str()).unwrap_or(&p.chapter_name).to_lowercase();
    let old_scan = old_ch.map(norm_scanlator).unwrap_or_default();
    let old_lang = old_ch.and_then(|c| crate::chapter_num::group_language(scanlator(c)));
    let old_parsed = old_ch.map(crate::chapter_num::parse_value).unwrap_or_default();
    let old_num_key = old_ch.and_then(chapter_num_key).or_else(|| {
        number.filter(|v| v.is_finite() && *v >= 0.0 && *v < (i64::MAX as f64 / 2000.0)).map(|v| (v * 1000.0).round() as i64)
    });
    let valid_new: Vec<&Value> = new.iter().filter(|c| c["url"].as_str().is_some_and(|u| !u.is_empty())).collect();
    if valid_new.is_empty() {
        return None;
    }
    let new_col = crate::store::colliding_chapter_urls(new_src, new);
    let visible_keys: HashSet<String> = default_visible_for(new_src, new, None, &Default::default())
        .iter()
        .filter(|c| c["url"].as_str().is_some_and(|u| !u.is_empty()))
        .map(|c| crate::store::chapter_state_key_with(new_src, c, new_col.as_ref()).into_owned())
        .collect();
    let name_trimmed = name.trim();
    let pick_best = |pool: Vec<usize>| -> Option<&Value> {
        let compat: Vec<usize> = if let Some(ref ol) = old_lang {
            let filtered: Vec<usize> = pool
                .into_iter()
                .filter(|&i| {
                    crate::chapter_num::group_language(scanlator(valid_new[i]))
                        .as_ref()
                        .is_none_or(|tl| tl.eq_ignore_ascii_case(ol))
                })
                .collect();
            if filtered.is_empty() {
                return None;
            }
            filtered
        } else {
            pool
        };
        compat
            .into_iter()
            .max_by_key(|&i| {
                let c = valid_new[i];
                let cp = crate::chapter_num::parse_value(c);
                let scan_ok = !old_scan.is_empty() && norm_scanlator(c) == old_scan;
                let lang_ok = match (&old_lang, crate::chapter_num::group_language(scanlator(c))) {
                    (Some(ol), Some(tl)) => ol.eq_ignore_ascii_case(&tl),
                    (None, None) => true,
                    _ => false,
                };
                let part_ok = cp.part == old_parsed.part && cp.kind == old_parsed.kind;
                let name_ok = !name_trimmed.is_empty()
                    && c["name"].as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case(name_trimmed));
                let k = crate::store::chapter_state_key_with(new_src, c, new_col.as_ref());
                let vis_ok = visible_keys.contains(k.as_ref());
                (scan_ok, lang_ok, part_ok, name_ok, vis_ok)
            })
            .map(|i| valid_new[i])
    };
    let hit = old_num_key
        .and_then(|nk| {
            let pool: Vec<usize> = valid_new
                .iter()
                .enumerate()
                .filter(|(_, c)| chapter_num_key(c) == Some(nk))
                .map(|(i, _)| i)
                .collect();
            pick_best(pool)
        })
        .or_else(|| {
            if name_trimmed.is_empty() {
                return None;
            }
            let pool: Vec<usize> = valid_new
                .iter()
                .enumerate()
                .filter(|(_, c)| c["name"].as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case(name_trimmed)))
                .map(|(i, _)| i)
                .collect();
            pick_best(pool)
        })?;
    let key = crate::store::chapter_state_key_with(new_src, hit, new_col.as_ref()).into_owned();
    Some(Progress {
        chapter_url: key,
        chapter_name: hit["name"].as_str().unwrap_or("Chapter").to_string(),
        page: p.page,
        pages: p.pages,
        at: p.at,
    })
}

/// Filters or Settings quiet pill beside a source row's header.
fn quiet(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .h(u(26.))
        .px(u(10.))
        .rounded(u(crate::design::resolved().radii.pill))
        .flex()
        .items_center()
        .text_size(u(12.5))
        .cursor_pointer()
        .text_color(rgb(if on { theme::text() } else { theme::muted() }))
        .when(on, |d| d.bg(rgb(theme::hover())).font_weight(FontWeight::SEMIBOLD))
        .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        .child(label.into())
}

fn half() -> gpui::Div {
    div().flex_1().min_w_0().flex().flex_col().gap(u(7.))
}

fn caption(side: &'static str, name: String, color: u32) -> impl IntoElement {
    let tip: SharedString = name.clone().into();
    div()
        .id(SharedString::from(format!("mig-cap-{side}-{name}")))
        .truncate()
        .font_family(crate::fonts::mono())
        .text_size(u(11.))
        .text_color(rgb(color))
        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
        .child(name)
}

fn mark(good: bool) -> AnyElement {
    if good {
        return crate::check(16., theme::text()).into_any_element();
    }
    gpui::svg()
        .path("icons/warning.svg")
        .flex_none()
        .size(u(16.))
        .text_color(rgb(theme::danger_text()))
        .into_any_element()
}

fn difference(now: usize, then: usize) -> String {
    match then.cmp(&now) {
        std::cmp::Ordering::Less => format!("{} fewer", now - then),
        std::cmp::Ordering::Equal => String::new(),
        std::cmp::Ordering::Greater => format!("{} more", then - now),
    }
}

/// One compared fact with each side rendered beneath its cover.
fn fact(name: &'static str, now: Vec<String>, then: Vec<String>, bad: bool) -> impl IntoElement + use<> {
    let column = |side: &'static str, lines: Vec<String>, first: u32, rest: u32| {
        div().flex_1().min_w_0().children(
            lines
                .into_iter()
                .filter(|l| !l.is_empty())
                .enumerate()
                .map(move |(i, line)| {
                    let tip: SharedString = line.clone().into();
                    div()
                        .id(SharedString::from(format!("mig-fact-{name}-{side}-{i}")))
                        .truncate()
                        .text_size(u(if i == 0 { 13. } else { 12. }))
                        .text_color(rgb(if i == 0 { first } else { rest }))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                        .child(line)
                }),
        )
    };
    let (first, rest) = if bad {
        (theme::danger_text(), theme::danger_text())
    } else {
        (theme::text(), theme::faint())
    };
    div()
        .pt(u(9.))
        .pb(u(10.))
        .border_t_1()
        .border_color(rgb(theme::rule()))
        .flex()
        .flex_col()
        .gap(u(3.))
        .child(div().text_size(u(12.)).text_color(rgb(theme::faint())).child(name))
        .child(
            div()
                .flex()
                .gap(u(12.))
                .child(column("now", now, theme::muted(), theme::faint()))
                .child(column("then", then, first, rest)),
        )
}

/// "Chapter 30", or its name when unnumbered.
fn label(c: &Value) -> String {
    match chapter_number(c) {
        Some(n) => format!("Chapter {}", fmt_num(n)),
        None => c["name"].as_str().unwrap_or("Chapter").to_string(),
    }
}

/// The chapter being read, formatted via `label` using collision-aware keys.
fn reading(p: &Progress, source: &str, chapters: &[Value]) -> String {
    let col = crate::store::colliding_chapter_urls(source, chapters);
    match chapters.iter().find(|c| {
        crate::store::chapter_state_key_with(source, c, col.as_ref()) == p.chapter_url.as_str()
            || (col.is_none() && c["url"] == p.chapter_url.as_str())
    }) {
        Some(c) => label(c),
        None => label(&json!({ "name": p.chapter_name })),
    }
}

impl Render for Migrate {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = (CARD_W * CARD, CARD_H * CARD);
        let picked = self.picked;
        let r_mm = design::resolved();
        let mut rows = vec![];
        for t in 0..self.targets.len() {
            let (src_id, name) = (self.targets[t].source.id.clone(), self.targets[t].source.name.clone());
            let set = filters::changed_with_inputs(&self.targets[t].filters, &self.targets[t].defaults, &HashMap::new());
            let filtering = self.draft.as_ref().is_some_and(|d| d.source.id == src_id);
            let setting = self.settings.as_ref().is_some_and(|(_, s, _)| s.id == src_id);
            let head = div()
                .h(u(26.))
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::muted()))
                        .child(name.to_uppercase()),
                )
                .when(!self.busy, |d| {
                    d.child(
                        quiet(
                            SharedString::from(format!("m-filters-{src_id}")),
                            if set > 0 { format!("Filters · {set}") } else { "Filters".into() },
                            set > 0 || filtering,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if filtering {
                                this.close_filters(cx);
                            } else {
                                this.open_filters(t, cx);
                            }
                        })),
                    )
                    .child(
                        quiet(SharedString::from(format!("m-settings-{src_id}")), "Settings", setting).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if setting {
                                    if let Some((es, _, _)) = this.settings.as_ref() {
                                        let es = es.clone();
                                        es.update(cx, |v, cx| v.close_with_flush(cx));
                                    }
                                } else {
                                    this.open_settings(t, cx);
                                }
                            }),
                        ),
                    )
                });
            let body = match &self.targets[t].found {
                Found::Searching => div().text_size(u(13.)).text_color(rgb(theme::faint())).child("searching…").into_any_element(),
                Found::Failed(e) => div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .child(div().min_w_0().text_size(u(13.)).text_color(rgb(theme::faint())).truncate().child(e.clone()))
                    .when(!self.busy, |d| {
                        d.child(
                            ui::action_button_compact(
                                SharedString::from(format!("m-retry-{src_id}")),
                                "Try again",
                                ui::ButtonTone::Secondary,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.search_one(t, cx))),
                        )
                    })
                    .into_any_element(),
                Found::Results { items: list, .. } if list.is_empty() => {
                    div().text_size(u(13.)).text_color(rgb(theme::faint())).child("nothing found").into_any_element()
                }
                Found::Results { items: list, has_more, loading_more, load_more_error, .. } => {
                    let (has_more, loading_more, load_more_error) = (*has_more, *loading_more, load_more_error.clone());
                    let list = list.clone();
                    let source = self.targets[t].source.clone();
                    let mut cards: Vec<_> = list
                        .iter()
                        .enumerate()
                        .map(|(r, m)| {
                            let title = m["title"].as_str().unwrap_or("Untitled").to_string();
                            let m_key = m["url"].as_str().unwrap_or_default();
                            let url = m["thumbnailUrl"].as_str().map(str::to_string);
                            let image = self.covers.get(
                                &self.cache,
                                Some(Fetch::Cover(source.clone())),
                                url.as_deref(),
                                |m: &mut Migrate| &mut m.covers,
                                cx,
                            );
                            let on = picked == Some((t, r));
                            let pick_key = if m_key.is_empty() { format!("{r}") } else { m_key.to_string() };
                            div()
                                .id(SharedString::from(format!("m-pick-{src_id}-{pick_key}")))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap(u(6.))
                                .cursor_pointer()
                                .p(u(4.))
                                .rounded(u(r_mm.radii.btn))
                                .when(r_mm.edge_style != design::EdgeStyle::SolidFill, |d| {
                                    d.border_2().border_color(if on {
                                        if r_mm.allows_colored_outer_ring {
                                            theme::with_alpha(
                                                theme::accent(),
                                                (r_mm.max_accent_border_alpha * 255.).round() as u8,
                                            )
                                        } else {
                                            theme::rim_strong()
                                        }
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                })
                                .when(on && r_mm.edge_style == design::EdgeStyle::SolidFill, |d| {
                                    d.bg(rgb(theme::surface()))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| this.pick(t, r, cx)))
                                .child(cover(image, &title, w, h, 0))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("m-cand-title-{src_id}-{pick_key}")))
                                        .w(u(w))
                                        .text_size(u(12.5))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .tooltip({
                                            let tip = title.clone();
                                            move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into()
                                        })
                                        .child(title),
                                )
                                .into_any_element()
                        })
                        .collect();
                    if has_more {
                        let is_err = load_more_error.is_some();
                        let tip_msg = load_more_error.unwrap_or_default();
                        let more = ui::apply_overlay_rim_stateful(
                            div()
                                .id(SharedString::from(format!("m-more-{src_id}")))
                                .flex_none()
                                .w(u(w))
                                .h(u(h))
                                .mt(u(6.))
                                .rounded(u(r_mm.radii.btn))
                                .bg(rgb(theme::surface())),
                            &r_mm,
                        )
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(u(4.))
                        .px(u(6.))
                        .cursor_pointer()
                        .when(r_mm.edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.hover(|s| s.border_color(theme::rim_strong()).bg(rgb(theme::hover())))
                        })
                        .when(r_mm.edge_style == design::EdgeStyle::SolidFill, |d| {
                            d.hover(|s| s.bg(rgb(theme::hover())))
                        })
                        .when(!tip_msg.is_empty(), |d| {
                            let tip: SharedString = tip_msg.into();
                            d.tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                        })
                        .child(if loading_more {
                            div()
                                .text_size(u(16.))
                                .text_color(rgb(theme::accent_text()))
                                .child("…")
                                .into_any_element()
                        } else if is_err {
                            gpui::svg()
                                .path("icons/refresh.svg")
                                .size(u(15.))
                                .text_color(rgb(theme::danger_text()))
                                .into_any_element()
                        } else {
                            div()
                                .text_size(u(16.))
                                .text_color(rgb(theme::accent_text()))
                                .child("+")
                                .into_any_element()
                        })
                        .child(
                            div()
                                .text_size(u(11.5))
                                .text_color(rgb(if is_err { theme::danger_text() } else { theme::muted() }))
                                .child(if loading_more {
                                    "Loading…"
                                } else if is_err {
                                    "Retry"
                                } else {
                                    "Load more"
                                }),
                        )
                        .when(!self.busy, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| this.load_more(t, cx)))
                        });
                        cards.push(more.into_any_element());
                    }
                    let group = SharedString::from(format!("m-shelf-{src_id}"));
                    let arrow = |dir: i32| {
                        let left = dir < 0;
                        let id = SharedString::from(format!("m-arrow-{src_id}-{dir}"));
                        crate::library::shelf_arrow(
                            id,
                            if left { "‹" } else { "›" },
                            left,
                            group.clone(),
                            cx.listener(move |this, _, _, cx| {
                                this.page(t, dir, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .top(u(6.))
                        .h(u(h))
                    };
                    let (back, on) = (arrow(-1), arrow(1));
                    div()
                        .relative()
                        .flex()
                        .group(group)
                        .child(
                            div()
                                .id(SharedString::from(format!("m-results-{src_id}")))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .gap(u(12.))
                                .overflow_x_scroll()
                                .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                                .restrict_scroll_to_axis()
                                .track_scroll(&self.targets[t].shelf)
                                .children(cards),
                        )
                        .when({
                            let z = crate::zoom().max(0.1);
                            let max_x = f32::from(self.targets[t].shelf.max_offset().x) / z;
                            let sx = (-f32::from(self.targets[t].shelf.offset().x) / z).max(0.);
                            max_x > 0. && sx < max_x - 2.
                        }, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(u(6.))
                                    .right_0()
                                    .h(u(h))
                                    .w(u(28.))
                                    .bg(gpui::linear_gradient(
                                        90.,
                                        gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0x00), 0.),
                                        gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0xDD), 1.),
                                    )),
                            )
                        })
                        .child(crate::scrollbar::horizontal("mig-results-scroll", self.targets[t].shelf.clone()))
                        .child(back)
                        .child(on)
                        .into_any_element()
                }
            };
            rows.push(
                div()
                    .py(u(14.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(head)
                    .child(body),
            );
        }
        let can = picked.is_some() && !self.busy;
        let prefs = self.store.read(cx).prefs();
        let with_chapters = !prefs.migrate_skip_chapters;
        let choices = [
            ("Chapters", !prefs.migrate_skip_chapters),
            ("Categories", !prefs.migrate_skip_categories),
        ];
        let del_on = self.delete_downloads;
        let dl_count = self.downloaded;
        let del_armed = self.confirm_del_dl.is_some_and(|t| t.elapsed() < ui::CONFIRM_FOR);
        let cancel_armed = self.confirm_cancel_q.is_some_and(|t| t.elapsed() < ui::CONFIRM_FOR);
        let busy = self.busy;
        let choices: Vec<_> = choices
            .into_iter()
            .map(|(name, on)| {
                chip(name, name, on)
                    .when(on, |d| {
                        d.child(gpui::svg().path("icons/check.svg").size(u(11.)).text_color(rgb(theme::accent_text())))
                    })
                    .when(busy, |d| d.opacity(0.45))
                    .when(!busy, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            if this.busy {
                                return;
                            }
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| match name {
                                    "Chapters" => p.migrate_skip_chapters = on,
                                    _ => p.migrate_skip_categories = on,
                                })
                            });
                            cx.notify();
                        }))
                    })
            })
            .collect();
        let delete_dl_box = (dl_count > 0).then(|| {
            let r_dl = crate::design::resolved();
            let lbl = if !del_on && del_armed {
                ui::confirm_label("delete old files")
            } else {
                format!("Delete old downloads ({dl_count} ch)")
            };
            let danger_on = del_on || del_armed;
            div()
                .id("mig-delete-old-dl")
                .h(u(ui::BTN_H))
                .px(u(10.))
                .rounded(u(r_dl.radii.btn))
                .flex()
                .items_center()
                .gap(u(7.))
                .cursor_pointer()
                .bg(if danger_on { theme::wash_rgba(theme::danger()) } else { rgb(theme::surface()) })
                .when(r_dl.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(if danger_on {
                        theme::with_alpha(theme::danger(), 0xAA)
                    } else {
                        theme::with_alpha(theme::warning(), 0x66)
                    })
                })
                .when(busy, |d| d.opacity(0.45))
                .child(ui::checkbox(del_on, ui::ControlState::Normal))
                .child(
                    div()
                        .text_size(u(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(if danger_on { theme::danger_text() } else { theme::warning() }))
                        .child(lbl),
                )
                .when(!busy, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        if this.busy {
                            return;
                        }
                        if !del_on {
                            let armed_now = this.confirm_del_dl.is_some_and(|t| t.elapsed() < ui::CONFIRM_FOR);
                            if !armed_now {
                                let stamp = std::time::Instant::now();
                                this.confirm_del_dl = Some(stamp);
                                this.confirm_del_dl_task = Some(cx.spawn(async move |this, cx| {
                                    cx.background_executor().timer(ui::CONFIRM_FOR).await;
                                    let _ = this.update(cx, |this, cx| {
                                        if this.confirm_del_dl == Some(stamp) {
                                            this.confirm_del_dl = None;
                                            this.confirm_del_dl_task = None;
                                            cx.notify();
                                        }
                                    });
                                }));
                                cx.notify();
                                return;
                            }
                            this.confirm_del_dl = None;
                            this.confirm_del_dl_task = None;
                        }
                        this.delete_downloads = !del_on;
                        cx.notify();
                    }))
                })
        });
        let roomy = crate::content_width(window) / crate::zoom().max(0.1) - 80. >= ROOMY;
        let compare = (roomy && !self.targets.is_empty()).then(|| self.compare(with_chapters, window, cx));
        let strip = if roomy { None } else { self.strip(with_chapters, cx) };
        let include = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .child(div().mr(u(4.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("Include"))
            .children(choices)
            .children(delete_dl_box);
        let hint = if roomy { "" } else { "Pick the matching series. Chapters are matched by number." };
        let status = div()
            .flex_1()
            .min_w_0()
            .text_size(u(13.))
            .text_color(rgb(theme::muted()))
            .when(roomy, |d| d.truncate())
            .child(if self.status.is_empty() { hint.into() } else { self.status.clone() });
        let buttons = div()
            .flex_none()
            .max_w_full()
            .flex()
            .flex_wrap()
            .gap(u(10.))
            .child(if self.queue.is_empty() {
                ui::action_button("migrate-cancel", "Cancel", ui::ButtonTone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
                    .into_any_element()
            } else {
                ui::confirm_button("migrate-cancel", "Cancel", ui::confirm_label("cancel"), cancel_armed)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)))
                    .into_any_element()
            })
            .when(!self.queue.is_empty(), |d| {
                d.child(
                    ui::action_button("migrate-skip", "Skip", ui::ButtonTone::Secondary)
                        .when(busy, |d| d.opacity(0.4))
                        .when(!busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.advance_queue(cx);
                            }))
                        }),
                )
            })
            .child(
                ui::action_button("migrate-copy", "Copy", ui::ButtonTone::Secondary)
                    .when(can, |d| d.on_click(cx.listener(|this, _, _, cx| this.migrate(true, cx))))
                    .when(!can, |d| d.opacity(0.4)),
            )
            .child(
                ui::action_button("migrate-move", "Migrate", ui::ButtonTone::Primary)
                    .when(can, |d| d.on_click(cx.listener(|this, _, _, cx| this.migrate(false, cx))))
                    .when(!can, |d| d.opacity(0.4)),
            );
        let bar_in = if compare.is_some() { u(40. + SIDE + 10.) } else { gpui::px(0.) };
        let drawer = self.draft.as_ref().map(|d| {
            let live: HashMap<Path, String> = d
                .inputs
                .iter()
                .map(|(&p, i)| (p, i.read(cx).text.clone()))
                .collect();
            let defaults = self
                .targets
                .iter()
                .find(|t| t.source.id == d.source.id)
                .map(|t| t.defaults.as_slice())
                .unwrap_or(&[]);
            let active = filters::changed_with_inputs(&d.filters, defaults, &live);
            filters::drawer_ex(
                "migrate-filters",
                format!("{} filters", d.source.name),
                d.note.into(),
                "Search again",
                &d.filters,
                &d.inputs,
                &d.scroll,
                active,
                None,
                d.error.as_deref(),
                cx,
            )
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(
                div().px(u(ui::PAGE_PAD)).pt(u(ui::TOP_PAD)).flex().items_end().gap_4().child(ui::page_header_bar(
                    if self.total_count > 1 { "Mass migrate" } else { "Migrate" },
                    (self.total_count > 1).then(|| (format!("{}/{}", self.done_count + 1, self.total_count).into(), ui::StatusTone::Accent)),
                    Some(format!("{} • from {}", self.from_display_title, self.from.source_name).into()),
                    vec![div().w(u(320.)).max_w_full().child(self.query.clone()).into_any_element()],
                )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("migrate-list")
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .restrict_scroll_to_axis()
                            .pl(u(40.))
                            .pr(u(if compare.is_some() { 40. + SIDE + 32. } else { 40. }))
                            .pt(u(8.))
                            .when(self.targets.is_empty(), |d| {
                                let ext_btn = ui::action_button("mig-open-ext", "Open Extensions", ui::ButtonTone::Primary)
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(crate::ShowExtensions), cx);
                                    })
                                    .into_any_element();
                                d.child(ui::empty_state(
                                    "icons/archive.svg",
                                    "No other sources installed",
                                    "Add a source in Extensions to migrate this series.",
                                    Some(ext_btn),
                                ))
                            })
                            .children(rows),
                    )
                    .children(compare)
                    .child(crate::scrollbar("migrate-scroll", (self.scroll.clone(), bar_in))),
            )
            .children(strip)
            .child(div().px(u(40.)).pt(u(14.)).border_t_1().border_color(rgb(theme::rule())).map(|d| {
                if roomy {
                    d.pb(u(14.)).flex().flex_wrap().items_center().gap(u(16.)).child(include.flex_none()).child(status).child(buttons)
                } else {
                    d.child(include).child(div().py(u(14.)).flex().flex_wrap().items_center().gap(u(10.)).child(status).child(buttons))
                }
            }))
            .children(drawer)
            .children(self.settings.as_ref().map(|(view, ..)| view.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_ch(url: &str, n: f64, scanlator: &str, date: i64) -> Value {
        json!({
            "url": url,
            "name": format!("Ch. {n}"),
            "chapterNumber": n,
            "scanlator": scanlator,
            "dateUpload": date,
        })
    }

    fn mk_series(source: &str, chapters: Vec<Value>) -> Series {
        let mut s = Series::new(source.into(), "Source A".into(), json!({ "url": "/s/a", "title": "Alpha" }));
        s.chapters = Arc::new(chapters);
        s.chapter_count = s.chapters.len();
        s.chapters_loaded = true;
        s.in_library = true;
        s
    }

    #[test]
    fn carry_does_not_mark_skipped_chapters_read_and_preserves_unread_and_unnumbered() {
        let mut from = mk_series(
            "1",
            vec![
                mk_ch("/a/4", 4., "GroupA", 400),
                mk_ch("/a/3", 3., "GroupA", 300),
                mk_ch("/a/2", 2., "GroupA", 200),
                mk_ch("/a/1", 1., "GroupA", 100),
                json!({ "url": "/a/extra", "name": "Special Side Story", "chapterNumber": -1. }),
            ],
        );
        from.mark(&["/a/1".into(), "/a/3".into(), "/a/extra".into()], true);
        from.mark(&["/a/2".into()], false);
        let target = vec![
            mk_ch("/b/4", 4., "GroupB", 400),
            mk_ch("/b/3", 3., "GroupB", 300),
            mk_ch("/b/2", 2., "GroupB", 200),
            mk_ch("/b/1", 1., "GroupB", 100),
            json!({ "url": "/b/extra", "name": "special side story", "chapterNumber": -1. }),
            json!({ "url": "", "name": "Broken", "chapterNumber": 5. }),
        ];
        let plan = carry_scoped(&from, "2", &target);
        assert_eq!(plan.read, vec!["/b/1", "/b/3", "/b/extra"], "skipped Ch. 2 and unread Ch. 4 must stay unread");
        assert_eq!(plan.unread, vec!["/b/2"], "explicit unread mark carries over");
        assert_eq!((plan.matched_read, plan.total_read), (3, 3));
    }

    #[test]
    fn carry_scopes_bookmarks_by_scanlator_and_language() {
        let mut from = mk_series(
            "1",
            vec![
                mk_ch("/a/5-en", 5., "[en] Asura", 500),
                mk_ch("/a/6-en", 6., "[en] Asura", 600),
                mk_ch("/a/7-jp", 7., "[jp] RawGroup", 700),
            ],
        );
        from.toggle_bookmark("/a/5-en");
        from.toggle_bookmark("/a/6-en");
        from.toggle_bookmark("/a/7-jp");
        let target = vec![
            mk_ch("/b/5-flame", 5., "[en] Flame", 500),
            mk_ch("/b/5-asura", 5., "[en] Asura", 500),
            mk_ch("/b/5-es", 5., "[es] Spanish", 500),
            mk_ch("/b/6-es", 6., "[es] Spanish", 600),
            mk_ch("/b/6-en", 6., "[en] OtherEN", 600),
            mk_ch("/b/7-es", 7., "[es] Spanish", 700),
        ];
        let plan = carry_scoped(&from, "2", &target);
        assert_eq!(
            plan.bookmarks,
            vec!["/b/5-asura", "/b/6-en"],
            "bookmark targets matching scanlator first, else single same-language group, never wrong explicit language"
        );
    }

    #[test]
    fn apply_migration_preserves_target_fields_and_carries_reader_progress_and_hidden() {
        let mut from = mk_series(
            "1",
            vec![
                mk_ch("/a/1", 1., "KeepGroup", 100),
                mk_ch("/a/2", 2., "SkipGroup", 200),
                mk_ch("/a/3", 3., "KeepGroup", 300),
            ],
        );
        from.added_at = 2000;
        from.categories = vec![2, 3];
        from.history_cleared_at = 500;
        from.hidden_scanlators = vec!["SkipGroup".into(), "OldOnly".into()];
        from.scanlators_chosen = true;
        from.auto_download = Some(true);
        from.reader = Some(crate::store::ReaderPrefs {
            mode: "vertical".into(),
            crop_borders: Some(true),
            zoom: Some(f32::NAN),
            ..Default::default()
        });
        from.mark(&["/a/1".into(), "/a/3".into()], true);
        from.chapter_progress.insert("/a/2".into(), ChapterProgress { page: 7, pages: 20 });
        from.set_progress(Progress { chapter_url: "/a/1".into(), chapter_name: "Ch. 1".into(), page: 4, pages: 10, at: 99 });
        from.tracks.push(crate::store::Track { tracker: 1, media_id: 10, ..Default::default() });

        let mut target = Series::new("2".into(), "Source B".into(), json!({ "url": "/s/b", "title": "Alpha B", "memo": { "k": "v" } }));
        target.added_at = 1000;
        target.categories = vec![1, 2];
        target.chapters = Arc::new(vec![mk_ch("/b/existing", 1., "KeepGroup", 100)]);
        target.auto_download = Some(false);
        target.tracks.push(crate::store::Track { tracker: 1, media_id: 99, ..Default::default() });

        // Empty incoming chapters must NOT wipe target's existing non-empty chapters.
        apply_migration_to_target(
            &mut target,
            &from,
            "2",
            &json!({ "url": "/s/b", "title": "Alpha B", "memo": null, "siteUrl": "" }),
            &[],
            true,
            true,
        );
        assert_eq!(target.chapters.len(), 1, "empty fetch must preserve existing chapters");
        assert_eq!(target.added_at, 1000, "earliest non-zero added_at wins");
        assert_eq!(target.categories, vec![1, 2, 3], "categories union without overwriting");
        assert_eq!(target.auto_download, Some(false), "target auto_download is preserved");
        assert_eq!(target.tracks[0].media_id, 99, "target tracker link is preserved");
        assert_eq!(target.manga["memo"]["k"], "v", "target memo survives null overwrite");
        assert_eq!(target.history_cleared_at, 0, "old source history_cleared_at must not poison target");
        let r = target.reader.as_ref().unwrap();
        assert_eq!(r.mode, "vertical");
        assert_eq!(r.crop_borders, Some(true));
        assert_eq!(r.zoom, None, "non-finite zoom is sanitized");

        // Non-empty fetch carries chapter_progress, active progress page, and matching hidden scanlators.
        let new_chaps = vec![
            mk_ch("/b/1", 1., "KeepGroup", 100),
            mk_ch("/b/2", 2., "SkipGroup", 200),
            mk_ch("/b/3", 3., "KeepGroup", 300),
        ];
        apply_migration_to_target(
            &mut target,
            &from,
            "2",
            &json!({ "url": "/s/b", "title": "Alpha B" }),
            &new_chaps,
            true,
            true,
        );
        assert_eq!(target.marks.get("/b/1"), Some(&true));
        assert_eq!(target.marks.get("/b/2"), None, "skipped chapter remains unmarked");
        assert_eq!(target.marks.get("/b/3"), Some(&true));
        assert_eq!(target.chapter_progress.get("/b/2").map(|p| (p.page, p.pages)), Some((7, 20)));
        assert_eq!(target.chapter_progress.get("/b/1").map(|p| (p.page, p.pages)), Some((4, 10)), "active progress chapter retains page after marks");
        assert_eq!(target.hidden_scanlators, vec!["SkipGroup"]);
        assert!(target.scanlators_chosen);
    }

    #[test]
    fn hidden_scanlators_never_hides_all_target_groups_and_reconciles_collisions() {
        let mut from = mk_series("1", vec![mk_ch("/ch/1", 1., "GroupA", 100), mk_ch("/ch/2", 2., "GroupB", 200)]);
        from.hidden_scanlators = vec!["GroupA".into()];
        from.scanlators_chosen = true;
        from.mark(&["/ch/1".into()], true);

        let mut target = Series::new("2".into(), "Source B".into(), json!({ "url": "/s/b", "title": "Alpha" }));
        target.hidden_scanlators = vec!["GroupB".into()];
        target.scanlators_chosen = true;
        // Pre-existing secondary merged chapter sharing URL `/ch/1` under bare key.
        target.chapters = Arc::new(vec![json!({ "url": "/ch/1", "name": "Ch. 1", "chapterNumber": 1., "scanlator": "GroupB", "_sourceId": "9" })]);
        target.marks.insert("/ch/1".into(), false);

        let incoming = vec![mk_ch("/ch/1", 1., "GroupA", 100), mk_ch("/ch/2", 2., "GroupB", 200)];
        apply_migration_to_target(&mut target, &from, "2", &json!({ "url": "/s/b", "title": "Alpha" }), &incoming, true, true);
        assert_eq!(target.hidden_scanlators, vec!["GroupB"], "must not hide all groups");
        assert_eq!(target.marks.get("/ch/1"), Some(&true), "primary `/ch/1` gets migrated read mark");
        assert_eq!(target.marks.get("\u{1}m:9\u{1}/ch/1"), Some(&false), "secondary bare key reconciled cleanly");
    }

    #[test]
    fn newer_target_progress_preserved_and_unmatched_bookmarks_report_loss() {
        let mut from = mk_series("1", vec![mk_ch("/a/1", 1., "[en] A", 100), mk_ch("/a/2", 2., "[en] A", 200)]);
        from.progress = Some(Progress { chapter_url: "/a/1".into(), chapter_name: "Ch. 1".into(), page: 2, pages: 10, at: 50 });

        let mut target = Series::new("2".into(), "Source B".into(), json!({ "url": "/s/b", "title": "Alpha" }));
        target.progress = Some(Progress { chapter_url: "/b/2".into(), chapter_name: "Ch. 2".into(), page: 9, pages: 15, at: 200 });
        let incoming = vec![mk_ch("/b/1", 1., "[en] A", 100), mk_ch("/b/2", 2., "[en] A", 200)];
        apply_migration_to_target(&mut target, &from, "2", &json!({ "url": "/s/b", "title": "Alpha" }), &incoming, true, true);
        assert_eq!(target.progress.as_ref().map(|p| (p.chapter_url.as_str(), p.at)), Some(("/b/2", 200)));

        let mut bm_only = mk_series("1", vec![mk_ch("/a/7", 7., "[jp] Raw", 700)]);
        bm_only.toggle_bookmark("/a/7");
        let target_es = vec![mk_ch("/b/7", 7., "[es] Spanish", 700)];
        let carried = Carried::new(&bm_only, "2", &target_es, 1);
        let (good, _, _) = verdict(&bm_only, "2", &target_es, &carried, true);
        assert!(!good, "zero matched bookmarks must not report success");

        // Wrong explicit language progress must return None instead of jumping to Spanish.
        let jp_p = Progress { chapter_url: "/a/7".into(), chapter_name: "Ch. 7".into(), page: 2, pages: 10, at: 50 };
        assert!(map_progress_scoped(&jp_p, "1", &bm_only.chapters, "2", &target_es).is_none());
    }

    #[test]
    fn multipart_buckets_stay_independent_and_verdict_uses_singular_grammar() {
        let mut from = mk_series(
            "1",
            vec![
                json!({ "url": "/a/5a", "name": "Ch. 5 Part 1", "chapterNumber": 5., "scanlator": "A" }),
                json!({ "url": "/a/5b", "name": "Ch. 5 Part 2", "chapterNumber": 5., "scanlator": "A" }),
            ],
        );
        from.mark(&["/a/5a".into()], true);
        from.mark(&["/a/5b".into()], false);
        let target = vec![
            json!({ "url": "/b/5a", "name": "Ch. 5 Part 1", "chapterNumber": 5., "scanlator": "A" }),
            json!({ "url": "/b/5b", "name": "Ch. 5 Part 2", "chapterNumber": 5., "scanlator": "A" }),
        ];
        let plan = carry_scoped(&from, "2", &target);
        assert_eq!(plan.read, vec!["/b/5a"]);
        assert_eq!(plan.unread, vec!["/b/5b"]);

        let carried = Carried::new(&from, "2", &target, 2);
        let (good, _, why) = verdict(&from, "2", &target, &carried, true);
        assert!(good);
        assert!(why.contains("stays read."), "expected singular verb in {why:?}");
    }

    #[test]
    fn a_match_says_what_happens_to_your_progress() {
        let list = |top: i64, group: &str| {
            (1..=top)
                .rev()
                .map(|n| mk_ch(&format!("/{group}/{n}"), n as f64, group, n * 1000))
                .collect::<Vec<_>>()
        };
        let mut from = mk_series("1", list(48, "a"));
        let told = |from: &Series, new: &[Value], with: bool| {
            let (good, _, why) = verdict(from, "2", new, &Carried::new(from, "2", new, new.len()), with);
            (good, why)
        };
        assert_eq!(told(&from, &list(5, "b"), true), (true, "There's no progress to carry over.".into()));

        from.mark(&(1..30).map(|n| format!("/a/{n}")).collect::<Vec<_>>(), true);
        from.progress = Some(Progress { chapter_url: "/a/30".into(), chapter_name: "Ch. 30".into(), page: 13, pages: 22, at: 1 });
        assert_eq!(told(&from, &list(51, "b"), true), (true, "29 chapters stay read.".into()));
        assert_eq!(told(&from, &list(22, "b"), true), (false, "There's no Chapter 30 here. 22 of 29 read chapters stay read.".into()));
        assert!(!told(&from, &[], true).0);
        assert!(!told(&from, &list(51, "b"), false).0, "leaving chapters out leaves progress behind");
    }

    #[test]
    fn several_releases_of_a_chapter_count_once() {
        let all: Vec<Value> = [3, 2, 1]
            .into_iter()
            .flat_map(|n| [mk_ch(&format!("/a/{n}"), n as f64, "a", n * 1000), mk_ch(&format!("/b/{n}"), n as f64, "b", n * 1000)])
            .chain([mk_ch("/b/4", 4., "b", 4000)])
            .collect();
        let side = Side::of(&default_visible_for("1", &all, None, &Default::default()), &all);
        assert_eq!((side.count, side.latest.as_str(), side.date), (4, "Chapter 4", 4000));
        assert_eq!(side.groups, ["b", "a"]);
        assert_eq!((difference(48, 51), difference(48, 22), difference(4, 4)), ("3 more".into(), "26 fewer".into(), String::new()));
    }

    #[test]
    fn progress_maps_by_number_then_name() {
        let p = Progress { chapter_url: "/a/5".into(), chapter_name: "Ch. 5".into(), page: 3, pages: 20, at: 1 };
        let old = vec![json!({"url":"/a/5","name":"Ch. 5","chapterNumber":5.0})];
        let new = vec![json!({"url":"/b/6","name":"Episode 6","chapterNumber":6.0}), json!({"url":"/b/5","name":"Episode 5","chapterNumber":5.0})];
        let m = map_progress(&p, &old, &new).unwrap();
        assert_eq!((m.chapter_url.as_str(), m.page), ("/b/5", 3));
        let by_name = vec![json!({"url":"/c/x","name":"ch. 5","chapterNumber":-1.0})];
        let old_unnumbered = vec![json!({"url":"/a/5","name":"Ch. 5","chapterNumber":-1.0})];
        assert_eq!(map_progress(&p, &old_unnumbered, &by_name).unwrap().chapter_url, "/c/x");
        assert!(map_progress(&p, &old, &[json!({"url":"/z","name":"Other","chapterNumber":9.0})]).is_none());
        let md = vec![json!({"url":"/a/5","name":"Ch.5 - Things I Memorized","chapterNumber":-1.0})];
        let comix = vec![json!({"url":"/c/5","name":"Chapter 5: Things I Memorized","chapterNumber":5.0})];
        assert_eq!(map_progress(&p, &md, &comix).unwrap().chapter_url, "/c/5");
        assert_eq!(name_number("Episode 12.5"), Some(12.5));
        assert_eq!(name_number("Vol.2 Ch.10"), Some(10.));
    }

    #[test]
    fn dedup_manga_items_drops_blank_and_duplicate_urls() {
        let mut seen = HashSet::new();
        let out = dedup_manga_items(
            vec![
                json!({ "url": "  ", "title": "Blank" }),
                json!({ "url": "/a", "title": "First" }),
                json!({ "url": "/a", "title": "Dup" }),
                json!({ "url": "/b", "title": "Second" }),
            ],
            &mut seen,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["title"], "First");
        assert_eq!(out[1]["title"], "Second");
    }
}

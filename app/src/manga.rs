//! One series: details, then its chapters, in one scrolling list (some series have thousands).
//! Chapters can be searched and filtered by scanlator, which on multi-language sources means by language too.

use crate::scrollbar;
use crate::u;
use crate::covers::{Covers, Fetch, Folder, earliest_chapter, local_key};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput, ime_hook};
use crate::store::{ChapterProgress, Store, now_ms, scanlator_counts, visible_chapters};
use crate::{Source, pill, theme};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ListAlignment, ListState, ObjectFit, ParentElement, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, canvas, div, img, list, point, prelude::FluentBuilder,
    px, relative, rgb,
};
use serde_json::{Value, json};
use std::sync::Arc;

const DATE_W: f32 = 96.;
const PAD: f32 = crate::ui::PANEL_PAD;
/// Tags shown before the rest are folded away.
const TAGS_SHOWN: usize = 6;
/// A description longer than this is folded to DESC_FOLD_H until opened, and can be folded again.
const DESC_FOLD_CHARS: usize = 240;
const DESC_FOLD_H: f32 = 84.;
/// The series panel's base width beside the grid (runtime width comes from `design::resolved()`).
#[allow(dead_code)]
pub const PANEL: f32 = 440.;

const ZOOM_IN: std::time::Duration = std::time::Duration::from_millis(340);
const ZOOM_OUT: std::time::Duration = std::time::Duration::from_millis(280);

/// The cover opened large.
struct Zoom {
    image: Arc<gpui::RenderImage>,
    /// The large copy is loaded, and is ours to free.
    full: bool,
    closing: bool,
}

pub enum MangaEvent {
    Back,
    ToggleExpand,
    Read { chapters: Arc<Vec<Value>>, index: usize, page: usize },
    Migrate,
    SearchQuery(String),
    SourceSettings(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChapterFilter {
    All,
    Unread,
    Read,
    Bookmarked,
    Downloaded,
}

impl ChapterFilter {
    const ALL: [ChapterFilter; 5] = [
        ChapterFilter::All,
        ChapterFilter::Unread,
        ChapterFilter::Read,
        ChapterFilter::Bookmarked,
        ChapterFilter::Downloaded,
    ];

    fn label(self) -> &'static str {
        match self {
            ChapterFilter::All => "All",
            ChapterFilter::Unread => "Unread",
            ChapterFilter::Read => "Read",
            ChapterFilter::Bookmarked => "Bookmarked",
            ChapterFilter::Downloaded => "Downloaded",
        }
    }
}

#[derive(Clone, Copy)]
enum Item {
    Hero,
    Bar,
    Header,
    Row(usize),
    Empty,
}

pub struct MangaView {
    pub source: Source,
    cache: Entity<ImageCache>,
    store: Entity<Store>,
    registry: Entity<crate::registry::Registry>,
    covers: Covers,
    /// The cover and its blurred copy.
    backdrop: Option<(Arc<gpui::RenderImage>, Arc<gpui::RenderImage>)>,
    /// Keeps the last rendered cover visible while a metadata refresh swaps URLs or decodes.
    last_cover: Option<Arc<gpui::RenderImage>>,
    /// Extracted accent tint from the cover when adaptive_accent is on.
    adaptive_tint: Option<(Arc<gpui::RenderImage>, u32)>,
    /// Set for a series opened from Downloaded, which can borrow its cover from disk
    folder: Option<Folder>,
    zoom: Option<Zoom>,
    zoom_gen: u64,
    cover_rev: u64,
    /// Where the small cover is on screen.
    thumb_at: std::rc::Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    pub manga: Value,
    chapters: Arc<Vec<Value>>,
    /// Shown from downloads alone, so only downloaded chapters list.
    local: bool,
    /// Hidden scanlators. Until the user picks, only the main group shows.
    hidden: Vec<String>,
    chosen: bool,
    tags_open: bool,
    desc_open: bool,
    /// Counts toggles so each one restarts the animation, and the text's full height once drawn.
    desc_moves: usize,
    desc_full: std::rc::Rc<std::cell::Cell<f32>>,
    /// `menu_closed` stops the click that closed the menu from reopening it.
    menu: bool,
    menu_closed: Option<std::time::Instant>,
    /// Chapters after the scanlator filter, and the rows left after the search.
    visible: Arc<Vec<Value>>,
    rows: Vec<usize>,
    ch_filter: ChapterFilter,
    interval: Option<i64>,
    select_mode: bool,
    selected_urls: std::collections::BTreeSet<String>,
    last_selected_row: Option<usize>,
    copied_title: bool,
    copied_title_gen: u64,
    copied_share_gen: u64,
    hero_more_open: bool,
    hero_more_closed: Option<std::time::Instant>,
    ch_sort_menu: bool,
    ch_sort_closed: Option<std::time::Instant>,
    search: Entity<TextInput>,
    list: ListState,
    /// The list caches row heights, so re-measure after a zoom change.
    zoom_seen: f32,
    items: Vec<Item>,
    status: SharedString,
    updating: bool,
    /// The last update didn't load, so the site may want a sign-in.
    failed: bool,
    /// Read state of each chapter in `visible`, and the bookmarked urls, from the saved record.
    read: Vec<bool>,
    partial: Vec<Option<ChapterProgress>>,
    bookmarks: std::collections::BTreeSet<String>,
    /// `(source_id, folder_name)` pairs of chapters on disk across primary and merged sources.
    downloaded: std::collections::HashSet<(String, String)>,
    downloads_gen_seen: u64,
    row_card_seen: bool,
    /// The categories menu, and when it last closed so the click that closed it doesn't reopen it.
    cat_menu: bool,
    cat_closed: Option<std::time::Instant>,
    cat_scroll: ScrollHandle,
    scan_scroll: ScrollHandle,
    cat_focus: FocusHandle,
    cat_prev: Option<FocusHandle>,
    cat_typed: Entity<TextInput>,
    /// Forgets what was typed after a pause
    cat_forget: Option<gpui::Task<()>>,
    /// The chapter whose actions menu is open, and where.
    row_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    /// The trackers drawer, over the panel while open.
    tracking: Option<Entity<crate::tracking::Tracking>>,
    /// Bumped when the store, downloads, chapters, scanlator filter or search change. The chapter rows are only
    /// rebuilt then, since that copies every chapter.
    data_gen: u64,
    built: Option<u64>,
    series_sig: u64,
    /// The search text the rows are filtered by.
    query: String,
    groups: Vec<(String, usize)>,
    desc_blocks: Vec<crate::rich::Block>,
    dl_completed_gen: u64,
    had_active_downloads: bool,
    /// The download choices beside the chapter sort, and when they last closed
    dl_menu: bool,
    dl_closed: Option<std::time::Instant>,
    /// How far each tracker icon's colour has filled, for the ones that have been hovered
    link_fills: std::collections::HashMap<i64, Fill>,
    edit_open: bool,
    ov_title: Entity<TextInput>,
    ov_author: Entity<TextInput>,
    ov_artist: Entity<TextInput>,
    ov_genre: Entity<TextInput>,
    ov_desc: Entity<TextInput>,
    ov_cover: Entity<TextInput>,
    ov_status: Option<i64>,
    ov_notes: Entity<TextInput>,
    ov_year: Entity<TextInput>,
    ov_month: Entity<TextInput>,
    ov_day: Entity<TextInput>,
    ov_pending_cover: Option<(Vec<u8>, &'static str, std::path::PathBuf)>,
    ov_note: String,
    merge_open: bool,
    merge_search: Entity<TextInput>,
    merge_scroll: ScrollHandle,
    merge_confirm: Option<(String, String)>,
    merge_confirm_task: Option<gpui::Task<()>>,
    scan_search: Entity<TextInput>,
    scan_include: std::collections::HashSet<String>,
    dl_range_expr: Entity<TextInput>,
    dl_range_err: String,
    copied_share: bool,
    recs_open: bool,
    recs_loading: bool,
    recs: Option<Result<Vec<crate::recs::Rec>, String>>,
    confirm_action: Option<&'static str>,
    confirm_task: Option<gpui::Task<()>>,
    pub(crate) expanded: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<MangaEvent> for MangaView {}

impl MangaView {
    pub fn new(
        source: Source,
        cache: Entity<ImageCache>,
        store: Entity<Store>,
        registry: Entity<crate::registry::Registry>,
        manga: Value,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(source, cache, store, registry, manga, None, cx)
    }

    /// A series shown from its downloads alone: no network, and only these chapters.
    pub fn local(
        source: Source,
        cache: Entity<ImageCache>,
        store: Entity<Store>,
        registry: Entity<crate::registry::Registry>,
        manga: Value,
        chapters: Vec<Value>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(source, cache, store, registry, manga, Some(chapters), cx)
    }

    fn build(
        source: Source,
        cache: Entity<ImageCache>,
        store: Entity<Store>,
        registry: Entity<crate::registry::Registry>,
        mut manga: Value,
        local: Option<Vec<Value>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_local = local.is_some();
        // Saved series show their stored chapters straight away until the update below lands.
        let saved = if is_local {
            store.read(cx).get(&source.id, manga["url"].as_str().unwrap_or_default()).cloned()
        } else {
            let url = manga["url"].as_str().unwrap_or_default().to_string();
            store.update(cx, |s, _| {
                s.ensure_chapters(&source.id, &url);
                s.get(&source.id, &url).cloned()
            })
        };
        if let Some(s) = &saved {
            manga["url"] = s.url().into();
        }
        let search = cx.new(|cx| TextInput::new("Search chapters…", cx));
        let downloads = crate::downloads::get(cx);
        let (dl_completed_gen, had_active_downloads) = {
            let dl = downloads.read(cx);
            (dl.completed_gen, dl.touches_series(&source.id, manga["title"].as_str().unwrap_or_default()))
        };
        let cat_focus = cx.focus_handle();
        let cat_typed = cx.new(|cx| TextInput::unseen(cat_focus.clone(), cx));
        let subs = vec![
            cx.observe(&cat_typed, Self::on_cat_typed),
            cx.on_release(|this, cx| {
                let backdrop = this.backdrop.take().map(|(_, blurred)| blurred);
                let large = this.zoom.take().filter(|z| z.full).map(|z| z.image);
                crate::drop_images(cx, None, backdrop.into_iter().chain(large).collect());
            }),
            cx.observe(&store, |this, _, cx| {
                let (sig, dl_gen, ch_changed) = {
                    let s = this.store.read(cx);
                    let ch_changed = !this.local
                        && s.get(&this.source.id, this.url())
                            .is_some_and(|rec| !Arc::ptr_eq(&rec.chapters, &this.chapters));
                    (this.compute_series_sig(cx), s.downloads_gen(), ch_changed)
                };
                if dl_gen != this.downloads_gen_seen {
                    this.downloads_gen_seen = dl_gen;
                    this.downloaded = this.scan_downloaded(cx);
                }
                if ch_changed {
                    this.sync_chapters_from_store(cx);
                }
                if sig != this.series_sig {
                    this.series_sig = sig;
                    this.changed(cx);
                } else {
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            // The input only emits on Enter, and also notifies when just the cursor moves, so compare the text.
            cx.observe(&search, |this, search, cx| {
                let query = search.read(cx).text.trim().to_lowercase();
                if query != this.query {
                    this.query = query;
                    this.changed(cx);
                }
            }),
            cx.observe(&downloads, |this, downloads, cx| this.on_downloads(downloads, cx)),
        ];
        let mut subs = subs;
        let status = if is_local {
            String::new()
        } else if !source.installed {
            format!("{} isn't installed. Showing what was saved.", source.name)
        } else {
            String::new()
        };
        let chapters = local.map(Arc::new).or_else(|| saved.as_ref().map(|s| s.chapters.clone())).unwrap_or_default();
        let downloaded = scan_downloaded_chapters(
            &source,
            registry.read(cx),
            manga["title"].as_str().unwrap_or_default(),
            &chapters,
        );
        let downloads_gen_seen = store.read(cx).downloads_gen();
        let row_card_seen = crate::design::resolved().row_card_style;
        let groups = scanlator_counts(&chapters);
        let desc_blocks = manga["description"].as_str().filter(|t| !t.trim().is_empty()).map(crate::rich::parse).unwrap_or_default();
        let title = manga["title"].as_str().unwrap_or_default();
        let is_local_source = source.id == crate::local::SOURCE_ID;
        let folder = if is_local_source {
            let dir = std::path::PathBuf::from(manga["url"].as_str().unwrap_or_default());
            dir.is_dir().then(|| Folder { key: local_key(&dir), chapter: earliest_chapter(&chapters), dir })
        } else if is_local {
            crate::downloads::series_dir(&source, title).map(|dir| Folder { key: local_key(&dir), chapter: earliest_chapter(&chapters), dir })
        } else {
            None
        };
        let plain = |ph: &str, cx: &mut Context<Self>| {
            let ph = ph.to_string();
            cx.new(|cx| {
                let mut t = TextInput::new(ph, cx);
                t.icon = false;
                t
            })
        };
        let ov_title = plain("Custom title (blank = default)", cx);
        let ov_author = plain("Custom author", cx);
        let ov_artist = plain("Custom artist", cx);
        let ov_genre = plain("Custom genres (comma-separated)", cx);
        let ov_cover = plain("Local image path (blank = default)", cx);
        let ov_year = plain("Year", cx);
        let ov_month = plain("Month", cx);
        let ov_day = plain("Day", cx);
        let ov_desc = cx.new(|cx| {
            let mut t = TextInput::new("Custom description (blank = default)…", cx);
            t.icon = false;
            t.multiline = true;
            t.lines_shown = 3;
            t
        });
        let ov_notes = cx.new(|cx| {
            let mut t = TextInput::new("Personal notes (Enter for newline)…", cx);
            t.icon = false;
            t.multiline = true;
            t.lines_shown = 4;
            t
        });
        let merge_search = cx.new(|cx| TextInput::new("Filter library series to merge…", cx));
        let scan_search = cx.new(|cx| {
            let mut t = TextInput::new("Filter scanlators…", cx);
            t.compact = true;
            t
        });
        subs.push(cx.observe(&merge_search, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&scan_search, |_, _, cx| cx.notify()));
        let dl_range_expr = cx.new(|cx| {
            let mut t = TextInput::new("1-10, 15, 20-", cx);
            t.icon = false;
            t.compact = true;
            t
        });
        subs.push(cx.subscribe(&dl_range_expr, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.submit_download_range(cx);
            }
        }));
        subs.push(cx.observe(&dl_range_expr, |this, _, cx| {
            if !this.dl_range_err.is_empty() {
                this.dl_range_err.clear();
                cx.notify();
            }
        }));
        let saved_scan_include: std::collections::HashSet<String> = if is_local {
            Default::default()
        } else {
            let skey = crate::store::LibraryOptions::series_key(&source.id, manga["url"].as_str().unwrap_or_default());
            store
                .read(cx)
                .prefs()
                .library_options
                .series_scan_include
                .get(&skey)
                .into_iter()
                .flatten()
                .cloned()
                .collect()
        };
        let default_filter = &store.read(cx).prefs().chapter_filter;
        let ch_filter = ChapterFilter::ALL.into_iter().find(|f| f.label() == default_filter).unwrap_or(ChapterFilter::All);
        let mut view = MangaView {
            folder,
            source,
            cache,
            store,
            registry,
            covers: Covers::default(),
            backdrop: None,
            last_cover: None,
            adaptive_tint: None,
            zoom: None,
            zoom_gen: 0,
            cover_rev: 0,
            thumb_at: Default::default(),
            manga,
            chapters,
            hidden: if is_local { vec![] } else { saved.as_ref().map(|s| s.hidden_scanlators.clone()).unwrap_or_default() },
            chosen: is_local || !saved_scan_include.is_empty() || saved.as_ref().is_some_and(|s| s.scanlators_chosen),
            tags_open: false,
            desc_open: false,
            desc_moves: 0,
            desc_full: Default::default(),
            local: is_local,
            // NANO_DEMO_MODE=series-menu opens with the scanlator menu shown (for testing).
            menu: crate::demo_mode() == "series-menu",
            menu_closed: None,
            visible: Arc::default(),
            rows: vec![],
            ch_filter,
            interval: None,
            select_mode: false,
            selected_urls: Default::default(),
            last_selected_row: None,
            copied_title: false,
            copied_title_gen: 0,
            copied_share_gen: 0,
            hero_more_open: false,
            hero_more_closed: None,
            ch_sort_menu: false,
            ch_sort_closed: None,
            search,
            zoom_seen: 0.,
            list: ListState::new(0, ListAlignment::Top, u(800.)),
            items: vec![],
            read: vec![],
            partial: vec![],
            bookmarks: Default::default(),
            row_menu: None,
            cat_menu: false,
            cat_closed: None,
            cat_scroll: ScrollHandle::new(),
            scan_scroll: ScrollHandle::new(),
            cat_focus,
            cat_prev: None,
            cat_typed,
            cat_forget: None,
            downloaded,
            downloads_gen_seen,
            row_card_seen,
            tracking: None,
            status: status.into(),
            data_gen: 0,
            built: None,
            series_sig: 0,
            query: String::new(),
            groups,
            desc_blocks,
            dl_completed_gen,
            had_active_downloads,
            dl_menu: false,
            dl_closed: None,
            link_fills: Default::default(),
            edit_open: false,
            ov_title,
            ov_author,
            ov_artist,
            ov_genre,
            ov_desc,
            ov_cover,
            ov_status: None,
            ov_notes,
            ov_year,
            ov_month,
            ov_day,
            ov_pending_cover: None,
            ov_note: String::new(),
            merge_open: false,
            merge_search,
            merge_scroll: ScrollHandle::new(),
            merge_confirm: None,
            merge_confirm_task: None,
            scan_search,
            scan_include: saved_scan_include,
            dl_range_expr,
            dl_range_err: String::new(),
            copied_share: false,
            recs_open: false,
            recs_loading: false,
            recs: None,
            confirm_action: None,
            confirm_task: None,
            expanded: false,
            updating: false,
            failed: false,
            _subs: subs,
        };
        view.update(cx);
        view
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        if self.updating || self.local || !self.source.installed {
            return; // extension's gone, so show what was saved
        }
        if self.source.id == crate::local::SOURCE_ID {
            let dir = std::path::PathBuf::from(self.url());
            self.updating = true;
            cx.spawn(async move |this, cx| {
                let chs = cx.background_executor().spawn(async move { crate::local::chapters(&dir) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.updating = false;
                    this.chapters = Arc::new(chs);
                    if let Some(f) = &mut this.folder
                        && f.chapter.is_none()
                    {
                        f.chapter = earliest_chapter(&this.chapters);
                    }
                    this.groups = scanlator_counts(&this.chapters);
                    this.status = "".into();
                    this.changed(cx);
                    this.save_if_known(cx);
                });
            })
            .detach();
            return;
        }
        let saved = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.manga.clone());
        let request = match saved.as_ref().and_then(|s| crate::store::with_found_id(s, &self.manga)) {
            Some(manga) => json!({ "manga": manga, "chapters": [] }),
            None => json!({ "manga": saved.as_ref().unwrap_or(&self.manga), "chapters": &*self.chapters }),
        };
        let source = self.source.clone();
        self.updating = true;
        self.failed = false;
        self.status = if self.chapters.is_empty() { "loading chapters…".into() } else { "".into() };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "update", request).await;
            let _ = this.update(cx, |this, cx| {
                this.updating = false;
                match result {
                    Ok(v) => {
                        this.manga = v["manga"].clone();
                        this.desc_blocks = this.manga["description"].as_str().filter(|t| !t.trim().is_empty()).map(crate::rich::parse).unwrap_or_default();
                        let fresh = v["chapters"].as_array().cloned().unwrap_or_default();
                        let (src_id, cur_url) = (this.source.id.clone(), this.url().to_string());
                        let saved_site = this.store.update(cx, |s, cx| {
                            s.follow_rename(&src_id, &cur_url, v["siteUrl"].as_str(), &fresh, cx);
                            s.get(&src_id, &cur_url).and_then(|entry| entry.site_url().map(str::to_string))
                        });
                        if let Some(obj) = this.manga.as_object_mut() {
                            match saved_site {
                                Some(site) => {
                                    obj.insert("siteUrl".into(), site.into());
                                }
                                None => {
                                    obj.remove("siteUrl");
                                }
                            }
                        }
                        this.chapters = Arc::new(crate::store::Store::merge_refreshed_chapters(&this.source.id, &this.chapters, fresh));
                        this.groups = scanlator_counts(&this.chapters);
                        this.changed(cx);
                        this.status = "".into();
                        this.save_if_known(cx);
                        if crate::demo().is_some() && !this.chapters.is_empty() && !crate::demo_mode().starts_with("series") {
                            let last = this.chapters.len() - 1;
                            let preserve = this.store.read(cx).prefs().preserve_position_on_read;
                            let page = this.store.read(cx).get(&this.source.id, this.url()).map_or(0, |s| {
                                let k = s.chapter_key_for_list(&this.chapters, &this.chapters[last]);
                                s.resume_page_with(k.as_ref(), preserve)
                            });
                            cx.emit(MangaEvent::Read { chapters: this.chapters.clone(), index: last, page });
                        }
                    }
                    Err(e) => {
                        this.status = e.into();
                        this.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the source's site in the app to sign in, then loads the series again.
    fn open_site(&mut self, cx: &mut Context<Self>) {
        let closed = crate::challenge::browse(cx, &self.source);
        cx.spawn(async move |this, cx| {
            if closed.await.is_ok() {
                let _ = this.update(cx, |this, cx| this.update(cx));
            }
        })
        .detach();
    }

    // Fetching details alone should never create a library record.
    fn save_if_known(&self, cx: &mut Context<Self>) {
        if self.store.read(cx).get(&self.source.id, self.url()).is_some() {
            self.save(cx, |_| {});
        }
    }

    fn save(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::store::Series)) {
        let (source, manga, chapters, hidden, chosen, local) =
            (self.source.clone(), self.manga.clone(), self.chapters.clone(), self.hidden.clone(), self.chosen, self.local);
        self.store.update(cx, |store, cx| {
            store.update(&source.id, &source.name, &manga, cx, |s| {
                s.manga = manga.clone();
                if !local || s.chapters.is_empty() {
                    s.chapters = chapters;
                    s.hidden_scanlators = hidden;
                    s.scanlators_chosen = chosen;
                }
                f(s);
            });
        });
    }

    fn toggle_library(&mut self, cx: &mut Context<Self>) {
        let (source, manga) = (self.source.clone(), self.manga.clone());
        if self.store.read(cx).get(&self.source.id, self.url()).is_some_and(|s| s.in_library) {
            self.save(cx, |_| {});
            let url = self.url().to_string();
            return self.store.update(cx, |store, cx| store.remove_from_library(&source.id, &url, cx));
        }
        crate::menu::request_add(source, manga, Some(cx.weak_entity()), cx);
    }

    pub(crate) fn add_confirmed(&mut self, cx: &mut Context<Self>) {
        let defaults = self.store.read(cx).default_category_ids();
        self.save(cx, |s| {
            s.in_library = true;
            s.added_at = now_ms();
            if s.categories.is_empty() && !defaults.is_empty() {
                s.categories = defaults;
            }
        });
        let auto_link = self.store.read(cx).prefs().auto_link_tracker;
        let has_track = self.store.read(cx).get(&self.source.id, self.url()).is_some_and(|s| !s.tracks.is_empty());
        if auto_link && !has_track {
            self.open_tracking(cx);
        }
    }

    fn open_edit_override(&mut self, cx: &mut Context<Self>) {
        // Refresh override cover existence off the UI thread so slow/offline paths cannot stall click response.
        let paths: Vec<((String, String), String)> = self
            .store
            .read(cx)
            .all_overrides()
            .iter()
            .filter_map(|(k, ov)| {
                let p = ov.cover_path.trim();
                (!p.is_empty()).then(|| (k.clone(), p.to_string()))
            })
            .collect();
        let store = self.store.clone();
        cx.spawn(async move |_, cx| {
            let exists_map: std::collections::HashMap<(String, String), bool> = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .map(|(k, p)| (k, std::path::Path::new(&p).is_file()))
                        .collect()
                })
                .await;
            store.update(cx, |s, cx| s.apply_override_cover_exists(exists_map, cx));
        })
        .detach();
        let local_info = self.folder.as_ref().and_then(|f| crate::local::read_comic_info(&f.dir));
        let ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        let seed = |ov_val: String, xml_val: Option<&str>| {
            if !ov_val.trim().is_empty() { ov_val } else { xml_val.unwrap_or_default().to_string() }
        };
        self.ov_title.update(cx, |i, cx| i.set_text(seed(ov.title, local_info.as_ref().and_then(|x| x.title.as_deref())), cx));
        self.ov_author.update(cx, |i, cx| i.set_text(seed(ov.author, local_info.as_ref().and_then(|x| x.author.as_deref())), cx));
        self.ov_artist.update(cx, |i, cx| i.set_text(seed(ov.artist, local_info.as_ref().and_then(|x| x.artist.as_deref())), cx));
        self.ov_genre.update(cx, |i, cx| i.set_text(seed(ov.genre, local_info.as_ref().and_then(|x| x.genre.as_deref())), cx));
        self.ov_desc.update(cx, |i, cx| i.set_text(seed(ov.description, local_info.as_ref().and_then(|x| x.summary.as_deref())), cx));
        self.ov_cover.update(cx, |i, cx| i.set_text(ov.cover_path, cx));
        self.ov_status = ov.status.or_else(|| local_info.as_ref().and_then(|x| x.status));
        self.ov_notes.update(cx, |i, cx| i.set_text(ov.notes, cx));
        self.ov_note.clear();
        self.ov_pending_cover = None;
        if let Some(parsed) = local_info {
            self.ov_year.update(cx, |i, cx| i.set_text(parsed.year.map_or_else(String::new, |v| v.to_string()), cx));
            self.ov_month.update(cx, |i, cx| i.set_text(parsed.month.map_or_else(String::new, |v| v.to_string()), cx));
            self.ov_day.update(cx, |i, cx| i.set_text(parsed.day.map_or_else(String::new, |v| v.to_string()), cx));
        } else {
            self.ov_year.update(cx, |i, cx| i.clear(cx));
            self.ov_month.update(cx, |i, cx| i.clear(cx));
            self.ov_day.update(cx, |i, cx| i.clear(cx));
        }
        self.confirm_action = None;
        self.confirm_task = None;
        self.edit_open = true;
        cx.notify();
    }

    fn arm_confirm(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.confirm_action = Some(action);
        self.confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.confirm_action == Some(action) {
                    this.confirm_action = None;
                    this.confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn arm_merge_confirm(&mut self, key: (String, String), cx: &mut Context<Self>) {
        self.merge_confirm = Some(key.clone());
        self.merge_confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.merge_confirm.as_ref() == Some(&key) {
                    this.merge_confirm = None;
                    this.merge_confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn pick_cover_image(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose cover image".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let is_local_dir = this.read_with(cx, |this, _| this.folder.is_some()).ok().unwrap_or(false);
            let outcome: Result<(Vec<u8>, &'static str, std::path::PathBuf), String> = cx
                .background_executor()
                .spawn(async move {
                    let (bytes, ext) = crate::local::read_validated_cover(&path)?;
                    Ok((bytes, ext, path))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok((bytes, ext, path)) => {
                        this.ov_cover.update(cx, |i, cx| i.set_text(path.to_string_lossy().into_owned(), cx));
                        if is_local_dir {
                            // Stage validated bytes until Save so Cancel leaves existing cover.* untouched.
                            this.ov_pending_cover = Some((bytes, ext, path));
                            this.ov_note = format!("Validated {ext} cover. Click Save to replace cover.{ext}.");
                        } else {
                            this.ov_pending_cover = None;
                            this.ov_note = format!("Validated {ext} image. Click Save to apply.");
                        }
                    }
                    Err(e) => {
                        this.ov_note = format!("Invalid cover image: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_local_comic_info(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.folder.as_ref().map(|f| f.dir.clone()) else { return };
        let opt_txt = |s: &Entity<TextInput>, cx: &gpui::App| {
            let t = s.read(cx).text.trim().to_string();
            (!t.is_empty()).then_some(t)
        };
        let parse_opt_num = |s: &Entity<TextInput>, label: &str, cx: &gpui::App| -> Result<Option<i64>, String> {
            let raw = s.read(cx).text.trim();
            if raw.is_empty() {
                return Ok(None);
            }
            raw.parse::<i64>()
                .map(Some)
                .map_err(|_| format!("{label} must be a whole number."))
        };
        let (year, month, day) = match (
            parse_opt_num(&self.ov_year, "Year", cx),
            parse_opt_num(&self.ov_month, "Month", cx),
            parse_opt_num(&self.ov_day, "Day", cx),
        ) {
            (Ok(y), Ok(m), Ok(d)) => (y, m, d),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                self.ov_note = e;
                return cx.notify();
            }
        };
        if let Err(e) = crate::local::validate_date(year, month, day) {
            self.ov_note = e;
            return cx.notify();
        }
        let info = crate::local::ComicInfo {
            title: opt_txt(&self.ov_title, cx).or_else(|| Some(self.title())),
            chapter_title: None,
            author: opt_txt(&self.ov_author, cx),
            artist: opt_txt(&self.ov_artist, cx),
            summary: opt_txt(&self.ov_desc, cx),
            genre: opt_txt(&self.ov_genre, cx),
            manga: None,
            status: self.ov_status,
            number: None,
            scanlator: None,
            year,
            month,
            day,
        };
        self.ov_note = match crate::local::write_comic_info(&dir, &info) {
            Ok(p) => format!("Saved {}", p.file_name().unwrap_or_default().to_string_lossy()),
            Err(e) => format!("Couldn't save ComicInfo.xml: {e}"),
        };
        cx.notify();
    }

    fn save_override(&mut self, cx: &mut Context<Self>) {
        let mut ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        if let (Some(dir), Some((bytes, ext, src_path))) =
            (self.folder.as_ref().map(|f| f.dir.clone()), self.ov_pending_cover.take())
        {
            match crate::local::save_custom_cover_bytes(&dir, &bytes, ext, Some(&src_path)) {
                Ok(dest) => {
                    if let Some(f) = &mut self.folder {
                        f.key = local_key(&dir);
                    }
                    let dest_str = dest.to_string_lossy().into_owned();
                    self.ov_cover.update(cx, |i, cx| i.set_text(dest_str, cx));
                }
                Err(e) => {
                    self.ov_pending_cover = Some((bytes, ext, src_path));
                    self.ov_note = format!("Couldn't save local cover: {e}");
                    return cx.notify();
                }
            }
        }
        ov.title = self.ov_title.read(cx).text.trim().to_string();
        ov.author = self.ov_author.read(cx).text.trim().to_string();
        ov.artist = self.ov_artist.read(cx).text.trim().to_string();
        ov.genre = self.ov_genre.read(cx).text.trim().to_string();
        ov.description = self.ov_desc.read(cx).text.trim().to_string();
        ov.cover_path = self.ov_cover.read(cx).text.trim().to_string();
        ov.status = self.ov_status;
        ov.notes = self.ov_notes.read(cx).text.trim().to_string();
        let (src, url) = (self.source.id.clone(), self.url().to_string());
        self.store.update(cx, |s, cx| s.set_override(&src, &url, ov, cx));
        self.cover_rev = self.cover_rev.wrapping_add(1);
        self.edit_open = false;
        self.ov_pending_cover = None;
        self.confirm_action = None;
        self.confirm_task = None;
        cx.notify();
    }

    fn display_title(&self, cx: &App) -> String {
        let raw = self.title();
        self.store.read(cx).display_title(&self.source.id, self.url(), &raw).to_string()
    }

    fn state_key_of(&self, i: usize) -> String {
        let ch = &self.visible[i];
        let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
        crate::store::chapter_state_key_with(&self.source.id, ch, colliding.as_ref()).into_owned()
    }

    fn share_link(&mut self, cx: &mut Context<Self>) {
        let (source, manga, title) = (self.source.clone(), self.manga.clone(), self.display_title(cx));
        let fallback_url = {
            let base = source.base_url.trim_end_matches('/');
            let rel = manga["url"].as_str().unwrap_or_default();
            if rel.starts_with("http") {
                rel.to_owned()
            } else if !base.is_empty() && !rel.is_empty() {
                format!("{base}/{}", rel.trim_start_matches('/'))
            } else {
                title.clone()
            }
        };
        if source.installed && !self.local && source.id != crate::local::SOURCE_ID {
            cx.spawn(async move |this, cx| {
                let link = source
                    .call(cx, "mangaUrl", json!({ "manga": manga }))
                    .await
                    .ok()
                    .and_then(|v| v.as_str().filter(|u| u.starts_with("http")).map(str::to_owned))
                    .unwrap_or(fallback_url);
                let _ = this.update(cx, |this, cx| {
                    cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(link));
                    this.copied_share = true;
                    this.copied_share_gen = this.copied_share_gen.wrapping_add(1);
                    let seq = this.copied_share_gen;
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.copied_share_gen == seq && this.copied_share {
                                this.copied_share = false;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            })
            .detach();
        } else {
            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(fallback_url));
            self.copied_share = true;
            self.copied_share_gen = self.copied_share_gen.wrapping_add(1);
            let seq = self.copied_share_gen;
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.copied_share_gen == seq && this.copied_share {
                        this.copied_share = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn toggle_recs(&mut self, cx: &mut Context<Self>) {
        self.recs_open = !self.recs_open;
        if self.recs_open && self.recs.is_none() && !self.recs_loading {
            let (incognito, hidden) = {
                let store = self.store.read(cx);
                let url = self.manga["url"].as_str().unwrap_or_default();
                let hidden = match store.get(&self.source.id, url) {
                    Some(s) => {
                        store.hides_series(crate::store::Area::Library, s)
                            || s.categories.iter().any(|c| store.prefs().hidden_categories.contains(c))
                    }
                    None => store.hides(crate::store::Area::Library, &self.source.id),
                };
                (store.prefs().incognito, hidden)
            };
            if let Err(msg) = crate::recs::check_privacy(incognito, hidden) {
                self.recs = Some(Err(msg));
                return cx.notify();
            }
            self.recs_loading = true;
            let title = self.display_title(cx);
            cx.spawn(async move |this, cx| {
                let res = cx.background_executor().spawn(async move { crate::recs::fetch_checked(&title, incognito, hidden) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.recs_loading = false;
                    this.recs = Some(res);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// `None` clears both include and exclude filters; `Some(name)` cycles Off → Include (+) → Exclude (−) → Off.
    fn toggle_scanlator(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        match name {
            None => {
                self.hidden.clear();
                self.scan_include.clear();
            }
            Some(name) => {
                let inc = self.scan_include.contains(&name);
                let exc = self.hidden.contains(&name);
                if !inc && !exc {
                    self.scan_include.insert(name);
                } else if inc {
                    self.scan_include.remove(&name);
                    self.hidden.push(name);
                } else {
                    self.hidden.retain(|h| *h != name);
                }
            }
        }
        self.chosen = true;
        if !self.local {
            let skey = crate::store::LibraryOptions::series_key(&self.source.id, self.url());
            let mut inc_sorted: Vec<String> = self.scan_include.iter().cloned().collect();
            inc_sorted.sort();
            self.store.update(cx, |s, cx| {
                s.edit_prefs(cx, |p| {
                    if inc_sorted.is_empty() {
                        p.library_options.series_scan_include.remove(&skey);
                    } else {
                        p.library_options.series_scan_include.insert(skey, inc_sorted);
                    }
                });
            });
        }
        self.save_if_known(cx);
        self.changed(cx);
    }

    fn title(&self) -> String {
        self.manga["title"].as_str().unwrap_or_default().to_string()
    }

    /// Opens the series' page on the source's site in the default browser. The extension builds the link.
    fn open_in_browser(&mut self, cx: &mut Context<Self>) {
        let (source, manga) = (self.source.clone(), self.manga.clone());
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "mangaUrl", json!({ "manga": manga })).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(v) if v.as_str().is_some_and(|u| u.starts_with("http")) => cx.open_url(v.as_str().unwrap_or_default()),
                Ok(_) => {
                    this.status = "The source didn't give a link for this series".into();
                    cx.notify();
                }
                Err(e) => {
                    this.status = e.into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn dl_key(&self, ch: &Value) -> (String, String) {
        let sid = crate::store::effective_chapter_source(&self.source.id, ch).to_owned();
        (sid, crate::downloads::chapter_name(ch))
    }

    fn is_ch_downloaded(&self, ch: &Value) -> bool {
        let key = self.dl_key(ch);
        if self.downloaded.contains(&key) {
            return true;
        }
        let low = (key.0, key.1.to_lowercase());
        self.downloaded.iter().any(|(s, n)| s == &low.0 && n.to_lowercase() == low.1)
    }

    fn scan_downloaded(&self, cx: &App) -> std::collections::HashSet<(String, String)> {
        scan_downloaded_chapters(&self.source, self.registry.read(cx), &self.title(), &self.chapters)
    }

    fn sync_chapters_from_store(&mut self, cx: &App) {
        if self.local {
            return;
        }
        if let Some(s) = self.store.read(cx).get(&self.source.id, self.url()) {
            self.chapters = s.chapters.clone();
            self.groups = scanlator_counts(&self.chapters);
            self.downloaded = self.scan_downloaded(cx);
        }
    }

    fn refresh_downloaded(&mut self, cx: &mut Context<Self>) {
        self.downloaded = self.scan_downloaded(cx);
        self.downloads_gen_seen = self.store.read(cx).downloads_gen();
        self.changed(cx);
    }

    fn on_downloads(&mut self, downloads: Entity<crate::downloads::Downloads>, cx: &mut Context<Self>) {
        let title = self.title();
        let store_dl_gen = self.store.read(cx).downloads_gen();
        let source_ids: std::collections::HashSet<String> = std::iter::once(self.source.id.clone())
            .chain(self.chapters.iter().map(|c| crate::store::effective_chapter_source(&self.source.id, c).to_owned()))
            .collect();
        let (completed_gen, last_completed, touches) = {
            let dl = downloads.read(cx);
            let touches = source_ids.iter().any(|sid| dl.touches_series(sid, &title));
            (dl.completed_gen, dl.last_completed.clone(), touches)
        };
        let mut notify = false;
        if store_dl_gen != self.downloads_gen_seen {
            self.downloads_gen_seen = store_dl_gen;
            self.downloaded = self.scan_downloaded(cx);
            if self.local {
                self.data_gen += 1;
            }
            notify = true;
        }
        if completed_gen != self.dl_completed_gen {
            self.dl_completed_gen = completed_gen;
            if let Some((sid, t, ch_name)) = last_completed
                && t == title
                && source_ids.contains(&sid)
            {
                self.downloaded.insert((sid, ch_name));
                if self.local {
                    self.data_gen += 1;
                }
                notify = true;
            }
        }
        if touches || self.had_active_downloads {
            self.had_active_downloads = touches;
            notify = true;
        }
        if notify {
            cx.notify();
        }
    }

    /// Something the chapter rows are built from changed.
    fn compute_series_sig(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        let store = self.store.read(cx);
        let url = self.url();
        if let Some(s) = store.get(&self.source.id, url) {
            Arc::as_ptr(&s.chapters).hash(&mut h);
            s.chapters.len().hash(&mut h);
            s.marks.hash(&mut h);
            s.bookmarks.hash(&mut h);
            s.chapter_progress.hash(&mut h);
            s.categories.hash(&mut h);
            for t in &s.tracks {
                (t.tracker, t.media_id, t.last_read.to_bits(), t.status).hash(&mut h);
            }
            s.hidden_scanlators.hash(&mut h);
            s.scanlators_chosen.hash(&mut h);
            s.auto_download.hash(&mut h);
            s.independent_chapters.hash(&mut h);
            s.progress.as_ref().map(|p| (&p.chapter_url, p.page, p.at)).hash(&mut h);
        }
        store.overrides_gen().hash(&mut h);
        store.downloads_gen().hash(&mut h);
        if let Some(ov) = store.override_for(&self.source.id, url) {
            (&ov.title, &ov.author, &ov.artist, &ov.description, &ov.genre, ov.status, &ov.cover_path, &ov.notes).hash(&mut h);
        }
        let p = store.prefs();
        let skey = crate::store::LibraryOptions::series_key(&self.source.id, url);
        p.chapters_oldest_first.hash(&mut h);
        p.library_options.chapter_sort.hash(&mut h);
        p.library_options.series_chapter_sorts.get(&skey).hash(&mut h);
        p.library_options.series_scan_include.get(&skey).hash(&mut h);
        p.chapter_numbers.hash(&mut h);
        p.relative_timestamps.hash(&mut h);
        p.date_format.hash(&mut h);
        p.scanlator_display.hash(&mut h);
        p.adaptive_accent.hash(&mut h);
        p.hide_cover_hero.hash(&mut h);
        p.preserve_position_on_read.hash(&mut h);
        h.finish()
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.data_gen += 1;
        cx.notify();
    }

    fn job(&self, i: usize, cx: &App) -> crate::downloads::Job {
        let ch = self.visible[i].clone();
        let src = self.registry.read(cx).source_for_chapter(&self.source, &ch);
        crate::downloads::Job { source: src, title: self.title(), manga: self.manga.clone(), chapter: ch }
    }

    fn is_downloaded(&self, i: usize) -> bool {
        self.is_ch_downloaded(&self.visible[i])
    }

    fn download(&mut self, rows: Vec<usize>, cx: &mut Context<Self>) {
        let jobs: Vec<_> = rows
            .into_iter()
            .map(|i| self.job(i, cx))
            .filter(|j| j.source.installed)
            .collect();
        if !jobs.is_empty() {
            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
        }
        self.row_menu = None;
        cx.notify();
    }

    fn submit_download_range(&mut self, cx: &mut Context<Self>) {
        let expr = self.dl_range_expr.read(cx).text.clone();
        let ranges = match parse_chapter_ranges(&expr) {
            Ok(r) if !r.is_empty() => r,
            Ok(_) => {
                self.dl_range_err = "Enter a range like 1-10, 15, 20-.".into();
                return cx.notify();
            }
            Err(e) => {
                self.dl_range_err = e;
                return cx.notify();
            }
        };
        let states = &crate::downloads::get(cx).read(cx).states;
        let len = self.visible.len();
        let rows: Vec<usize> = (0..len)
            .filter(|&i| {
                let ch = &self.visible[i];
                let sid = crate::store::effective_chapter_source(&self.source.id, ch);
                let url = ch["url"].as_str().unwrap_or_default();
                if dl_has(states, sid, url) || self.is_downloaded(i) {
                    return false;
                }
                let num = crate::chapter_num::chapter_number(&self.visible[i]).unwrap_or((len - i) as f64);
                ranges.iter().any(|&(lo, hi)| num >= lo && num <= hi)
            })
            .rev()
            .collect();
        self.dl_range_err.clear();
        self.dl_menu = false;
        if !rows.is_empty() {
            self.download(rows, cx);
        } else {
            cx.notify();
        }
    }

    fn mark(&mut self, urls: &[String], read: bool, cx: &mut Context<Self>) {
        let (duplicates, del_manual) = {
            let p = self.store.read(cx).prefs();
            (p.mark_duplicates_read, p.auto_delete_on_manual_mark)
        };
        // Store::update owns track_on_mark_read pushing via track::advance + Store::push_track (token refresh + error surfacing).
        self.edit(cx, |s| s.mark_chapters(urls, read, duplicates));
        if read && del_manual {
            let src_id = self.source.id.clone();
            let manga_url = self.url().to_string();
            let title = self.title();
            let colliding = crate::store::colliding_chapter_urls(&src_id, &self.chapters);
            let jobs: Vec<_> = self
                .visible
                .iter()
                .filter(|c| {
                    let k = crate::store::chapter_state_key_with(&src_id, c, colliding.as_ref());
                    urls.iter().any(|u| u == k.as_ref())
                })
                .filter(|c| {
                    self.store.read(cx).auto_delete_allowed(&src_id, &manga_url, c, true)
                })
                .map(|c| (self.registry.read(cx).source_for_chapter(&self.source, c), c.clone()))
                .collect();
            if !jobs.is_empty() {
                let store = self.store.clone();
                cx.spawn(async move |_, cx| {
                    cx.background_executor().spawn(async move {
                        for (src, ch) in jobs {
                            crate::downloads::delete(&src, &title, &ch);
                        }
                    }).await;
                    store.update(cx, |s, cx| {
                        s.bump_downloads_gen();
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Changes the saved record, creating it if needed.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::store::Series)) {
        self.save(cx, f);
        self.row_menu = None;
        crate::sync::run(self.store.clone(), cx);
        cx.notify();
    }

    fn open_tracking(&mut self, cx: &mut Context<Self>) {
        let key = (self.source.id.clone(), self.url().to_string());
        let (store, cache, title) = (self.store.clone(), self.cache.clone(), self.display_title(cx));
        let view = cx.new(|cx| crate::tracking::Tracking::new(store, cache, key, title, cx));
        self._subs.push(cx.subscribe(&view, |this, _, _: &crate::tracking::Close, cx| {
            this.tracking = None;
            let (src, url) = (this.source.id.clone(), this.url().to_string());
            this.store.update(cx, |s, cx| {
                s.sync_tracks_from_remote(&src, &url, cx);
                let synced = s.sync_tracks_to_local(&src, &url, cx);
                if synced > 0 {
                    cx.notify();
                }
            });
            this.changed(cx);
        }));
        self.tracking = Some(view);
        cx.notify();
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.zoom.is_some() {
            self.close_cover(cx);
            return true;
        }
        if self.edit_open {
            self.edit_open = false;
            self.ov_pending_cover = None;
            self.confirm_action = None;
            self.confirm_task = None;
            cx.notify();
            return true;
        }
        if self.merge_open {
            self.merge_open = false;
            self.merge_confirm = None;
            self.merge_confirm_task = None;
            cx.notify();
            return true;
        }
        if self.recs_open {
            self.recs_open = false;
            cx.notify();
            return true;
        }
        if self.cat_menu {
            self.cat_menu = false;
            self.cat_prev = None;
            cx.notify();
            return true;
        }
        if self.tracking.take().is_some() {
            cx.notify();
            return true;
        }
        if self.hero_more_open {
            self.hero_more_open = false;
            cx.notify();
            return true;
        }
        if self.ch_sort_menu {
            self.ch_sort_menu = false;
            cx.notify();
            return true;
        }
        if self.dl_menu {
            self.dl_menu = false;
            self.dl_range_err.clear();
            if self.confirm_action == Some("dl-delete-read") {
                self.confirm_action = None;
                self.confirm_task = None;
            }
            cx.notify();
            return true;
        }
        if self.menu {
            self.menu = false;
            cx.notify();
            return true;
        }
        if self.row_menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.select_mode {
            self.clear_chapter_selection(cx);
            return true;
        }
        false
    }

    fn url_of(&self, i: usize) -> String {
        self.visible[i]["url"].as_str().unwrap_or_default().to_string()
    }

    fn close_popovers(&mut self) {
        self.cat_menu = false;
        self.cat_prev = None;
        self.menu = false;
        self.dl_menu = false;
        self.dl_range_err.clear();
        if self.confirm_action == Some("dl-delete-read") {
            self.confirm_action = None;
            self.confirm_task = None;
        }
        self.hero_more_open = false;
        self.ch_sort_menu = false;
        self.row_menu = None;
    }

    fn open_cats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.cat_menu = true;
        self.cat_prev = window.focused(cx);
        self.cat_typed.update(cx, |t, cx| t.clear(cx));
        self.cat_scroll.set_offset(Point::default());
        window.focus(&self.cat_focus, cx);
        cx.notify();
    }

    fn close_cats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cat_menu {
            return;
        }
        self.cat_menu = false;
        match self.cat_prev.take() {
            Some(prev) => window.focus(&prev, cx),
            None => window.blur(cx),
        }
        cx.notify();
    }

    fn on_cat_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let erase = k.key == "backspace" && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt);
        if erase || self.cat_typed.read(cx).is_composing() {
            self.cat_typed.update(cx, |t, cx| t.on_key(ev, window, cx));
        } else if k.key == "escape" {
            self.close_cats(window, cx);
            cx.stop_propagation();
        }
    }

    /// Scrolls to the category being typed
    fn on_cat_typed(&mut self, typed: Entity<TextInput>, cx: &mut Context<Self>) {
        let needle = typed.read(cx).text.to_lowercase();
        self.cat_forget = None;
        cx.notify();
        if needle.is_empty() {
            return;
        }
        if let Some(i) = self.store.read(cx).categories().iter().position(|c| c.name.to_lowercase().starts_with(&needle)) {
            self.cat_scroll.scroll_to_top_of_item(i);
        }
        self.cat_forget = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            typed.update(cx, |t, cx| {
                if !t.is_composing() {
                    t.clear(cx);
                }
            });
        }));
    }

    /// An icon per tracker, opening the linked entry, or else a search for the title
    fn tracker_links(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tracks = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.tracks.clone()).unwrap_or_default();
        let title = self.display_title(cx);
        div().w_full().flex().justify_center().gap(u(18.)).children(crate::track::TRACKERS.map(|tracker| {
            // Synced entries can come from elsewhere, so only web addresses are opened
            let entry = tracks
                .iter()
                .find(|t| t.tracker == tracker && (t.url.starts_with("https://") || t.url.starts_with("http://")))
                .map(|t| t.url.clone());
            let linked = entry.is_some();
            let url = entry.unwrap_or_else(|| crate::track::search_url(tracker, &title));
            let tip = format!("{} {}", if linked { "Open on" } else { "Search" }, crate::track::name(tracker));
            let (plain, colour) = crate::track::icons(tracker);
            let fill = self.link_fills.get(&tracker).copied();
            let layer = div().absolute().top_0().left_0().size_full();
            let colour = match fill {
                None => layer.into_any_element(),
                Some(f) if f.since.elapsed() >= FILL => layer.when(f.over, |d| d.child(ink(colour, 1.))).into_any_element(),
                Some(f) => layer
                    .with_animation(("tracker-fill", tracker as usize * 100_000 + f.moves), gpui::Animation::new(FILL).with_easing(gpui::ease_in_out), move |d, t| d.child(ink(colour, f.from + (f.target() - f.from) * t)))
                    .into_any_element(),
            };
            let r_tr = crate::design::resolved();
            div()
                .id(("tracker-link", tracker as usize))
                .relative()
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    let last = this.link_fills.get(&tracker).copied();
                    let next = Fill { over: *over, moves: last.map_or(0, |f| f.moves + 1), from: last.map_or(0., |f| f.now()), since: std::time::Instant::now() };
                    this.link_fills.insert(tracker, next);
                    cx.notify();
                }))
                .flex_none()
                .size(u(28.))
                .rounded(u(r_tr.radii.ctrl))
                .bg(rgb(theme::surface()))
                .when(r_tr.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(crate::ui::control_border_color(&r_tr))
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(if plain.ends_with(".svg") {
                    gpui::svg().path(plain).size(u(22.)).text_color(rgb(theme::body())).into_any_element()
                } else {
                    img(plain).size(u(28.)).rounded(u(r_tr.radii.ctrl)).into_any_element()
                })
                .child(colour)
                .when(linked, |d| d.child(div().absolute().bottom(u(-3.)).right(u(-3.)).size(u(10.)).rounded(u(r_tr.radii.pill)).border_2().border_color(rgb(theme::panel_bg())).bg(rgb(self.accent_color(cx)))))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                .on_click(move |_, _, cx| cx.open_url(&url))
        }))
    }

    fn categories_button(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let all = self.store.read(cx).categories();
        let mine = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.categories.clone()).unwrap_or_default();
        let names: Vec<String> = all.iter().filter(|c| mine.contains(&c.id)).map(|c| c.name.clone()).collect();
        let label = match names.len() {
            0 => "No category".to_string(),
            1 => names[0].clone(),
            n => format!("{} + {}", names[0], n - 1),
        };
        let r_cat = crate::design::resolved();
        let button = pill("categories", label, false)
            .when(r_cat.allows_colored_outer_ring, |d| {
                d.border_color(theme::with_alpha(
                    self.accent_color(cx),
                    (r_cat.max_accent_border_alpha * 255.).round() as u8,
                ))
            })
            .h(u(34.))
            .px(u(10.))
            .text_size(u(12.))
            .min_w_0()
            .max_w(u(170.))
            .truncate()
            .on_click(cx.listener(|this, _, window, cx| {
            let just_closed = this.cat_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
            if !this.cat_menu && !just_closed {
                this.open_cats(window, cx);
            } else {
                this.close_cats(window, cx);
            }
        }));
        let rows = all.into_iter().map(|c| {
            let on = mine.contains(&c.id);
            let id = c.id;
            div()
                .id(("category", id as usize))
                .px(u(12.))
                .py(u(8.))
                .flex()
                .items_center()
                .gap(u(10.))
                .rounded(u(r_cat.radii.btn))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(crate::ui::checkbox(on, crate::ui::ControlState::Normal))
                .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).child(c.name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |s| {
                        if let Some(i) = s.categories.iter().position(|o| *o == id) {
                            s.categories.remove(i);
                        } else {
                            s.categories.push(id);
                        }
                    })
                }))
        });
        let empty = self.store.read(cx).categories().is_empty();
        let bar = scrollbar("manga-cats", self.cat_scroll.clone());
        let typed = self.cat_typed.read(cx);
        let preview = typed
            .is_composing()
            .then(|| typed.composed().px(u(10.)).py(u(6.)).border_b_1().border_color(rgb(theme::rule())).text_size(u(12.5)).text_color(rgb(theme::text())));
        let r_cm = crate::design::resolved();
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("categories-menu")
                .track_focus(&self.cat_focus)
                .on_key_down(cx.listener(Self::on_cat_key))
                .occlude()
                .w(u(240.))
                .rounded(u(r_cm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg(),
            &r_cm,
        )
            .child(div().absolute().top_0().left(u(10.)).right_0().h(u(28.)).child(ime_hook(self.cat_typed.clone())))
            .children(preview)
            .child(
                div()
                    .id("categories-scroll")
                    .track_scroll(&self.cat_scroll)
                    .max_h(u(360.))
                    .overflow_y_scroll()
                    .p(u(5.))
                    .children(rows)
                    .when(empty, |d| d.child(div().p(u(10.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("No categories yet. Add them in Settings."))),
            )
            .child(bar)
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.cat_closed = Some(std::time::Instant::now());
                this.close_cats(window, cx);
            }));
        div()
            .relative()
            .flex_none()
            .max_w_full()
            .child(button)
            .when(self.cat_menu, |d| d.child(below_button_left(panel, 38., 2)))
            .into_any_element()
    }

    /// Chapters that aren't on disk or in the queue, oldest first so they finish in reading order
    fn download_rows(&self, kind: DownloadSet, cx: &App) -> Vec<usize> {
        let states = &crate::downloads::get(cx).read(cx).states;
        let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
        kind.select(self.visible.len(), |i| {
            let ch = &self.visible[i];
            let sid = crate::store::effective_chapter_source(&self.source.id, ch);
            let url = ch["url"].as_str().unwrap_or_default();
            let key = crate::store::chapter_state_key_with(&self.source.id, ch, colliding.as_ref());
            (!dl_has(states, sid, url) && !self.is_downloaded(i)).then(|| (self.read[i], self.bookmarks.contains(key.as_ref())))
        })
    }

    fn download_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let accent = self.accent_text_color(cx);
        let r_dm = crate::design::resolved();
        let button = div()
            .id("download-chapters")
            .h(u(36.))
            .px(u(11.))
            .gap(u(5.))
            .rounded(u(crate::ui::button_radius(&r_dm, 36.)))
            .bg(rgb(theme::surface()))
            .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_dm))
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(gpui::svg().path("icons/download.svg").size(u(13.)).text_color(rgb(accent)))
            .child(div().text_size(u(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child("DL"))
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Download chapters & auto-download rules".into())).into())
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.dl_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                let next = !this.dl_menu && !just_closed;
                this.close_popovers();
                this.dl_menu = next;
                cx.notify();
            }));
        let panel = self.dl_menu.then(|| {
            let available = self.download_rows(DownloadSet::All, cx);
            let all = available.len();
            let unread = available.iter().filter(|&&i| !self.read[i]).count();
            let bookmarked = available.iter().filter(|&&i| {
                self.bookmarks.contains(&self.state_key_of(i))
            }).count();
            let dl_read: Vec<usize> = (0..self.visible.len())
                .filter(|&i| self.read.get(i).copied().unwrap_or(false) && self.is_downloaded(i))
                .collect();
            let dl_row = |id: &'static str, label: &'static str, count: usize, kind: DownloadSet| {
                div()
                    .id(id)
                    .px(u(12.))
                    .py(u(7.))
                    .flex()
                    .justify_between()
                    .gap(u(12.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(label)
                    .child(mono(div()).text_color(rgb(theme::faint())).child(count.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dl_menu = false;
                        let rows = this.download_rows(kind, cx);
                        this.download(rows, cx)
                    }))
                    .into_any_element()
            };
            let mut choices: Vec<AnyElement> = vec![];
            if unread > 0 {
                for (id, label, limit) in [
                    ("dl-next-1", "Next 1", 1), ("dl-next-5", "Next 5", 5),
                    ("dl-next-10", "Next 10", 10), ("dl-next-25", "Next 25", 25),
                ] {
                    choices.push(dl_row(id, label, unread.min(limit), DownloadSet::Next(limit)));
                }
                choices.push(dl_row("download-unread", "Unread", unread, DownloadSet::Unread));
            }
            if bookmarked > 0 {
                choices.push(dl_row("download-bookmarked", "Bookmarked", bookmarked, DownloadSet::Bookmarked));
            }
            if all > 0 {
                choices.push(dl_row("download-all", "Download all", all, DownloadSet::All));
            }
            if all > 0 {
                let expr_in = self.dl_range_expr.clone();
                let range_err = self.dl_range_err.clone();
                choices.push(
                    div()
                        .mt(u(4.))
                        .pt(u(8.))
                        .border_t_1()
                        .border_color(rgb(theme::rule()))
                        .px(u(6.))
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("RANGE (E.G. 1-10, 15, 20-)"))
                        .child(expr_in)
                        .when(!range_err.is_empty(), |d| {
                            d.child(div().text_size(u(11.)).text_color(rgb(theme::danger_text())).child(range_err))
                        })
                        .child(
                            crate::ui::action_button_compact("dl-range-go", "Download range", crate::ui::ButtonTone::Primary)
                                .w_full()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_download_range(cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
            if !dl_read.is_empty() {
                let n = dl_read.len();
                let armed = self.confirm_action == Some("dl-delete-read");
                let danger_fill = theme::danger();
                let danger_fg = theme::on(danger_fill);
                choices.push(
                    div()
                        .id("dl-delete-read")
                        .mt(u(4.))
                        .pt(u(8.))
                        .border_t_1()
                        .border_color(rgb(theme::rule()))
                        .px(u(12.))
                        .py(u(7.))
                        .flex()
                        .justify_between()
                        .gap(u(12.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .text_size(u(13.))
                        .when(armed, |d| {
                            d.bg(rgb(danger_fill))
                                .text_color(rgb(danger_fg))
                                .hover(move |s| s.bg(rgb(crate::ui::hover_solid(danger_fill, danger_fg))))
                        })
                        .when(!armed, |d| {
                            d.text_color(rgb(theme::danger_text()))
                                .hover(|s| s.bg(theme::wash_rgba(theme::danger())))
                        })
                        .cursor_pointer()
                        .child(if armed { "Confirm delete read?" } else { "Delete read" })
                        .child(mono(div()).text_color(rgb(if armed { danger_fg } else { theme::faint() })).child(n.to_string()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_action != Some("dl-delete-read") {
                                this.arm_confirm("dl-delete-read", cx);
                                return;
                            }
                            this.confirm_action = None;
                            this.confirm_task = None;
                            this.dl_menu = false;
                            let jobs: Vec<_> = dl_read.iter().map(|&i| this.job(i, cx)).collect();
                            cx.spawn(async move |this, cx| {
                                let (tx, rx) = futures::channel::oneshot::channel();
                                crate::store::spawn_bg("dl-delete", move || {
                                    for job in jobs {
                                        crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                    }
                                    let _ = tx.send(());
                                });
                                let _ = rx.await;
                                let _ = this.update(cx, |this, cx| {
                                    crate::downloads::bump_disk_gen();
                                    this.store.update(cx, |_, cx| cx.notify());
                                    this.refresh_downloaded(cx);
                                });
                            }).detach();
                        }))
                        .into_any_element(),
                );
            }
            let nothing = choices.is_empty();
            let auto_state = {
                let store = self.store.read(cx);
                store.get(&self.source.id, self.url()).filter(|s| s.in_library).map(|s| {
                    (s.auto_download, store.prefs().auto_downloads(&s.categories))
                })
            };
            let auto_section = auto_state.map(|(own, follows)| {
                let r_auto = crate::design::resolved();
                let options = [
                    ("auto-follow", "Follow Settings", None),
                    ("auto-always", "Always download", Some(true)),
                    ("auto-never", "Never download", Some(false)),
                ]
                .map(|(id, label, value)| {
                    let on = own == value;
                    div()
                        .id(id)
                        .px(u(12.))
                        .py(u(7.))
                        .flex()
                        .justify_between()
                        .gap(u(12.))
                        .rounded(u(r_auto.radii.btn))
                        .text_size(u(13.))
                        .cursor_pointer()
                        .when(on, |d| d.bg(theme::wash_rgba(theme::accent())).text_color(rgb(theme::accent_text())))
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(label)
                        .when(value.is_none(), |d| {
                            d.child(mono(div()).text_color(rgb(theme::faint())).child(if follows { "on" } else { "off" }))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let (source, url) = (this.source.id.clone(), this.url().to_string());
                            this.store.update(cx, |s, cx| s.set_auto_download(&source, &url, value, cx));
                            cx.notify();
                        }))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(div().h(px(1.)).my(u(5.)).bg(rgb(theme::rule())))
                    .child(div().px(u(12.)).pt(u(3.)).pb(u(2.)).text_size(u(11.5)).text_color(rgb(theme::muted())).child("When a new chapter comes out"))
                    .children(options)
            });
            let r_dc = crate::design::resolved();
            let panel = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("download-choices")
                    .occlude()
                    .w(u(240.))
                    .p(u(5.))
                    .rounded(u(r_dc.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_dc,
            )
                .children(choices)
                .when(nothing, |d| d.child(div().px(u(12.)).py(u(7.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("Nothing left to download")))
                .children(auto_section)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.dl_menu = false;
                    this.dl_range_err.clear();
                    if this.confirm_action == Some("dl-delete-read") {
                        this.confirm_action = None;
                        this.confirm_task = None;
                    }
                    this.dl_closed = Some(std::time::Instant::now());
                    cx.notify();
                }));
            below_button(panel, 40., 1)
        });
        div().flex_none().relative().child(button).children(panel).into_any_element()
    }

    fn download_badge(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::downloads::State;
        let ch = &self.visible[i];
        let sid = crate::store::effective_chapter_source(&self.source.id, ch);
        let state = crate::downloads::get(cx).read(cx).state(sid, &self.url_of(i)).cloned();
        match state {
            Some(State::Running(done, total)) => {
                let lbl = if total > 0 {
                    let pct = ((done as f32 / total as f32) * 100.).round().clamp(0., 100.) as u32;
                    format!("{pct}%")
                } else {
                    format!("{done}")
                };
                let tip = format!("{done}/{total} pages");
                Some(
                    div()
                        .id(("dl-run", i))
                        .flex_none()
                        .child(crate::ui::status_pill(lbl, crate::ui::StatusTone::Accent))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                        .into_any_element(),
                )
            }
            Some(State::Queued) => Some(crate::ui::status_pill("Queued", crate::ui::StatusTone::Neutral).into_any_element()),
            Some(State::Failed(err)) => {
                let msg = if err.trim().is_empty() { "Download failed".to_string() } else { err };
                Some(
                    div()
                        .id(("dl-retry", i))
                        .flex_none()
                        .cursor_pointer()
                        .child(crate::ui::status_pill("Retry", crate::ui::StatusTone::Danger))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(msg.clone().into())).into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.download(vec![i], cx);
                        }))
                        .into_any_element(),
                )
            }
            None if self.is_downloaded(i) => Some(crate::ui::status_pill("✓ Saved", crate::ui::StatusTone::Ok).into_any_element()),
            None => None,
        }
    }

    fn accent_color(&self, cx: &App) -> u32 {
        if self.store.read(cx).prefs().adaptive_accent
            && let Some((_, c)) = self.adaptive_tint
        {
            return c;
        }
        theme::accent()
    }

    fn accent_text_color(&self, cx: &App) -> u32 {
        if self.store.read(cx).prefs().adaptive_accent
            && let Some((_, c)) = self.adaptive_tint
        {
            return theme::accent_text_on_surfaces(c);
        }
        theme::accent_text()
    }

    fn toggle_chapter_selected(&mut self, r: usize, shift: bool, cx: &mut Context<Self>) {
        let Some(&i) = self.rows.get(r) else { return };
        let key = self.state_key_of(i);
        if shift && let Some(prev) = self.last_selected_row {
            let (lo, hi) = (prev.min(r), prev.max(r));
            for k in lo..=hi {
                if let Some(&idx) = self.rows.get(k) {
                    self.selected_urls.insert(self.state_key_of(idx));
                }
            }
        } else if !self.selected_urls.remove(&key) {
            self.selected_urls.insert(key);
        }
        self.last_selected_row = Some(r);
        cx.notify();
    }

    fn selected_indices(&self) -> Vec<usize> {
        (0..self.visible.len())
            .filter(|&i| self.selected_urls.contains(&self.state_key_of(i)))
            .collect()
    }

    fn clear_chapter_selection(&mut self, cx: &mut Context<Self>) {
        self.select_mode = false;
        self.selected_urls.clear();
        self.last_selected_row = None;
        if self.confirm_action == Some("ch-sel-del") {
            self.confirm_action = None;
            self.confirm_task = None;
        }
        cx.notify();
    }

    fn chapter_bulk_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.select_mode {
            return None;
        }
        let n = self.selected_urls.len();
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let dock = crate::ui::bulk_dock("chapter-bulk-bar")
                .when(!top_strip, |d| {
                    d.absolute()
                        .bottom(u(14.))
                        .left(u(14.))
                        .right(u(14.))
                })
                .gap(u(6.))
                .child(mono(div()).px(u(4.)).text_size(u(11.)).text_color(rgb(theme::accent_text())).child(format!("{n} selected")))
                .child(crate::ui::action_button_compact("ch-sel-all", "All", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    for &i in &this.rows {
                        this.selected_urls.insert(this.state_key_of(i));
                    }
                    cx.notify();
                })))
                .when(n > 0, |d| {
                    d.child(crate::ui::action_button_compact("ch-sel-read", "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        this.mark(&urls, true, cx);
                        this.clear_chapter_selection(cx);
                    })))
                    .child(crate::ui::action_button_compact("ch-sel-unread", "Unread", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        this.mark(&urls, false, cx);
                        this.clear_chapter_selection(cx);
                    })))
                    .child(crate::ui::action_button_compact("ch-sel-bm", "Bookmark", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        this.edit(cx, |s| {
                            for u in &urls {
                                s.toggle_bookmark(u);
                            }
                        });
                        this.clear_chapter_selection(cx);
                    })))
                    .when(self.source.installed && !self.local, |d| {
                        d.child(crate::ui::action_button_compact("ch-sel-dl", "Download", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                            let rows = this.selected_indices();
                            this.download(rows, cx);
                            this.clear_chapter_selection(cx);
                        })))
                    })
                    .child(crate::ui::confirm_button_compact("ch-sel-del", "Delete dl", "Confirm?", self.confirm_action == Some("ch-sel-del")).on_click(cx.listener(|this, _, _, cx| {
                        if this.confirm_action != Some("ch-sel-del") {
                            this.arm_confirm("ch-sel-del", cx);
                            return;
                        }
                        this.confirm_action = None;
                        this.confirm_task = None;
                        let jobs: Vec<_> = this.selected_indices().into_iter().filter(|&i| this.is_downloaded(i)).map(|i| this.job(i, cx)).collect();
                        this.clear_chapter_selection(cx);
                        if jobs.is_empty() {
                            return;
                        }
                        cx.spawn(async move |this, cx| {
                            let (tx, rx) = futures::channel::oneshot::channel();
                            crate::store::spawn_bg("dl-delete", move || {
                                for job in jobs {
                                    crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                }
                                let _ = tx.send(());
                            });
                            let _ = rx.await;
                            let _ = this.update(cx, |this, cx| {
                                crate::downloads::bump_disk_gen();
                                this.store.update(cx, |_, cx| cx.notify());
                                this.refresh_downloaded(cx);
                            });
                        }).detach();
                    })))
                })
                .child(crate::ui::action_button_compact("ch-sel-done", "Done", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.clear_chapter_selection(cx))));
        Some(dock.into_any_element())
    }

    fn row_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (i, at) = self.row_menu?;
        let read = self.read.get(i).copied().unwrap_or(false);
        let bookmarked = self.bookmarks.contains(&self.state_key_of(i));
        let older = self.visible.len().saturating_sub(i + 1);
        let r_menu = crate::design::resolved();
        let item_h = crate::ui::context_item_height(&r_menu);
        let item = |id: &'static str, label: String| {
            div()
                .id(id)
                .h(u(item_h))
                .px(u(10.))
                .rounded(u(r_menu.radii.btn))
                .flex()
                .items_center()
                .text_size(u(12.5))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(label)
        };
        let menu = crate::ui::context_menu_shell("chapter-actions")
            .w(u(230.))
            .child(item("mark", if read { "Mark as unread".into() } else { "Mark as read".into() }).on_click(cx.listener(move |this, _, _, cx| {
                let key = this.state_key_of(i);
                this.mark(&[key], !read, cx);
            })))
            .when(older > 0, |d| {
                d.child(item("mark-older", format!("Mark the {older} before it as read")).on_click(cx.listener(move |this, _, _, cx| {
                    let keys: Vec<String> = (i + 1..this.visible.len()).map(|j| this.state_key_of(j)).collect();
                    this.mark(&keys, true, cx);
                })))
            })
            .child(item("bookmark", if bookmarked { "Remove bookmark".into() } else { "Bookmark".into() }).on_click(cx.listener(move |this, _, _, cx| {
                let key = this.state_key_of(i);
                this.edit(cx, |s| s.toggle_bookmark(&key));
            })))
            .map(|d| {
                let url = self.url_of(i);
                let sid = crate::store::effective_chapter_source(&self.source.id, &self.visible[i]).to_owned();
                if crate::downloads::get(cx).read(cx).has_job(&sid, &url) {
                    d.child(item("cancel-download", "Cancel download".into()).on_click(cx.listener(move |this, _, _, cx| {
                        let url = this.url_of(i);
                        let sid = crate::store::effective_chapter_source(&this.source.id, &this.visible[i]).to_owned();
                        crate::downloads::get(cx).update(cx, |d, cx| d.cancel_key(&sid, &url, cx));
                        this.row_menu = None;
                    })))
                } else if self.is_downloaded(i) {
                    d.child(item("delete-download", "Delete download".into()).on_click(cx.listener(move |this, _, _, cx| {
                        let job = this.job(i, cx);
                        this.row_menu = None;
                        cx.spawn(async move |this, cx| {
                            let (tx, rx) = futures::channel::oneshot::channel();
                            crate::store::spawn_bg("dl-delete", move || {
                                crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                let _ = tx.send(());
                            });
                            let _ = rx.await;
                            let _ = this.update(cx, |this, cx| {
                                crate::downloads::bump_disk_gen();
                                this.store.update(cx, |_, cx| cx.notify());
                                this.refresh_downloaded(cx);
                            });
                        }).detach();
                    })))
                } else if self.registry.read(cx).source_for_chapter(&self.source, &self.visible[i]).installed {
                    d.child(item("download", "Download".into()).on_click(cx.listener(move |this, _, _, cx| this.download(vec![i], cx))))
                } else {
                    d
                }
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.row_menu = None;
                cx.notify();
            }));
        Some(gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2).into_any_element())
    }

    fn read(&mut self, index: usize, page: usize, cx: &mut Context<Self>) {
        let page = if page > 0 {
            page
        } else {
            let preserve = self.store.read(cx).prefs().preserve_position_on_read;
            match self.visible.get(index) {
                Some(ch) => self.store.read(cx).get(&self.source.id, self.url()).map_or(0, |s| {
                    let k = s.chapter_key_for_list(&self.chapters, ch);
                    s.resume_page_with(k.as_ref(), preserve)
                }),
                None => 0,
            }
        };
        cx.emit(MangaEvent::Read { chapters: self.visible.clone(), index, page });
    }

    fn url(&self) -> &str {
        self.manga["url"].as_str().unwrap_or_default()
    }

    fn text(&self, key: &str) -> Option<SharedString> {
        self.manga[key].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string().into())
    }

    fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.items.get(ix).copied() {
            Some(Item::Hero) => self.hero(cx),
            Some(Item::Bar) => self.bar(cx),
            Some(Item::Header) => div()
                .w_full()
                .px(u(PAD))
                .pt(u(14.))
                .child(
                    mono(div())
                        .w_full()
                        .text_size(u(11.))
                        .text_color(rgb(theme::faint()))
                        .flex()
                        .py_2()
                        .px(u(4.))
                        .gap_3()
                        .border_b_1()
                        .border_color(rgb(theme::line()))
                        .child(div().flex_1().child("CHAPTER"))
                        .child(div().w(u(DATE_W)).child("DATE"))
                        .child(div().w(u(24.))),
                )
                .into_any_element(),
            Some(Item::Row(r)) => {
                let i = self.rows[r];
                let ch = &self.visible[i];
                let ch_url = self.url_of(i);
                let number = self.store.read(cx).prefs().chapter_numbers.then(|| crate::chapter_num::chapter_number(ch)).flatten();
                let name: SharedString = number.map(|n| format!("Ch. {n}"))
                    .unwrap_or_else(|| ch["name"].as_str().unwrap_or("Chapter").to_string()).into();
                let (rel_ts, date_fmt) = {
                    let p = self.store.read(cx).prefs();
                    (p.relative_timestamps, p.date_format.clone())
                };
                let date = ch["dateUpload"]
                    .as_i64()
                    .filter(|ms| *ms > 0)
                    .map(|ms| format_date(ms, rel_ts, &date_fmt))
                    .unwrap_or_default();
                let raw_group = ch["scanlator"].as_str().unwrap_or("");
                let base_group = match self.store.read(cx).prefs().scanlator_display.as_str() {
                    "compact" => String::new(),
                    "title" => raw_group.split_once("] ").map_or(raw_group, |(_, rest)| rest).to_string(),
                    _ => raw_group.to_string(),
                };
                let group = match ch["_sourceName"].as_str() {
                    Some(src) if !src.is_empty() && base_group.is_empty() => src.to_string(),
                    Some(src) if !src.is_empty() => format!("{src} · {base_group}"),
                    _ => base_group,
                };
                let read = self.read.get(i).copied().unwrap_or(false);
                let partial = self.partial.get(i).copied().flatten().filter(|p| !read && p.partial());
                let ch_key = self.state_key_of(i);
                let bookmarked = self.bookmarks.contains(&ch_key);
                let is_current = self
                    .store
                    .read(cx)
                    .get(&self.source.id, self.url())
                    .and_then(|s| s.progress.as_ref())
                    .is_some_and(|p| p.chapter_url == ch_key);
                let ch_sid = crate::store::effective_chapter_source(&self.source.id, ch);
                let can_dl = self.registry.read(cx).source_for_chapter(&self.source, ch).installed && !self.local && !self.is_downloaded(i) && !crate::downloads::get(cx).read(cx).has_job(ch_sid, &ch_url);
                let open = self.row_menu.is_some_and(|(m, _)| m == i);
                let selecting = self.select_mode;
                let picked = selecting && self.selected_urls.contains(&ch_key);
                let accent = self.accent_color(cx);
                let accent_text = self.accent_text_color(cx);
                let selection = theme::mix(theme::panel_bg(), accent, 0.14);
                let quick_icon = |id: SharedString, icon: &'static str, tint: u32, tip: &'static str| {
                    div()
                        .id(id)
                        .size(u(24.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(gpui::svg().path(icon).size(u(13.)).text_color(rgb(tint)))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
                };
                let r_design = crate::design::resolved();
                let dl_failed = matches!(
                    crate::downloads::get(cx).read(cx).state(ch_sid, &ch_url),
                    Some(crate::downloads::State::Failed(_))
                );
                let rail = if dl_failed {
                    crate::ui::RowRail::Failed
                } else if is_current || !read {
                    crate::ui::RowRail::Unread
                } else if self.is_downloaded(i) {
                    crate::ui::RowRail::Saved
                } else {
                    crate::ui::RowRail::None
                };
                let card_row = r_design.row_card_style;
                let row_el = div()
                    .id(("chapter", i))
                    .relative()
                    .group("chapter-row")
                    .when(open, |d| d.bg(rgb(theme::surface())))
                    .when(picked, |d| d.bg(rgb(selection)))
                    .when(card_row, |d| {
                        d.mb(u(6.))
                            .rounded(u(r_design.radii.card))
                            .when(!open && !picked, |d| {
                                d.bg(rgb(if dl_failed { theme::danger_wash() } else { theme::surface() }))
                            })
                    })
                    .w_full()
                    .flex()
                    .items_center()
                    .py(u(9.))
                    .pl(u(if is_current || r_design.row_status_rail || card_row { 12. } else { 4. }))
                    .pr(u(if card_row { 10. } else { 4. }))
                    .when(!card_row, |d| d.border_b_1().border_color(rgb(theme::rule())))
                    .hover(|s| s.bg(rgb(if picked { selection } else if card_row { theme::hover() } else { theme::surface() })))
                    .cursor_pointer()
                    .gap_3();
                div()
                    .w_full()
                    .px(u(PAD))
                    .child(
                        if card_row {
                            crate::ui::apply_surface_rim(row_el, &r_design, r_design.radii.card)
                        } else {
                            crate::ui::apply_row_rail(row_el, rail, &r_design)
                        }
                            .when(selecting, |d| {
                                d.child(crate::ui::checkbox(picked, crate::ui::ControlState::Normal))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(6.))
                                            .when(!read, |d| d.child(div().flex_none().size(u(6.)).rounded(u(r_design.radii.pill)).bg(rgb(accent))))
                                            .when(bookmarked, |d| d.child(gpui::svg().path("icons/bookmark.svg").flex_none().size(u(12.)).text_color(rgb(accent))))
                                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(rgb(if dl_failed { theme::danger_text() } else if read { theme::faint() } else { theme::text() })).child(name)),
                                    )
                                    .when(!group.is_empty(), |d| d.child(div().truncate().text_size(u(12.)).text_color(rgb(theme::faint())).child(group)))
                                    .when_some(partial, |d, p| {
                                        let pct = ((p.fraction() * 100.).round() as usize).clamp(1, 99);
                                        d.child(
                                            div()
                                                .mt(u(4.))
                                                .flex()
                                                .items_center()
                                                .gap(u(8.))
                                                .child(div().w(u(84.)).child(crate::ui::progress_bar(p.fraction(), accent)))
                                                .child(
                                                    mono(div())
                                                        .text_size(u(11.))
                                                        .text_color(rgb(theme::faint()))
                                                        .flex()
                                                        .items_center()
                                                        .gap(u(4.))
                                                        .child(format!("p.{}/{} ·", p.page + 1, p.pages))
                                                        .child(div().text_color(rgb(accent_text)).child(format!("{pct}%"))),
                                                ),
                                        )
                                    }),
                            )
                            .children(self.download_badge(i, cx))
                            .when(!selecting, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap(u(2.))
                                        .invisible()
                                        .when(open, |q| q.visible())
                                        .group_hover("chapter-row", |s| s.visible())
                                        .child(
                                            quick_icon(
                                                format!("q-read-{i}").into(),
                                                "icons/check.svg",
                                                if read { accent } else { theme::muted() },
                                                if read { "Mark as unread" } else { "Mark as read" },
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                let key = this.state_key_of(i);
                                                this.mark(&[key], !read, cx);
                                            })),
                                        )
                                        .child(
                                            quick_icon(
                                                format!("q-bm-{i}").into(),
                                                "icons/bookmark.svg",
                                                if bookmarked { accent } else { theme::muted() },
                                                if bookmarked { "Remove bookmark" } else { "Bookmark" },
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                let key = this.state_key_of(i);
                                                this.edit(cx, |s| s.toggle_bookmark(&key));
                                            })),
                                        )
                                        .when(can_dl, |q| {
                                            q.child(
                                                quick_icon(format!("q-dl-{i}").into(), "icons/download.svg", accent_text, "Download").on_click(
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.download(vec![i], cx);
                                                    }),
                                                ),
                                            )
                                        }),
                                )
                            })
                            .child(mono(div()).flex_none().w(u(DATE_W)).text_color(rgb(if read { theme::faint() } else { theme::muted() })).child(date))
                            .child(
                                div()
                                    .id(("more", i))
                                    .flex_none()
                                    .w(u(24.))
                                    .h(u(24.))
                                    .rounded(u(r_design.radii.btn))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(theme::muted()))
                                    .invisible()
                                    .when(open, |d| d.visible())
                                    .group_hover("chapter-row", |s| s.visible())
                                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                    .child(
                                        gpui::svg()
                                            .path("icons/more.svg")
                                            .flex_none()
                                            .size(u(14.))
                                            .text_color(rgb(theme::muted())),
                                    )
                                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.row_menu = if this.row_menu.is_some_and(|(m, _)| m == i) { None } else { Some((i, ev.position())) };
                                        cx.notify();
                                    })),
                            )
                            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                if !this.select_mode {
                                    this.row_menu = Some((i, ev.position));
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                if this.select_mode || ev.modifiers().shift {
                                    this.select_mode = true;
                                    this.toggle_chapter_selected(r, ev.modifiers().shift, cx);
                                } else {
                                    this.read(i, 0, cx);
                                }
                            })),
                    )
                    .into_any_element()
            }
            Some(Item::Empty) => div()
                .px(u(PAD))
                .py_6()
                .text_color(rgb(theme::muted()))
                .child(if self.status.is_empty() { "No chapters match." } else { "" })
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let note = if self.visible.len() == self.chapters.len() {
            String::new()
        } else {
            format!("{} of {}", self.visible.len(), self.chapters.len())
        };
        let picker = (self.groups.len() > 1).then(|| self.scanlator_menu(&self.groups.clone(), cx));
        let (sort_mode, oldest_first, has_sort_override, global_mode, global_oldest) = {
            let p = self.store.read(cx).prefs();
            let (m, a, o) = p.library_options.effective_chapter_sort(p.library_options.chapter_sort, p.chapters_oldest_first, &self.source.id, self.url());
            (m, a, o, p.library_options.chapter_sort, p.chapters_oldest_first)
        };
        let sort_lbl = match sort_mode {
            1 => "Number",
            2 => "Date",
            3 => "Name",
            _ => "Source",
        };
        let r_ch = crate::design::resolved();
        let skey_sort = crate::store::LibraryOptions::series_key(&self.source.id, self.url());
        let sort_dropdown = self.ch_sort_menu.then(|| {
            let row = |id: &'static str, lbl: &'static str, mode: u8| {
                let on = sort_mode == mode;
                let sk = skey_sort.clone();
                div()
                    .id(id)
                    .px(u(12.))
                    .py(u(7.))
                    .rounded(u(r_ch.radii.btn))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .text_size(u(12.5))
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::wash_rgba(theme::accent())).text_color(rgb(theme::accent_text())))
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(lbl)
                    .when(on, |d| d.child(crate::check(12., theme::accent_text())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.local {
                            let sk = sk.clone();
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    if (mode, oldest_first) == (global_mode, global_oldest) {
                                        p.library_options.series_chapter_sorts.remove(&sk);
                                    } else {
                                        p.library_options.series_chapter_sorts.insert(sk, (mode, oldest_first));
                                    }
                                });
                            });
                        }
                        this.ch_sort_menu = false;
                        this.changed(cx);
                        this.list.remeasure();
                    }))
            };
            let sk_reset = skey_sort.clone();
            let panel = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("ch-sort-menu")
                    .occlude()
                    .w(u(200.))
                    .p(u(5.))
                    .rounded(u(r_ch.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_ch,
            )
            .child(row("ch-sort-src", "Source order", 0))
            .child(row("ch-sort-num", "Number", 1))
            .child(row("ch-sort-date", "Upload date", 2))
            .child(row("ch-sort-name", "Name", 3))
            .child(div().h(px(1.)).my(u(4.)).bg(rgb(theme::rule())))
            .when(has_sort_override, |d| {
                d.child(
                    div()
                        .id("ch-sort-global-reset")
                        .px(u(12.))
                        .py(u(7.))
                        .rounded(u(r_ch.radii.btn))
                        .text_size(u(12.))
                        .text_color(rgb(theme::muted()))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                        .child("Use global default")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let sk = sk_reset.clone();
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    p.library_options.series_chapter_sorts.remove(&sk);
                                });
                            });
                            this.ch_sort_menu = false;
                            this.changed(cx);
                            this.list.remeasure();
                        })),
                )
            })
            .child(
                div()
                    .id("ch-sort-apply-all")
                    .px(u(12.))
                    .py(u(7.))
                    .rounded(u(r_ch.radii.btn))
                    .text_size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                    .child("Apply to all series")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |s, cx| {
                            s.edit_prefs(cx, |p| {
                                p.library_options.chapter_sort = sort_mode;
                                p.chapters_oldest_first = oldest_first;
                                p.library_options.series_chapter_sorts.clear();
                            });
                        });
                        this.ch_sort_menu = false;
                        this.changed(cx);
                        this.list.remeasure();
                    })),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.ch_sort_menu = false;
                this.ch_sort_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
            below_button(panel, 32., 2)
        });
        let sort_key_btn = div()
            .relative()
            .child(
                div()
                    .id("sort-chapters-key")
                    .h(u(crate::ui::BTN_H))
                    .px(u(10.))
                    .gap(u(4.))
                    .rounded(u(crate::ui::button_radius(&r_ch, crate::ui::BTN_H)))
                    .when(r_ch.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(crate::ui::control_border_color(&r_ch))
                    })
                    .bg(if has_sort_override { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
                    .flex()
                    .items_center()
                    .text_size(u(12.))
                    .text_color(rgb(if has_sort_override { theme::accent_text() } else { theme::body() }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(sort_lbl)
                    .child(gpui::svg().path("icons/chevron.svg").flex_none().size(u(10.)).text_color(rgb(theme::muted())))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let just_closed = this.ch_sort_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                        let next = !this.ch_sort_menu && !just_closed;
                        this.close_popovers();
                        this.ch_sort_menu = next;
                        cx.notify();
                    })),
            )
            .children(sort_dropdown);
        let skey_dir = skey_sort.clone();
        let sort_dir_btn = div()
            .id("sort-chapters")
            .h(u(crate::ui::BTN_H))
            .px(u(10.))
            .rounded(u(crate::ui::button_radius(&r_ch, crate::ui::BTN_H)))
            .when(r_ch.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_ch))
            })
            .bg(rgb(theme::surface()))
            .flex()
            .items_center()
            .text_size(u(12.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(if sort_mode == 3 {
                if oldest_first { "A→Z" } else { "Z→A" }
            } else if oldest_first {
                "Asc ↑"
            } else {
                "Desc ↓"
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.local {
                    let sk = skey_dir.clone();
                    let next_asc = !oldest_first;
                    this.store.update(cx, |s, cx| {
                        s.edit_prefs(cx, |p| {
                            if (sort_mode, next_asc) == (global_mode, global_oldest) {
                                p.library_options.series_chapter_sorts.remove(&sk);
                            } else {
                                p.library_options.series_chapter_sorts.insert(sk, (sort_mode, next_asc));
                            }
                        });
                    });
                }
                this.changed(cx);
                this.list.remeasure();
            }));
        let sort = div().flex().items_center().gap(u(4.)).child(sort_key_btn).child(sort_dir_btn);
        let show_hidden_pill = (!self.hidden.is_empty() && self.scan_include.is_empty()).then(|| {
            let n = self.hidden.len();
            crate::ui::action_button_compact(
                "ch-show-all-scans",
                format!("Show all ({n} hidden)"),
                crate::ui::ButtonTone::AccentText,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_scanlator(None, cx)))
        });
        let select_btn = (!self.visible.is_empty()).then(|| {
            crate::ui::action_button_compact(
                "ch-select-toggle",
                if self.select_mode { "Done" } else { "Select" },
                if self.select_mode { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                    if this.select_mode {
                        this.clear_chapter_selection(cx);
                    } else {
                        this.select_mode = true;
                        cx.notify();
                    }
                }))
        });
        let accent = self.accent_color(cx);
        let accent_text = self.accent_text_color(cx);
        let prefs = self.store.read(cx).prefs();
        let numbers = prefs.chapter_numbers;
        let saved_default = self.ch_filter.label() == prefs.chapter_filter;
        let filter_chips = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(
                div().w_full().flex().flex_wrap().gap(u(6.)).children(ChapterFilter::ALL.map(|f| {
                    let on = self.ch_filter == f;
                    crate::ui::filter_chip_compact(SharedString::from(format!("chf-{}", f.label())), f.label(), on)
                        .when(on, |d| d.bg(theme::wash_rgba(accent)).text_color(rgb(accent_text)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ch_filter = f;
                            this.changed(cx);
                        }))
                })),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .children([(false, "Source title"), (true, "Ch. number")].map(|(value, label)| {
                        crate::ui::filter_chip_compact(label, label, value == numbers)
                            .px(u(8.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_numbers = value));
                                this.changed(cx);
                            }))
                    }))
                    .child(div().flex_1())
                    .child(crate::ui::action_button_compact("ch-default", "Set default", if saved_default { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                        .px(u(8.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let label = this.ch_filter.label();
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_filter = label.into()));
                            this.changed(cx);
                        })))
                    .child(crate::ui::action_button_compact("ch-reset", "Reset", crate::ui::ButtonTone::Secondary)
                        .px(u(8.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ch_filter = ChapterFilter::All;
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_filter.clear()));
                            this.changed(cx);
                        }))),
            );
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(16.))
            .border_t_1()
            .border_color(rgb(theme::rule()))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        crate::ui::page_header_bar(
                            "Chapters",
                            Some((self.visible.len().to_string().into(), crate::ui::StatusTone::Neutral)),
                            Some(note.into()).filter(|s: &SharedString| !s.is_empty()),
                            {
                                let mut actions = Vec::new();
                                if let Some(el) = show_hidden_pill {
                                    actions.push(el.into_any_element());
                                }
                                if let Some(el) = select_btn {
                                    actions.push(el.into_any_element());
                                }
                                actions.push(sort.into_any_element());
                                actions
                            },
                        ),
                    )
                    .child(div().w_full().flex().items_center().gap(u(8.)).child(div().flex_1().min_w_0().child(self.search.clone())).children(picker))
                    .child(filter_chips),
            )
            .into_any_element()
    }

    fn scanlator_menu(&mut self, groups: &[(String, usize)], cx: &mut Context<Self>) -> AnyElement {
        let inc_n = self.scan_include.len();
        let exc_n = self.hidden.len();
        let label = match (inc_n, exc_n) {
            (0, 0) => "All scanlators".to_string(),
            (i, 0) => format!("+ {i} included"),
            (0, e) => format!("− {e} excluded"),
            (i, e) => format!("+{i} / −{e}"),
        };
        let scan_active = inc_n > 0 || exc_n > 0;
        let r_scan = crate::design::resolved();
        let button = div()
            .id("scanlators")
            .h(u(crate::ui::CTRL_H))
            .max_w(u(280.))
            .px(u(14.))
            .rounded(u(crate::ui::button_radius(&r_scan, crate::ui::CTRL_H)))
            .when(scan_active, |d| {
                d.bg(theme::wash_rgba(self.accent_color(cx)))
                    .when(r_scan.allows_colored_outer_ring, |d| {
                        d.border_1().border_color(theme::with_alpha(
                            self.accent_color(cx),
                            (r_scan.max_accent_border_alpha * 255.).round() as u8,
                        ))
                    })
            })
            .when(!scan_active && r_scan.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_scan))
            })
            .flex()
            .items_center()
            .gap(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(div().min_w_0().truncate().text_size(u(13.)).child(label))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(12.))
                    .text_color(rgb(theme::faint())),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.menu_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                let next = !this.menu && !just_closed;
                this.close_popovers();
                this.menu = next;
                cx.notify();
            }));
        let fill_color = self.accent_color(cx);
        let fill_fg = theme::on(fill_color);
        let sq = self.scan_search.read(cx).text.trim().to_lowercase();
        let r_sc = crate::design::resolved();
        let row = |id: SharedString, state: i8, name: String, count: Option<usize>| {
            div()
                .id(id)
                .px(u(14.))
                .py(u(8.))
                .flex()
                .items_center()
                .gap(u(10.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(
                    div()
                        .flex_none()
                        .size(u(16.))
                        .rounded(u(r_sc.radii.badge))
                        .when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_1())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(u(11.))
                        .font_weight(FontWeight::BOLD)
                        .when(state > 0, |d| d.bg(rgb(fill_color)).when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(theme::rim())).text_color(rgb(fill_fg)).child("+"))
                        .when(state < 0, |d| d.bg(theme::wash_rgba(theme::danger())).when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(theme::rim())).text_color(rgb(theme::danger_text())).child("−"))
                        .when(state == 0, |d| d.when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(rgb(theme::line())))),
                )
                .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).child(name))
                .children(count.map(|n| mono(div()).text_color(rgb(theme::faint())).child(n.to_string())))
        };
        let mut items = vec![
            div()
                .px(u(12.))
                .py(u(6.))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(8.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .child(div().text_size(u(11.)).text_color(rgb(theme::muted())).child("Click: + Include  →  − Exclude  →  Off"))
                .child(
                    div()
                        .id("sc-clear")
                        .px(u(6.))
                        .py(u(2.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .text_size(u(11.))
                        .text_color(rgb(theme::accent_text()))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child("Show all")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_scanlator(None, cx))),
                )
                .into_any_element(),
        ];
        if groups.len() > 5 {
            items.push(div().px(u(10.)).py(u(6.)).child(self.scan_search.clone()).into_any_element());
        }
        for (i, (g, n)) in groups.iter().enumerate() {
            if !sq.is_empty() && !g.to_lowercase().contains(&sq) {
                continue;
            }
            let name = g.clone();
            let state = if self.scan_include.contains(g) {
                1
            } else if self.hidden.contains(g) {
                -1
            } else {
                0
            };
            items.push(
                row(format!("sc-{i}").into(), state, g.clone(), Some(*n))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_scanlator(Some(name.clone()), cx)))
                    .into_any_element(),
            );
        }
        let r_sl = crate::design::resolved();
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("scanlator-list")
                .track_scroll(&self.scan_scroll)
                .w(u(280.))
                .max_h(u(360.))
                .overflow_y_scroll()
                .py(u(6.))
                .rounded(u(r_sl.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_sl,
        )
            .children(items)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = false;
                this.menu_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
        div().flex_none().relative().child(button).when(self.menu, |d| d.child(below_button(div().child(panel).child(scrollbar("manga-scans", self.scan_scroll.clone())), 38., 0))).into_any_element()
    }

    fn blurred_cover(&mut self, cover: Arc<gpui::RenderImage>, cx: &mut Context<Self>) -> Option<Arc<gpui::RenderImage>> {
        if !self.backdrop.as_ref().is_some_and(|(from, _)| Arc::ptr_eq(from, &cover)) {
            let blurred = crate::images::blurred(&cover)?;
            if let Some((_, old)) = self.backdrop.replace((cover, blurred)) {
                // Deferred so this window frees it too.
                cx.defer(|cx| crate::drop_images(cx, None, vec![old]));
            }
        }
        self.backdrop.as_ref().map(|(_, blurred)| blurred.clone())
    }

    fn open_cover(&mut self, thumb: Arc<gpui::RenderImage>, cx: &mut Context<Self>) {
        self.zoom_gen = self.zoom_gen.wrapping_add(1);
        let zgen = self.zoom_gen;
        let custom_cover = self.store.read(cx).override_cover(&self.source.id, self.url());
        let url = self.manga["thumbnailUrl"].as_str().map(str::to_string);
        let source = self.source.installed.then(|| self.source.clone());
        cx.spawn(async move |this, cx| {
            let picture = match custom_cover {
                Some(path) => crate::covers::load_full_file(cx, path).await,
                None => match url {
                    Some(url) => crate::covers::load_full(source.as_ref(), cx, &url).await,
                    None => None,
                },
            };
            let _ = this.update(cx, |this, cx| {
                let large = picture.and_then(|p| p.first().cloned());
                let full = large.is_some();
                if this.zoom_gen != zgen {
                    if let Some(img) = large {
                        crate::drop_images(cx, None, vec![img]);
                    }
                    return;
                }
                if let Some(prev) = this.zoom.replace(Zoom { image: large.unwrap_or(thumb), full, closing: false })
                    && prev.full
                {
                    crate::drop_images(cx, None, vec![prev.image]);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_cover(&mut self, cx: &mut Context<Self>) {
        let Some(zoom) = self.zoom.as_mut().filter(|z| !z.closing) else { return };
        zoom.closing = true;
        self.zoom_gen = self.zoom_gen.wrapping_add(1);
        let zgen = self.zoom_gen;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZOOM_OUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.zoom_gen != zgen {
                    return;
                }
                if let Some(zoom) = this.zoom.take() {
                    if zoom.full {
                        crate::drop_images(cx, None, vec![zoom.image]);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The large cover, growing out of the small one.
    fn cover_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let zoom = self.zoom.as_ref()?;
        let view = crate::titlebar::viewport(window);
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let size = zoom.image.size(0);
        let aspect = u32::from(size.width) as f32 / u32::from(size.height).max(1) as f32;
        let h = (vh * 0.86).min(vw * 0.9 / aspect);
        let w = h * aspect;
        let (image, closing, thumb) = (zoom.image.clone(), zoom.closing, self.thumb_at.clone());
        let (name, time) = if closing { ("cover-out", ZOOM_OUT) } else { ("cover-in", ZOOM_IN) };
        let overlay = div()
            .id("cover-zoom")
            .relative()
            .w(view.width)
            .h(view.height)
            .occlude()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.close_cover(cx)))
            .with_animation(name, Animation::new(time), move |d, t| {
                // 0 is the small cover and 1 is fully open.
                let open = if closing { 1. - gpui::ease_in_out(t) } else { gpui::ease_in_out(t) };
                let from = thumb.get();
                let lerp = |a: f32, b: f32, p: f32| a + (b - a) * p;
                let cw = lerp(f32::from(from.size.width), w, open);
                let ch = lerp(f32::from(from.size.height), h, open);
                let x = lerp(f32::from(from.center().x), vw / 2., open) - cw / 2.;
                let y = lerp(f32::from(from.center().y), vh / 2., open) - ch / 2.;
                d.bg(gpui::rgba((open * 225.) as u32)).child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(cw))
                        .h(px(ch))
                        .child(img(image.clone()).size_full().rounded(px(lerp(4., 10., open) * crate::design::resolved().radius_scale)).object_fit(ObjectFit::Cover)),
                )
            });
        Some(gpui::deferred(gpui::anchored().position(point(px(0.), px(0.))).child(overlay)).with_priority(4).into_any_element())
    }

    fn hero(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        let custom_cover = self.store.read(cx).override_cover(&self.source.id, self.url());
        let r_panel = crate::design::resolved();
        let text_first = r_panel.series_panel_text_first;
        let cover = if text_first && self.zoom.is_none() {
            None
        } else if let Some(path) = custom_cover {
            let key = format!("ovcover:{}:{}", path.display(), self.cover_rev);
            self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |m: &mut MangaView| &mut m.covers, cx)
        } else {
            let url = self.manga["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            let fetch = self.source.installed.then(|| Fetch::Cover(self.source.clone()));
            self.covers.get_or_borrow(&self.cache, fetch, url.as_deref(), self.folder.as_ref(), |m: &mut MangaView| &mut m.covers, cx)
        };
        if let Some(c) = &cover {
            self.last_cover = Some(c.clone());
        }
        let cover = if text_first && self.zoom.is_none() {
            None
        } else {
            cover.or_else(|| self.last_cover.clone())
        };
        let (has_saved, in_library, tracked, resume) = {
            let store = self.store.read(cx);
            match store.get(&self.source.id, self.url()) {
                Some(s) => {
                    let resume = s.progress.as_ref().and_then(|p| {
                        let ix = self.visible.iter().position(|c| {
                            s.chapter_key_for_list(&self.chapters, c) == p.chapter_url.as_str()
                        })?;
                        Some((ix, p.page, p.chapter_name.clone()))
                    });
                    (true, s.in_library, !s.tracks.is_empty(), resume)
                }
                None => (false, false, false, None),
            }
        };
        let installed = self.source.installed || self.local;
        let status_info = match ov.status.or_else(|| self.manga["status"].as_i64()) {
            Some(1) => Some(("Ongoing", crate::ui::StatusTone::Ok)),
            Some(2) => Some(("Completed", crate::ui::StatusTone::Info)),
            Some(3) => Some(("Licensed", crate::ui::StatusTone::Neutral)),
            Some(4) => Some(("Finished", crate::ui::StatusTone::Info)),
            Some(5) => Some(("Cancelled", crate::ui::StatusTone::Danger)),
            Some(6) => Some(("Hiatus", crate::ui::StatusTone::Warn)),
            _ => None,
        };
        let status = status_info.map(|(s, _)| s).unwrap_or("");
        let updating = self.updating;
        let kicker = [self.source.name.as_str(), status, &self.status].iter().filter(|s| !s.is_empty()).map(|s| s.to_uppercase()).collect::<Vec<_>>().join(" · ");
        let ov_author = (!ov.author.trim().is_empty()).then(|| ov.author.trim().to_string());
        let ov_artist = (!ov.artist.trim().is_empty()).then(|| ov.artist.trim().to_string());
        let people_author = ov_author.or_else(|| self.text("author").map(|s| s.to_string())).filter(|s| !s.is_empty());
        let people_artist = ov_artist.or_else(|| self.text("artist").map(|s| s.to_string())).filter(|s| !s.is_empty());
        let same_person = people_author.is_some() && people_author == people_artist;
        let desc_override_blocks = (!ov.description.trim().is_empty()).then(|| crate::rich::parse(&ov.description));
        let genre_str = if !ov.genre.trim().is_empty() { Some(ov.genre.trim().to_string().into()) } else { self.text("genre") };
        let tags: Vec<SharedString> = genre_str
            .map(|g| g.split(',').map(|t| t.trim().to_string().into()).filter(|t: &SharedString| !t.is_empty()).collect())
            .unwrap_or_default();
        let shown = if self.tags_open { tags.len() } else { tags.len().min(TAGS_SHOWN) };
        let more = tags.len() - shown;
        let tags_open = self.tags_open;
        let title: SharedString = if !ov.title.trim().is_empty() { ov.title.trim().to_string().into() } else { self.text("title").unwrap_or_default() };
        let notes_text = ov.notes.clone();
        let has_chapters = !self.visible.is_empty();
        let backdrop = (!text_first)
            .then_some(cover.clone())
            .flatten()
            .filter(|_| !self.store.read(cx).prefs().hide_cover_hero)
            .and_then(|c| self.blurred_cover(c, cx));
        if self.store.read(cx).prefs().adaptive_accent
            && let Some(c) = cover.as_ref()
            && !self.adaptive_tint.as_ref().is_some_and(|(from, _)| Arc::ptr_eq(from, c))
            && let Some(extracted) = crate::theme::cover_accent(c, theme::is_light())
        {
            self.adaptive_tint = Some((c.clone(), extracted));
            cx.notify();
        }
        let accent = self.accent_color(cx);
        let accent_text = self.accent_text_color(cx);
        let adaptive = self.store.read(cx).prefs().adaptive_accent && self.adaptive_tint.is_some();
        let outline = if adaptive && r_panel.allows_colored_outer_ring {
            theme::with_alpha(accent, (r_panel.max_accent_border_alpha * 255.).round() as u8)
        } else {
            theme::rim_strong()
        };
        let copy_title_val = title.to_string();
        let copied = self.copied_title;
        let latest_jump = (installed && has_chapters).then(|| {
            let latest_ix = (0..self.visible.len())
                .max_by(|&a, &b| {
                    let da = self.visible[a]["dateUpload"].as_i64().unwrap_or(0);
                    let db = self.visible[b]["dateUpload"].as_i64().unwrap_or(0);
                    let na = crate::chapter_num::chapter_number(&self.visible[a]).unwrap_or(-1.);
                    let nb = crate::chapter_num::chapter_number(&self.visible[b]).unwrap_or(-1.);
                    da.cmp(&db).then_with(|| na.total_cmp(&nb)).then_with(|| b.cmp(&a))
                })?;
            let ch = &self.visible[latest_ix];
            let p = self.store.read(cx).prefs();
            let raw_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
            let name = if p.chapter_numbers
                && let Some(n) = crate::chapter_num::chapter_number(ch)
                && !raw_name.to_ascii_lowercase().contains(&format!("{n}"))
            {
                format!("Ch. {n} · {raw_name}")
            } else {
                raw_name
            };
            let when = ch["dateUpload"]
                .as_i64()
                .filter(|d| *d > 0)
                .map(|d| format_date(d, p.relative_timestamps, &p.date_format))
                .unwrap_or_default();
            Some((latest_ix, name, when))
        }).flatten();
        let hero_dl_btn = (installed && !self.local && has_chapters).then(|| self.download_menu(cx));
        let merged_sources = self.store.read(cx).merged_sources_for(&self.source.id, self.url());
        let more_open = self.hero_more_open;
        let hero_more_menu = more_open.then(|| {
            let menu_item = |id: SharedString, lbl: String, danger: bool| {
                crate::ui::context_menu_item(id, None, lbl, None, danger)
            };
            let mut panel = crate::ui::context_menu_shell("hero-more-menu").w(u(220.));
            panel = panel
                .child(menu_item("edit-ov".into(), "Edit info & notes".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_edit_override(cx);
                })))
                .child(menu_item("share-link".into(), if self.copied_share { "Copied link".into() } else { "Share link".into() }, false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.share_link(cx);
                })))
                .child(menu_item("recs-btn".into(), if self.recs_open { "Hide similar series".into() } else { "Similar series".into() }, false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.toggle_recs(cx);
                })));
            if installed && has_saved {
                panel = panel.child(menu_item("migrate".into(), "Migrate source".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    cx.emit(MangaEvent::Migrate);
                })));
            }
            if in_library {
                panel = panel.child(menu_item("merge-btn".into(), "Merge series".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.merge_open = true;
                    this.merge_confirm = None;
                    this.merge_search.update(cx, |i, cx| i.clear(cx));
                    cx.notify();
                })));
            }
            if self.source.installed && !self.local && self.source.id != crate::local::SOURCE_ID {
                let sid = self.source.id.clone();
                panel = panel.child(menu_item("src-settings".into(), "Source settings".into(), false).on_click(cx.listener(move |this, _, _, cx| {
                    this.hero_more_open = false;
                    cx.emit(MangaEvent::SourceSettings(sid.clone()));
                })));
            }
            if self.failed && !self.source.base_url.is_empty() {
                panel = panel.child(menu_item("open-site".into(), "Open site".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_site(cx);
                })));
            }
            if self.source.installed && !self.local && self.source.id != crate::local::SOURCE_ID {
                panel = panel.child(menu_item("browser".into(), "Open in browser".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_in_browser(cx);
                })));
            }
            if self.local || self.source.id == crate::local::SOURCE_ID || !self.downloaded.is_empty() {
                let (src, ttl, is_local_dir, local_path) = (self.source.clone(), self.title(), self.source.id == crate::local::SOURCE_ID, self.url().to_string());
                panel = panel.child(menu_item("open-dir".into(), "Open folder".into(), false).on_click(cx.listener(move |this, _, _, _| {
                    this.hero_more_open = false;
                    let target = if is_local_dir {
                        let p = std::path::PathBuf::from(&local_path);
                        if p.is_dir() { Some(p) } else { p.parent().map(|d| d.to_path_buf()) }
                    } else {
                        crate::downloads::series_dir(&src, &ttl)
                    };
                    if let Some(dir) = target {
                        crate::open_folder(&dir);
                    }
                })));
            }
            if !merged_sources.is_empty() {
                panel = panel.child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule())));
                for (mi, m) in merged_sources.iter().enumerate() {
                    let (ps, pu) = (self.source.id.clone(), self.url().to_string());
                    let (ss, su) = (m.source.clone(), m.url.clone());
                    panel = panel.child(
                        menu_item(
                            SharedString::from(format!("unmerge-{mi}")),
                            format!("Unmerge {}", m.source_name),
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hero_more_open = false;
                            this.store.update(cx, |s, cx| {
                                s.unmerge_source(&ps, &pu, &ss, &su, cx);
                            });
                            this.sync_chapters_from_store(cx);
                            this.changed(cx);
                        })),
                    );
                }
            }
            if in_library {
                panel = panel
                    .child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule())))
                    .child(menu_item("hero-remove-lib".into(), "Remove from library".into(), true).on_click(cx.listener(|this, _, _, cx| {
                        this.hero_more_open = false;
                        this.toggle_library(cx);
                    })));
            }
            panel.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.hero_more_open = false;
                this.hero_more_closed = Some(std::time::Instant::now());
                cx.notify();
            }))
        });

        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(14.))
            .px(u(PAD))
            .pt(u(22.))
            .pb(u(28.))
            // The cover, fading into the panel.
            .children(backdrop.map(|image| {
                let fade = gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(theme::with_alpha(theme::panel_bg(), 0xD6), 0.),
                    gpui::linear_color_stop(rgb(theme::panel_bg()), 1.),
                );
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(u(420.))
                    .overflow_hidden()
                    .child(img(image).size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().top_0().left_0().size_full().bg(fade))
                    .when(adaptive, |d| d.child(div().absolute().inset_0().bg(gpui::linear_gradient(
                        165.,
                        gpui::linear_color_stop(theme::with_alpha(accent, 0x34), 0.),
                        gpui::linear_color_stop(theme::with_alpha(accent, 0), 0.85),
                    ))))
            }))
            .when(updating, |d| {
                let bar = div().absolute().top_0().h_full().w(relative(0.3)).bg(rgb(accent)).with_animation(
                    "update-sweep",
                    Animation::new(std::time::Duration::from_millis(1100)).repeat(),
                    |d, t| d.left(relative(t * 1.3 - 0.3)),
                );
                d.child(div().absolute().top_0().left_0().w_full().h(u(2.)).overflow_hidden().child(bar))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mono(div()).flex_1().min_w_0().truncate().text_size(u(11.)).text_color(rgb(accent_text)).child(kicker))
                    .when_some(status_info, |d, (label, tone)| d.child(crate::ui::status_pill(label, tone)))
                    .child(
                        crate::ui::action_button_compact("copy-title", if copied { "Copied" } else { "Copy" }, if copied { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                            .gap(u(5.))
                            .child(
                                gpui::svg()
                                    .path(if copied { "icons/check.svg" } else { "icons/copy.svg" })
                                    .flex_none()
                                    .size(u(11.))
                                    .text_color(rgb(if copied { theme::accent_text() } else { theme::body() })),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(copy_title_val.clone()));
                            this.copied_title = true;
                            this.copied_title_gen = this.copied_title_gen.wrapping_add(1);
                            let seq = this.copied_title_gen;
                            cx.notify();
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                                let _ = this.update(cx, |this, cx| {
                                    if this.copied_title_gen == seq && this.copied_title {
                                        this.copied_title = false;
                                        cx.notify();
                                    }
                                });
                            })
                            .detach();
                        })))
                    .when(crate::design::resolved().series_panel_supports_expand, |d| {
                        let expanded = self.expanded;
                        d.child(
                            crate::ui::action_button_compact(
                                "expand-panel",
                                if expanded { "Restore" } else { "Expand" },
                                if expanded { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                            )
                            .tooltip(move |_, cx| {
                                cx.new(|_| crate::Tip(if expanded { "Return to side panel" } else { "Expand to full width" }.into())).into()
                            })
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::ToggleExpand))),
                        )
                    })
                    .when(self.source.installed && !self.local, |d| {
                        let icon = gpui::svg().path("icons/refresh.svg").size(u(14.)).text_color(rgb(theme::muted())).group_hover("refresh", |s| s.text_color(rgb(theme::text())));
                        let icon = if updating {
                            icon.with_animation("refresh-spin", Animation::new(std::time::Duration::from_millis(900)).repeat(), |s, t| {
                                s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::TAU * t)))
                            })
                            .into_any_element()
                        } else {
                            icon.into_any_element()
                        };
                        d.child(
                            div()
                                .id("refresh")
                                .group("refresh")
                                .flex_none()
                                .size(u(crate::ui::ICON_BTN_COMPACT_SZ))
                                .rounded(u(crate::design::resolved().radii.btn))
                                .bg(rgb(theme::surface()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!updating, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                .child(icon)
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(if updating { "Refreshing…" } else { "Refresh" }.into())).into())
                                .on_click(cx.listener(|this, _, _, cx| this.update(cx))),
                        )
                    })
                    .child(
                        crate::ui::icon_button_compact("close", "icons/close.svg", crate::ui::ButtonTone::Secondary, crate::ui::ControlState::Normal)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::Back))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(u(16.))
                    .when(!text_first, |d| {
                        d.child(
                            div()
                                .id("cover")
                                .relative()
                                .flex_none()
                                .w(u(120.))
                                .h(u(180.))
                                .rounded(u(r_panel.radii.badge))
                                .overflow_hidden()
                                .bg(rgb(theme::surface()))
                                .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(crate::ui::control_border_color(&r_panel))
                                })
                                .map(|d| match cover {
                                    Some(image) => {
                                        let (big, at) = (image.clone(), self.thumb_at.clone());
                                        d.cursor_pointer()
                                            .child(canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| {}).absolute().size_full())
                                            .on_click(cx.listener(move |this, _, _, cx| this.open_cover(big.clone(), cx)))
                                            .child(img(image).size_full().object_fit(ObjectFit::Cover))
                                    }
                                    None => {
                                        let fallback: String = title.chars().take(2).collect::<String>().to_uppercase();
                                        d.flex().items_center().justify_center().font_family(crate::fonts::display()).font_weight(FontWeight::BOLD).text_size(u(32.)).text_color(rgb(theme::faint())).child(fallback)
                                    }
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(
                                div()
                                    .font_family(crate::fonts::display())
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .text_size(u(if text_first { 24. } else { 28. }))
                                    .line_height(relative(1.))
                                    .line_clamp(4)
                                    .text_ellipsis()
                                    .child(title.to_uppercase()),
                            )
                            .when(people_author.is_some() || people_artist.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(4.))
                                        .text_size(u(13.))
                                        .text_color(rgb(theme::muted()))
                                        .when_some(people_author.clone(), |row, author| {
                                            let q = author.clone();
                                            row.child(
                                                div()
                                                    .id("series-author")
                                                    .cursor_pointer()
                                                    .hover(|s| s.text_color(rgb(accent_text)))
                                                    .child(author)
                                                    .on_click(cx.listener(move |_, _, _, cx| {
                                                        cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                    })),
                                            )
                                        })
                                        .when(!same_person && people_author.is_some() && people_artist.is_some(), |row| row.child("·"))
                                        .when(!same_person, |row| {
                                            row.when_some(people_artist.clone(), |row, artist| {
                                                let q = artist.clone();
                                                row.child(
                                                    div()
                                                        .id("series-artist")
                                                        .cursor_pointer()
                                                        .hover(|s| s.text_color(rgb(accent_text)))
                                                        .child(artist)
                                                        .on_click(cx.listener(move |_, _, _, cx| {
                                                            cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                        })),
                                                )
                                            })
                                        }),
                                )
                            })
                            .when(!tags.is_empty(), |d| {
                                let toggle = (more > 0 || tags_open).then(|| {
                                    let label = if tags_open { "Show less".to_string() } else { format!("+{more} more") };
                                    div()
                                        .id("tags-toggle")
                                        .px(u(9.))
                                        .py(u(2.))
                                        .rounded(u(r_panel.radii.pill))
                                        .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(outline)
                                        })
                                        .text_size(u(12.))
                                        .text_color(rgb(theme::muted()))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())))
                                        .child(label)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tags_open = !this.tags_open;
                                            cx.notify();
                                        }))
                                });
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(u(6.))
                                        .mt_1()
                                        .children(tags.into_iter().take(shown).enumerate().map(|(ti, t)| {
                                            let q = t.to_string();
                                            div()
                                                .id(("tag", ti))
                                                .px(u(9.))
                                                .py(u(2.))
                                                .rounded(u(r_panel.radii.pill))
                                                .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                                    d.border_1().border_color(outline)
                                                })
                                                .text_size(u(12.))
                                                .text_color(rgb(if adaptive { accent_text } else { theme::body() }))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                                .child(t)
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                }))
                                        }))
                                        .children(toggle),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        // `#12 D` Split CTA row: Resume | DL | Track | ⋮
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .when(!installed, |d| {
                                d.child(
                                    pill("migrate", "Migrate source", true)
                                        .flex_1()
                                        .min_w_0()
                                        .justify_center()
                                        .h(u(36.))
                                        .bg(rgb(accent))
                                        .text_color(rgb(theme::on(accent)))
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::Migrate))),
                                )
                            })
                            .when(installed, |d| d.map(|d| match resume {
                                Some((index, page, name)) => {
                                    let short = short_chapter_label(&name);
                                    let fg = theme::on(accent);
                                    let hover_bg = if theme::luminance(fg) < 0.2 {
                                        theme::lighten(accent, 0.12)
                                    } else {
                                        theme::darken(accent, 0.12)
                                    };
                                    d.child(
                                        div()
                                            .id("continue")
                                            .flex_1()
                                            .min_w_0()
                                            .h(u(36.))
                                            .px(u(12.))
                                            .rounded(u(crate::design::resolved().hero_cta_radius))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_size(u(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(accent))
                                            .text_color(rgb(fg))
                                            .hover(move |d| d.bg(rgb(hover_bg)))
                                            .child(div().min_w_0().truncate().child(format!("Resume {short}")))
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(name.clone().into())).into())
                                            .on_click(cx.listener(move |this, _, _, cx| this.read(index, page, cx))),
                                    )
                                }
                                None if has_chapters => d.child(
                                    pill("first", "Start reading", true)
                                        .flex_1()
                                        .min_w_0()
                                        .justify_center()
                                        .h(u(36.))
                                        .px(u(12.))
                                        .text_size(u(12.5))
                                        .bg(rgb(accent))
                                        .text_color(rgb(theme::on(accent)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let last = this.visible.len() - 1;
                                            this.read(last, 0, cx)
                                        })),
                                ),
                                None => d,
                            }))
                            .when_some(hero_dl_btn, |d, btn| d.child(btn))
                            .when(in_library, |d| {
                                d.child(
                                    crate::ui::action_button_compact("tracking", if tracked { "Tracked" } else { "Track" }, if tracked { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                                        .h(u(36.))
                                        .px(u(11.))
                                        .on_click(cx.listener(|this, _, _, cx| this.open_tracking(cx))),
                                )
                            })
                            .when(!in_library, |d| {
                                let r_lib = crate::design::resolved();
                                d.child(
                                    pill("library", "+ Library", false)
                                        .h(u(36.))
                                        .px(u(12.))
                                        .text_size(u(12.5))
                                        .flex_none()
                                        .when(r_lib.edge_style != crate::design::EdgeStyle::SolidFill && r_lib.allows_colored_outer_ring, |d| {
                                            d.border_color(outline)
                                        })
                                        .text_color(rgb(accent_text))
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_library(cx))),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(
                                        div()
                                            .id("hero-more-btn")
                                            .size(u(36.))
                                            .rounded(u(crate::ui::button_radius(&r_panel, 36.)))
                                            .bg(rgb(if more_open { theme::hover() } else { theme::surface() }))
                                            .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(crate::ui::control_border_color(&r_panel))
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::hover())))
                                            .child(gpui::svg().path("icons/more.svg").size(u(15.)).text_color(rgb(theme::text())))
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("More actions".into())).into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let just_closed = this.hero_more_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                                                let next = !this.hero_more_open && !just_closed;
                                                this.close_popovers();
                                                this.hero_more_open = next;
                                                cx.notify();
                                            })),
                                    )
                                    .when_some(hero_more_menu, |d, m| d.child(below_button(m, 40., 3))),
                            ),
                    )
                    .when(in_library || self.interval.is_some(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(6.))
                                .when(in_library, |row| row.child(self.categories_button(cx)))
                                .when_some(self.interval, |row, n| {
                                    row.child(mono(div()).text_size(u(11.5)).text_color(rgb(accent_text)).child(format!("≈ {n} {}", if n == 1 { "day" } else { "days" })))
                                })
                                .when(self.copied_share, |row| {
                                    row.child(crate::ui::status_pill("Copied link", crate::ui::StatusTone::Ok))
                                }),
                        )
                    })
                    .when_some(latest_jump, |d, (latest_ix, name, when)| {
                        let label = if when.is_empty() {
                            name.clone()
                        } else {
                            format!("{name} · {when}")
                        };
                        d.child(
                            crate::ui::apply_surface_rim(
                                div()
                                    .w_full()
                                    .px(u(10.))
                                    .py(u(7.))
                                    .rounded(u(r_panel.radii.btn))
                                    .bg(rgb(theme::surface()))
                                    .flex()
                                    .items_center()
                                    .gap(u(8.)),
                                &r_panel,
                                r_panel.radii.btn,
                            )
                            .id("latest-jump")
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::hover())))
                            .child(crate::ui::status_pill("Latest", crate::ui::StatusTone::Accent))
                            .child(div().flex_1().min_w_0().truncate().text_size(u(12.5)).text_color(rgb(theme::body())).child(label))
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .flex_none()
                                    .size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.read(latest_ix, 0, cx))),
                        )
                    }),
            )
            .when(!notes_text.is_empty(), |d| {
                d.child(
                    crate::ui::apply_surface_rim(
                        div()
                            .w_full()
                            .p(u(10.))
                            .rounded(u(r_panel.radii.ctrl))
                            .bg(rgb(theme::surface()))
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("NOTES"))
                            .child(div().text_size(u(13.)).text_color(rgb(theme::body())).child(notes_text)),
                        &r_panel,
                        r_panel.radii.ctrl,
                    ),
                )
            })
            .when(self.recs_open, |d| {
                let rec_items: Option<Vec<crate::recs::Rec>> = match &self.recs {
                    Some(Ok(list)) if !list.is_empty() => Some(list.iter().take(12).cloned().collect()),
                    _ => None,
                };
                let body: AnyElement = if self.recs_loading {
                    div().text_size(u(12.5)).text_color(rgb(theme::muted())).child("Fetching similar series from AniList…").into_any_element()
                } else if let Some(list) = rec_items {
                    div()
                        .id("recs-scroll")
                        .max_h(u(320.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .children(list.into_iter().enumerate().map(|(ri, r)| {
                            let img_data = (!r.cover_url.is_empty()).then(|| {
                                self.covers.get(&self.cache, Some(Fetch::Thumb), Some(&r.cover_url), |m: &mut MangaView| &mut m.covers, cx)
                            }).flatten();
                            let fmt_lbl = match r.format.as_str() {
                                "MANGA" => "Manga",
                                "ONE_SHOT" => "One-shot",
                                "NOVEL" => "Novel",
                                other => other,
                            };
                            let st_lbl = match r.status.as_str() {
                                "FINISHED" => "Finished",
                                "RELEASING" => "Ongoing",
                                "HIATUS" => "Hiatus",
                                "CANCELLED" => "Cancelled",
                                other => other,
                            };
                            let mut meta_parts: Vec<String> = Vec::new();
                            if !fmt_lbl.is_empty() {
                                meta_parts.push(fmt_lbl.to_string());
                            }
                            if !st_lbl.is_empty() {
                                meta_parts.push(st_lbl.to_string());
                            }
                            if let Some(sc) = r.score {
                                meta_parts.push(format!("{sc}%"));
                            }
                            if r.rating > 0 {
                                meta_parts.push(format!("+{}", r.rating));
                            }
                            let meta = meta_parts.join(" · ");
                            let q = r.title.clone();
                            let site_url = r.site_url.starts_with("https://").then_some(r.site_url);
                            div()
                                .id(("rec", ri))
                                .p(u(6.))
                                .rounded(u(r_panel.radii.btn))
                                .bg(rgb(theme::bg()))
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(u(34.))
                                        .h(u(48.))
                                        .rounded(u(r_panel.radii.badge))
                                        .overflow_hidden()
                                        .bg(rgb(theme::surface()))
                                        .when_some(img_data, |d, pic| d.child(img(pic).size_full().object_fit(ObjectFit::Cover))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().text_size(u(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(r.title))
                                        .when(!meta.is_empty(), |d| {
                                            d.child(mono(div()).truncate().text_size(u(10.5)).text_color(rgb(theme::faint())).child(meta))
                                        }),
                                )
                                .when_some(site_url, |d, url| {
                                    d.child(
                                        div()
                                            .id(("rec-link", ri))
                                            .flex_none()
                                            .size(u(24.))
                                            .rounded(u(r_panel.radii.btn))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(rgb(theme::surface())))
                                            .child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child("↗"))
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Open on AniList".into())).into())
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                cx.open_url(&url);
                                            }),
                                    )
                                })
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(MangaEvent::SearchQuery(q.clone()));
                                }))
                        }))
                        .into_any_element()
                } else {
                    match &self.recs {
                        Some(Ok(_)) => div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No recommendations found on AniList.").into_any_element(),
                        Some(Err(e)) => {
                            let is_privacy = e.contains("Incognito") || e.contains("hidden series");
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(div().flex_1().min_w_0().text_size(u(12.5)).text_color(rgb(theme::accent_text())).child(e.clone()))
                                .when(!is_privacy, |d| {
                                    d.child(
                                        crate::ui::action_button_compact("rec-retry", "Retry", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                            this.recs = None;
                                            this.recs_open = false;
                                            this.toggle_recs(cx);
                                        })),
                                    )
                                })
                                .into_any_element()
                        }
                        None => div().into_any_element(),
                    }
                };
                d.child(
                    crate::ui::apply_surface_rim(
                        div()
                            .w_full()
                            .p(u(12.))
                            .rounded(u(r_panel.radii.ctrl))
                            .bg(rgb(theme::surface()))
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("SIMILAR SERIES · ANILIST"))
                            .child(body),
                        &r_panel,
                        r_panel.radii.ctrl,
                    ),
                )
            })
            .child(self.tracker_links(cx))
            .when(!desc_override_blocks.as_ref().is_some_and(Vec::is_empty) || !self.desc_blocks.is_empty(), |d| {
                let using_override = desc_override_blocks.as_ref().is_some_and(|b| !b.is_empty());
                let effective_blocks = if using_override {
                    desc_override_blocks.as_deref().unwrap_or(&[])
                } else {
                    &self.desc_blocks
                };
                if effective_blocks.is_empty() {
                    return d;
                }
                let raw_desc = if using_override {
                    Some(ov.description.as_str())
                } else {
                    self.manga["description"].as_str()
                };
                // Judged by length, since the real height isn't known until it's drawn
                let long = raw_desc.is_some_and(|t| t.chars().count() > DESC_FOLD_CHARS || t.lines().count() > 4);
                let (open, moves, full) = (self.desc_open, self.desc_moves, self.desc_full.get());
                let text = div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .text_size(u(14.))
                    .line_height(relative(1.55))
                    .text_color(rgb(theme::body()))
                    .child(crate::rich::render_blocks(cx.entity_id().as_u64(), effective_blocks))
                    .child(measure(self.desc_full.clone()));
                if !long {
                    return d.child(text);
                }
                let fold = DESC_FOLD_H.min(if full > 0. { full } else { DESC_FOLD_H });
                let fade = || {
                    div().absolute().bottom_0().left_0().right_0().h(u(48.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(theme::with_alpha(theme::panel_bg(), 0), 0.),
                        gpui::linear_color_stop(rgb(theme::panel_bg()), 1.),
                    ))
                };
                let ease = || Animation::new(std::time::Duration::from_millis(260)).with_easing(gpui::ease_out_quint());
                // Moves only once the full height is known, which it is by the first click
                let moving = moves > 0 && full > fold;
                let (from, to) = if open { (fold, full) } else { (full, fold) };
                let body = div().relative().w_full().overflow_hidden().child(text);
                let body = match (moving, open) {
                    (true, _) => body
                        .child(fade().with_animation(("desc-fade", moves), ease(), move |d, t| d.opacity(if open { 1. - t } else { t })))
                        .with_animation(("desc-fold", moves), ease(), move |d, t| d.h(u(from + (to - from) * t)))
                        .into_any_element(),
                    (false, true) => body.into_any_element(),
                    (false, false) => body.h(u(fold)).child(fade()).into_any_element(),
                };
                let arrow = gpui::svg().path("icons/chevron.svg").flex_none().size(u(14.)).text_color(rgb(theme::faint()));
                let arrow = if moving {
                    arrow
                        .with_animation(("desc-arrow", moves), ease(), move |s, t| {
                            let turn = if open { t } else { 1. - t };
                            s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI * turn)))
                        })
                        .into_any_element()
                } else if open {
                    arrow.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))).into_any_element()
                } else {
                    arrow.into_any_element()
                };
                let toggle = div()
                    .id("desc-more")
                    .pt(u(4.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .cursor_pointer()
                    .text_color(rgb(theme::muted()))
                    .hover(|s| s.text_color(rgb(theme::text())))
                    .child(div().text_size(u(12.)).child(if open { "Show less" } else { "Show more" }))
                    .child(arrow)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.desc_open = !this.desc_open;
                        this.desc_moves += 1;
                        cx.notify();
                    }));
                d.child(div().flex().flex_col().items_center().child(div().w_full().child(body)).child(toggle))
            })
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum DownloadSet {
    Next(usize),
    Unread,
    Bookmarked,
    All,
}

impl DownloadSet {
    // Source order is newest first. Apply the limit after excluding queued and saved chapters.
    fn select(self, len: usize, available: impl Fn(usize) -> Option<(bool, bool)>) -> Vec<usize> {
        let limit = if let Self::Next(n) = self { n } else { usize::MAX };
        (0..len).rev().filter(|&i| available(i).is_some_and(|(read, bookmarked)| match self {
            Self::Next(_) | Self::Unread => !read,
            Self::Bookmarked => bookmarked,
            Self::All => true,
        })).take(limit).collect()
    }
}

/// Hangs a menu under a button at `offset_y`, lined up with its right edge and kept inside the window.
fn below_button(menu: impl IntoElement, offset_y: f32, priority: usize) -> impl IntoElement {
    let menu = gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(menu);
    div().absolute().top(u(offset_y)).right_0().child(gpui::deferred(menu).with_priority(priority))
}

/// Hangs a menu under a left-aligned button at `offset_y` so it opens rightward instead of covering the rail edge.
fn below_button_left(menu: impl IntoElement, offset_y: f32, priority: usize) -> impl IntoElement {
    let menu = gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(menu);
    div().absolute().top(u(offset_y)).left_0().child(gpui::deferred(menu).with_priority(priority))
}

const FILL: std::time::Duration = std::time::Duration::from_millis(550);

/// One icon's colour on its way up or back down
#[derive(Clone, Copy)]
struct Fill {
    over: bool,
    /// Counts hover changes, so each one starts its own animation
    moves: usize,
    from: f32,
    since: std::time::Instant,
}

impl Fill {
    fn target(self) -> f32 {
        if self.over { 1. } else { 0. }
    }

    /// Where the fill is, so turning back midway carries on from there
    fn now(self) -> f32 {
        let t = (self.since.elapsed().as_secs_f32() / FILL.as_secs_f32()).min(1.);
        self.from + (self.target() - self.from) * gpui::ease_in_out(t)
    }
}

/// The colour logo seeping in from all four edges, `fill` of the way to the middle, with a faint wet edge ahead
fn ink(logo: &'static str, fill: f32) -> impl IntoElement {
    const SIZE: f32 = 28.;
    let frame = |depth: f32, strength: f32| {
        let side = SIZE - 2. * depth;
        [(0., 0., SIZE, depth), (0., SIZE - depth, SIZE, depth), (0., depth, depth, side), (SIZE - depth, depth, depth, side)].map(|(x, y, w, h)| {
            // Each strip is a window onto the whole logo, so the strips line up
            div().absolute().left(u(x)).top(u(y)).w(u(w)).h(u(h.max(0.))).overflow_hidden().opacity(strength).child(img(logo).absolute().left(u(-x)).top(u(-y)).size(u(SIZE)).rounded(u(crate::design::resolved().radii.ctrl)))
        })
    };
    let depth = fill * SIZE / 2.;
    let wet = (depth + 3. * (fill * 4.).min(1.)).min(SIZE / 2.);
    div().size_full().relative().when(fill > 0., |d| d.children(frame(wet, 0.35)).children(frame(depth, 1.)))
}

fn measure(into: std::rc::Rc<std::cell::Cell<f32>>) -> impl IntoElement {
    canvas(move |bounds, _, _| into.set(f32::from(bounds.size.height) / crate::zoom()), |_, _, _, _| {}).absolute().size_full()
}

fn mono(d: gpui::Div) -> gpui::Div {
    d.font_family(crate::fonts::mono()).text_size(u(12.))
}

impl Render for MangaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur_row_card = crate::design::resolved().row_card_style;
        if self.zoom_seen != crate::zoom() || self.row_card_seen != cur_row_card {
            self.zoom_seen = crate::zoom();
            self.row_card_seen = cur_row_card;
            self.list.remeasure();
        }
        if self.built != Some(self.data_gen) {
            let mut visible = if self.chosen {
                let mut list = visible_chapters(&self.chapters, &self.hidden);
                if !self.scan_include.is_empty() {
                    list.retain(|c| self.scan_include.contains(crate::store::scanlator(c)));
                }
                list
            } else {
                let saved = self.store.read(cx).get(&self.source.id, self.url());
                let reading = saved.and_then(|s| s.progress.as_ref()).map(|p| p.chapter_url.as_str());
                let none = Default::default();
                let list = crate::store::default_visible_for(&self.source.id, &self.chapters, reading, saved.map_or(&none, |s| &s.marks));
                // The menu ticks the groups that made the list
                let shown: std::collections::HashSet<&str> = list.iter().map(crate::store::scanlator).collect();
                self.hidden = self.groups.iter().map(|(g, _)| g).filter(|g| !shown.contains(g.as_str())).cloned().collect();
                list
            };
            if self.local {
                visible.retain(|c| self.is_ch_downloaded(c));
            }
            let eff_status = self.store.read(cx).effective_status(&self.source.id, self.url(), self.manga["status"].as_i64());
            self.interval = crate::library::forecast::predict_local(eff_status, &visible,
                crate::manga::local_day(crate::store::now_ms())).map(|f| f.interval);
            self.visible = Arc::new(visible);
            let saved = self.store.read(cx).get(&self.source.id, self.url());
            self.read = saved.map_or_else(|| vec![false; self.visible.len()], |s| s.read_flags(&self.visible));
            self.partial = saved.map_or_else(
                || vec![None; self.visible.len()],
                |s| self.visible.iter().map(|c| s.chapter_progress_for(c)).collect(),
            );
            self.bookmarks = saved.map(|s| s.bookmarks.clone()).unwrap_or_default();
            let colliding_filter = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
            let q_fold = crate::text_norm::fold_for_search(&self.query);
            self.rows = (0..self.visible.len())
                .filter(|&i| {
                    if q_fold.is_empty() {
                        return true;
                    }
                    let ch = &self.visible[i];
                    let name = ch["name"].as_str().unwrap_or("");
                    let scan = ch["scanlator"].as_str().unwrap_or("");
                    let src_name = ch["_sourceName"].as_str().unwrap_or("");
                    if crate::text_norm::fold_for_search(name).contains(&q_fold)
                        || crate::text_norm::fold_for_search(scan).contains(&q_fold)
                        || crate::text_norm::fold_for_search(src_name).contains(&q_fold)
                    {
                        return true;
                    }
                    if let Some(n) = crate::chapter_num::chapter_number(ch) {
                        let ch_dot = format!("ch. {n}");
                        let ch_sp = format!("ch {n}");
                        let ch_tight = format!("ch{n}");
                        let bare = format!("{n}");
                        return ch_dot.contains(&q_fold)
                            || ch_sp.contains(&q_fold)
                            || ch_tight.contains(&q_fold)
                            || bare.contains(&q_fold);
                    }
                    false
                })
                .filter(|&i| match self.ch_filter {
                    ChapterFilter::All => true,
                    ChapterFilter::Unread => !self.read.get(i).copied().unwrap_or(false),
                    ChapterFilter::Read => self.read.get(i).copied().unwrap_or(false),
                    ChapterFilter::Bookmarked => {
                        let k = crate::store::chapter_state_key_with(&self.source.id, &self.visible[i], colliding_filter.as_ref());
                        self.bookmarks.contains(k.as_ref())
                    }
                    ChapterFilter::Downloaded => self.is_downloaded(i),
                })
                .collect();
            let (sort_mode, asc, _) = {
                let p = self.store.read(cx).prefs();
                p.library_options.effective_chapter_sort(p.library_options.chapter_sort, p.chapters_oldest_first, &self.source.id, self.url())
            };
            match sort_mode {
                1 => self.rows.sort_by(|&a, &b| {
                    let na = crate::chapter_num::chapter_number(&self.visible[a]).unwrap_or(-1.0);
                    let nb = crate::chapter_num::chapter_number(&self.visible[b]).unwrap_or(-1.0);
                    nb.total_cmp(&na).then_with(|| a.cmp(&b))
                }),
                2 => self.rows.sort_by(|&a, &b| {
                    let da = self.visible[a]["dateUpload"].as_i64().unwrap_or(0);
                    let db = self.visible[b]["dateUpload"].as_i64().unwrap_or(0);
                    db.cmp(&da).then_with(|| a.cmp(&b))
                }),
                3 => self.rows.sort_by(|&a, &b| {
                    let sa = self.visible[a]["name"].as_str().unwrap_or("");
                    let sb = self.visible[b]["name"].as_str().unwrap_or("");
                    crate::chapter_num::natural_cmp(sb, sa).then_with(|| a.cmp(&b))
                }),
                _ => {}
            }
            if asc {
                self.rows.reverse();
            }
            self.built = Some(self.data_gen);
        }
        let mut items = vec![Item::Hero, Item::Bar, Item::Header];
        if self.rows.is_empty() {
            items.push(Item::Empty);
        }
        items.extend((0..self.rows.len()).map(Item::Row));
        let old = self.list.item_count();
        if old == 0 {
            self.list.reset_with_uniform_height(items.len(), u(56.));
        } else if items.len() != old {
            // Only the rows changed, so keep the scroll position.
            self.list.splice(3..old, items.len() - 3);
            // A guess for rows not drawn yet, so the scrollbar knows how long the list is
            self.list = self.list.clone().with_uniform_item_height(u(56.));
        }
        self.list.remeasure_items(0..3.min(items.len()));
        self.items = items;
        let this = cx.entity();
        let menu = self.row_menu(cx);
        let bulk_bar = self.chapter_bulk_bar(cx);
        let big_cover = self.cover_overlay(window, cx);
        let edit_modal = self.edit_open.then(|| {
            let status_opts = [
                (None, "Default"),
                (Some(1), "Ongoing"),
                (Some(2), "Completed"),
                (Some(3), "Licensed"),
                (Some(4), "Finished"),
                (Some(5), "Cancelled"),
                (Some(6), "Hiatus"),
            ];
            let field_lbl = |t: &'static str| mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(t);
            crate::ui::modal_backdrop("edit-ov-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit_open = false;
                    this.ov_pending_cover = None;
                    this.confirm_action = None;
                    this.confirm_task = None;
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell("edit-ov-box", 420.)
                        .max_h(u(640.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Edit series info & notes"))
                        .child(field_lbl("TITLE"))
                        .child(self.ov_title.clone())
                        .child(field_lbl("AUTHOR & ARTIST"))
                        .child(div().flex().gap(u(6.)).child(div().flex_1().child(self.ov_author.clone())).child(div().flex_1().child(self.ov_artist.clone())))
                        .child(field_lbl("GENRES"))
                        .child(self.ov_genre.clone())
                        .child(field_lbl("STATUS"))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(u(4.))
                                .children(status_opts.into_iter().enumerate().map(|(si, (val, lbl))| {
                                    crate::ui::filter_chip_compact(("ov-st", si), lbl, self.ov_status == val).on_click(cx.listener(move |this, _, _, cx| {
                                        this.ov_status = val;
                                        cx.notify();
                                    }))
                                })),
                        )
                        .child(field_lbl("CUSTOM COVER IMAGE PATH"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child(div().flex_1().min_w_0().child(self.ov_cover.clone()))
                                .child(crate::ui::action_button_compact("ov-cover-pick", "Choose…", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_cover_image(cx);
                                })))
                                .child(crate::ui::action_button_compact("ov-cover-clear", "Clear", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.ov_cover.update(cx, |i, cx| i.clear(cx));
                                }))),
                        )
                        .when(self.folder.is_some(), |d| {
                            d.child(field_lbl("LOCAL COMICINFO.XML DATE (YEAR / MONTH / DAY)"))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(div().flex_1().child(self.ov_year.clone()))
                                        .child(div().flex_1().child(self.ov_month.clone()))
                                        .child(div().flex_1().child(self.ov_day.clone()))
                                        .child(crate::ui::action_button_compact("ov-comicinfo-save", "Save XML", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                            this.save_local_comic_info(cx);
                                        }))),
                                )
                        })
                        .when(!self.ov_note.is_empty(), |d| {
                            d.child(div().text_size(u(11.5)).text_color(rgb(theme::accent_text())).child(self.ov_note.clone()))
                        })
                        .child(field_lbl("DESCRIPTION"))
                        .child(div().w_full().min_w_0().flex_none().child(self.ov_desc.clone()))
                        .child(field_lbl("NOTES"))
                        .child(div().w_full().min_w_0().flex_none().child(self.ov_notes.clone()))
                        .child(
                            div()
                                .pt(u(4.))
                                .flex()
                                .justify_between()
                                .gap(u(8.))
                                .child(crate::ui::confirm_button_compact("ov-reset", "Reset", "Confirm reset?", self.confirm_action == Some("ov-reset")).on_click(cx.listener(|this, _, _, cx| {
                                    if this.confirm_action != Some("ov-reset") {
                                        this.arm_confirm("ov-reset", cx);
                                        return;
                                    }
                                    this.confirm_action = None;
                                    this.confirm_task = None;
                                    this.ov_pending_cover = None;
                                    let (src, url) = (this.source.id.clone(), this.url().to_string());
                                    this.store.update(cx, |s, cx| s.set_override(&src, &url, crate::store::SeriesOverride::default(), cx));
                                    this.cover_rev = this.cover_rev.wrapping_add(1);
                                    this.edit_open = false;
                                    cx.notify();
                                })))
                                .child(
                                    div()
                                        .flex()
                                        .gap(u(6.))
                                        .child(crate::ui::action_button_compact("ov-cancel", "Cancel", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                            this.edit_open = false;
                                            this.ov_pending_cover = None;
                                            this.confirm_action = None;
                                            this.confirm_task = None;
                                            cx.notify();
                                        })))
                                        .child(crate::ui::action_button_compact("ov-save", "Save", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.save_override(cx)))),
                                ),
                        ),
                )
        });
        let merge_modal = self.merge_open.then(|| {
            let (ps, pu) = (self.source.id.clone(), self.url().to_string());
            let my_key = crate::store::Series::title_key(&self.display_title(cx));
            let raw_key = crate::store::Series::title_key(self.manga["title"].as_str().unwrap_or_default());
            let my_tracks: Vec<crate::store::Track> = self.store.read(cx)
                .get(&ps, &pu)
                .map(|s| s.tracks.clone())
                .unwrap_or_default();
            let mq = self.merge_search.read(cx).text.trim().to_string();
            let mq_f = crate::text_norm::fold_for_search(&mq);
            let mut candidates: Vec<(bool, String, String, String, String, usize)> = {
                let store = self.store.read(cx);
                let mut matched_keys: std::collections::HashSet<(String, String)> = store
                    .matching_add(&ps, &pu, &my_key, &my_tracks)
                    .into_iter()
                    .map(|s| (s.source.clone(), s.url().to_string()))
                    .collect();
                if !raw_key.is_empty() && raw_key != my_key {
                    for s in store.matching_add(&ps, &pu, &raw_key, &[]) {
                        matched_keys.insert((s.source.clone(), s.url().to_string()));
                    }
                }
                store
                    .all_series()
                    .iter()
                    .filter(|s| s.in_library && !(s.source == ps && s.url() == pu))
                    .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
                    .filter(|s| {
                        let disp = store.display_title(&s.source, s.url(), s.title());
                        mq_f.is_empty()
                            || crate::library::fuzzy_title_hit(disp, &mq)
                            || (disp != s.title() && crate::library::fuzzy_title_hit(s.title(), &mq))
                            || crate::text_norm::fold_for_search(&s.source_name).contains(&mq_f)
                    })
                    .map(|s| {
                        let disp = store.display_title(&s.source, s.url(), s.title());
                        let is_match = matched_keys.contains(&(s.source.clone(), s.url().to_string()));
                        (is_match, s.source.clone(), s.url().to_string(), disp.to_string(), s.source_name.clone(), s.chapters.len())
                    })
                    .collect()
            };
            candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| crate::chapter_num::natural_cmp(&a.3, &b.3)));
            let hidden_n = candidates.len().saturating_sub(60);
            crate::ui::modal_backdrop("merge-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.merge_open = false;
                    this.merge_confirm = None;
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell("merge-box", 420.)
                        .max_h(u(540.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Merge another series"))
                                .child(crate::ui::action_button_compact("merge-close", "Close", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.merge_open = false;
                                    this.merge_confirm = None;
                                    cx.notify();
                                }))),
                        )
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Combines chapters from another library entry into this series."))
                        .child(self.merge_search.clone())
                        .child(
                            div()
                                .id("merge-list")
                                .track_scroll(&self.merge_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(u(4.))
                                .children(candidates.into_iter().take(60).enumerate().map(|(ci, (is_match, src, url, ttl, src_name, ch_n))| {
                                        let key = (src.clone(), url.clone());
                                        let armed = self.merge_confirm.as_ref() == Some(&key);
                                        let r_m = crate::design::resolved();
                                        div()
                                            .id(("merge-cand", ci))
                                            .p(u(8.))
                                            .rounded(u(r_m.radii.ctrl))
                                            .bg(if armed { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                                            .when(r_m.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(if armed && r_m.allows_colored_outer_ring {
                                                    theme::with_alpha(
                                                        theme::accent(),
                                                        (r_m.max_accent_border_alpha * 255.).round() as u8,
                                                    )
                                                } else if armed {
                                                    theme::rim_strong()
                                                } else {
                                                    rgb(theme::rule())
                                                })
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(u(8.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::hover())))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).truncate().child(ttl))
                                                    .child(mono(div()).text_size(u(11.)).text_color(rgb(theme::faint())).child(format!("{src_name} · {ch_n} ch"))),
                                            )
                                            .when(is_match && !armed, |d| d.child(crate::ui::status_pill("Match", crate::ui::StatusTone::Accent)))
                                            .when(armed, |d| d.child(crate::ui::status_pill("Click to merge", crate::ui::StatusTone::Accent)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.merge_confirm.as_ref() != Some(&key) {
                                                    this.arm_merge_confirm(key.clone(), cx);
                                                    return;
                                                }
                                                let (ps, pu) = (this.source.id.clone(), this.url().to_string());
                                                this.store.update(cx, |s, cx| {
                                                    s.merge_series(&ps, &pu, std::slice::from_ref(&key), cx);
                                                });
                                                this.merge_open = false;
                                                this.merge_confirm = None;
                                                this.merge_confirm_task = None;
                                                this.sync_chapters_from_store(cx);
                                                this.changed(cx);
                                            }))
                                            .into_any_element()
                                    })),
                        )
                        .when(hidden_n > 0, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .px(u(8.))
                                    .py(u(4.))
                                    .text_size(u(11.5))
                                    .text_color(rgb(theme::muted()))
                                    .child(format!("{hidden_n} more hidden — type to narrow the list.")),
                            )
                        }),
                )
        });
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let (top_bulk, bot_bulk) = if top_strip { (bulk_bar, None) } else { (None, bulk_bar) };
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
                    .pb(u(if self.select_mode && !top_strip { 76. } else { 24. }))
                    .child(list(self.list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.item(ix, cx))).size_full())
                    .child(if self.store.read(cx).prefs().adaptive_accent {
                        crate::scrollbar::tinted("manga-chapters", self.list.clone(), self.accent_color(cx)).into_any_element()
                    } else {
                        crate::scrollbar::scrollbar("manga-chapters", self.list.clone()).into_any_element()
                    })
                    .children(bot_bulk),
            )
            .children(menu)
            .children(self.tracking.clone())
            .children(edit_modal)
            .children(merge_modal)
            .children(big_cover)
    }
}

/// Converts UTC epoch ms to local civil (year, month, day, hour, minute).
#[cfg(windows)]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // Unix epoch (1970-01-01) in Windows FILETIME 100ns ticks since 1601-01-01.
    if let Some(ticks) = ms.checked_mul(10_000).and_then(|t| t.checked_add(116_444_736_000_000_000))
        && ticks >= 0
    {
        let ticks = ticks as u64;
        let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let mut utc = SYSTEMTIME::default();
        let mut loc = SYSTEMTIME::default();
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).is_ok()
            {
                return (loc.wYear as i64, loc.wMonth as i64, loc.wDay as i64, loc.wHour as i64, loc.wMinute as i64);
            }
        }
    }
    utc_parts(ms)
}

#[cfg(unix)]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1000);
    if let Ok(t) = libc::time_t::try_from(secs) {
        let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
        let ptr = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let tm = unsafe { tm.assume_init() };
            return (
                tm.tm_year as i64 + 1900,
                tm.tm_mon as i64 + 1,
                tm.tm_mday as i64,
                tm.tm_hour as i64,
                tm.tm_min as i64,
            );
        }
    }
    utc_parts(ms)
}

#[cfg(not(any(windows, unix)))]
fn local_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    utc_parts(ms)
}

fn utc_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let secs = ms.div_euclid(1000).rem_euclid(86_400);
    (y, m, d, secs / 3600, (secs % 3600) / 60)
}

/// Epoch milliseconds to YYYY-MM-DD in UTC (for tracker API dates and deterministic formatting).
pub fn ymd_utc(ms: i64) -> String {
    let (y, m, d, _, _) = utc_parts(ms);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Epoch milliseconds to YYYY-MM-DD in the user's local timezone (DST-aware on Windows and Unix).
pub fn ymd(ms: i64) -> String {
    let (y, m, d, _, _) = local_parts(ms);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Local civil day index since 1970-01-01 (Howard Hinnant's days_from_civil).
pub fn local_day(ms: i64) -> i64 {
    let (y, m, d, _, _) = local_parts(ms);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn format_iso_date(iso: &str, fmt: &str) -> String {
    if iso.len() < 10 || !iso.is_ascii() || iso.as_bytes()[4] != b'-' || iso.as_bytes()[7] != b'-' {
        return iso.to_owned();
    }
    let (y, m, d) = (&iso[..4], &iso[5..7], &iso[8..10]);
    match fmt {
        "dmy" => format!("{d}/{m}/{y}"),
        "mdy" => format!("{m}/{d}/{y}"),
        "short" => {
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let name = MONTHS[m.parse::<usize>().unwrap_or(1).clamp(1, 12) - 1];
            let day = d.trim_start_matches('0');
            format!("{} {name} {y}", if day.is_empty() { d } else { day })
        }
        _ => iso.to_owned(),
    }
}

/// Formats a Unix millisecond timestamp in local time, respecting relative-timestamp and date-format prefs.
pub fn format_date(ms: i64, relative: bool, fmt: &str) -> String {
    if relative {
        let now = crate::store::now_ms();
        let diff = now.saturating_sub(ms);
        if (0..30 * 86_400_000).contains(&diff) {
            return crate::store::ago(ms, now);
        }
    }
    format_iso_date(&ymd(ms), fmt)
}

/// Formats local clock time in 12h or 24h style.
pub fn format_clock(ms: i64, mode: &str) -> String {
    let (_, _, _, h, m) = local_parts(ms);
    if mode == "12h" {
        let suffix = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 { 0 => 12, x => x };
        format!("{h12}:{m:02} {suffix}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

/// Shortens chapter names for compact pill buttons while tooltips keep the full title.
fn short_chapter_label(name: &str) -> String {
    let trimmed = name.trim();
    let rest = trimmed
        .strip_prefix("Chapter ")
        .or_else(|| trimmed.strip_prefix("chapter "))
        .or_else(|| trimmed.strip_prefix("Ch. "))
        .or_else(|| trimmed.strip_prefix("ch. "));
    let Some(rest) = rest else {
        return trimmed.to_string();
    };
    let head = rest
        .split_once(" - ")
        .or_else(|| rest.split_once(": "))
        .or_else(|| rest.split_once(" — "))
        .map_or(rest, |(n, _)| n)
        .trim();
    if head.is_empty() {
        trimmed.to_string()
    } else {
        format!("Ch. {head}")
    }
}

fn dl_has(states: &std::collections::HashMap<crate::downloads::JobKey, crate::downloads::State>, source_id: &str, url: &str) -> bool {
    states.contains_key(&(source_id.to_owned(), url.to_owned()))
}

fn scan_downloaded_chapters(
    base: &Source,
    registry: &crate::registry::Registry,
    title: &str,
    chapters: &[Value],
) -> std::collections::HashSet<(String, String)> {
    let mut cache: std::collections::HashMap<String, (std::collections::HashSet<String>, usize)> =
        std::collections::HashMap::new();
    let mut out = std::collections::HashSet::new();
    cache.insert(
        base.id.clone(),
        (crate::downloads::downloaded(base, title), crate::downloads::chapter_budget_for(base, title)),
    );
    for ch in chapters {
        let src = registry.source_for_chapter(base, ch);
        let (files, budget) = cache
            .entry(src.id.clone())
            .or_insert_with(|| (crate::downloads::downloaded(&src, title), crate::downloads::chapter_budget_for(&src, title)));
        if crate::downloads::contains_chapter(files, *budget, ch) {
            out.insert((src.id, crate::downloads::chapter_name(ch)));
        }
    }
    out
}

/// Parses smart chapter range expressions such as `"1-10, 15, 20-, -3"`.
fn parse_chapter_ranges(input: &str) -> Result<Vec<(f64, f64)>, String> {
    let mut out = Vec::new();
    let parse_num = |s: &str| -> Result<f64, String> {
        let t = s.trim();
        let valid_decimal = !t.is_empty()
            && t.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && t.bytes().filter(|&b| b == b'.').count() <= 1
            && t.bytes().any(|b| b.is_ascii_digit());
        if !valid_decimal {
            return Err(format!("Invalid chapter number \"{t}\". Try e.g. 1-10, 15, 20-."));
        }
        let v = t
            .parse::<f64>()
            .map_err(|_| format!("Invalid chapter number \"{t}\". Try e.g. 1-10, 15, 20-."))?;
        if !v.is_finite() {
            return Err("Chapter numbers must be finite.".into());
        }
        Ok(v)
    };
    for raw in input.split(',') {
        let tok = raw.trim().replace(['–', '—'], "-");
        if tok.is_empty() {
            continue;
        }
        if let Some((lhs, rhs)) = tok.split_once('-') {
            let (l, r) = (lhs.trim(), rhs.trim());
            match (l.is_empty(), r.is_empty()) {
                (true, true) => return Err("Use numbers like 1-10, 15, 20-.".into()),
                (true, false) => out.push((f64::NEG_INFINITY, parse_num(r)?)),
                (false, true) => out.push((parse_num(l)?, f64::INFINITY)),
                (false, false) => {
                    let a = parse_num(l)?;
                    let b = parse_num(r)?;
                    out.push((a.min(b), a.max(b)));
                }
            }
        } else if let Some(start) = tok.strip_suffix('+') {
            out.push((parse_num(start)?, f64::INFINITY));
        } else {
            let n = parse_num(&tok)?;
            out.push((n, n));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_smart_chapter_ranges() {
        use super::parse_chapter_ranges;
        let r = parse_chapter_ranges("1-10, 15, 20-").unwrap();
        assert_eq!(r, vec![(1., 10.), (15., 15.), (20., f64::INFINITY)]);
        assert_eq!(
            parse_chapter_ranges("10–1, -3, 4.5, 9+").unwrap(),
            vec![(1., 10.), (f64::NEG_INFINITY, 3.), (4.5, 4.5), (9., f64::INFINITY)]
        );
        assert!(parse_chapter_ranges(" ").unwrap().is_empty());
        assert!(parse_chapter_ranges("abc").is_err());
        assert!(parse_chapter_ranges("-").is_err());
        assert!(parse_chapter_ranges("NaN").is_err());
        assert!(parse_chapter_ranges("--5").is_err());
        assert!(parse_chapter_ranges("10--5").is_err());
        assert!(parse_chapter_ranges("+4").is_err());
        assert!(parse_chapter_ranges("1e3").is_err());
        assert!(parse_chapter_ranges("1-2-3").is_err());
    }
    #[test]
    fn downloads_limit_available_unread_rows_in_reading_order() {
        use super::DownloadSet::*;
        let available = |i| (i != 28 && i != 26).then_some((i == 29, i >= 27));
        for limit in [1, 5, 10, 25] {
            let rows = Next(limit).select(30, available);
            assert_eq!(rows.len(), limit);
            assert_eq!(rows[0], 27);
            assert!(!rows.contains(&26));
        }
        assert_eq!(Bookmarked.select(30, available), [29, 27]);
        assert_eq!(Unread.select(30, available).len(), 27);
        assert_eq!(All.select(30, available).len(), 28);
        assert_eq!(Next(25).select(2, available), [1, 0]);
    }

    #[test]
    fn formats_dates() {
        assert_eq!(super::ymd_utc(0), "1970-01-01");
        assert_eq!(super::ymd_utc(951_782_400_000), "2000-02-29");
        assert_eq!(super::ymd_utc(1_763_337_600_000), "2025-11-17");
        assert_eq!(super::format_iso_date("2025-11-17", ""), "2025-11-17");
        assert_eq!(super::format_iso_date("2025-11-17", "dmy"), "17/11/2025");
        assert_eq!(super::format_iso_date("2025-11-17", "mdy"), "11/17/2025");
        assert_eq!(super::format_iso_date("2025-11-17", "short"), "17 Nov 2025");
        assert_eq!(super::format_iso_date("2025-11", "dmy"), "2025-11");
        assert_eq!(super::format_iso_date("今日は", "short"), "今日は");
        assert_eq!(super::format_iso_date("2025-01-00", "short"), "00 Jan 2025");
        assert_eq!(super::ymd(1_763_337_600_000).len(), 10);
    }

    #[test]
    fn shortens_chapter_button_labels() {
        assert_eq!(super::short_chapter_label("Chapter 27 - Questions and Answers"), "Ch. 27");
        assert_eq!(super::short_chapter_label("Ch. 431: First Clash"), "Ch. 431");
        assert_eq!(super::short_chapter_label("Chapter 12.5 — Side Story"), "Ch. 12.5");
        assert_eq!(super::short_chapter_label("Prologue"), "Prologue");
        assert_eq!(super::short_chapter_label("Episode 4"), "Episode 4");
    }
}

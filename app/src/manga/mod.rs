//! One series: details, then its chapters, in one scrolling list (some series have thousands).
//! Chapters can be searched and filtered by scanlator, which on multi-language sources means by language too.

use crate::scrollbar;
mod actions;
mod chapters;
mod hero;
mod modals;
mod types;
pub use types::MangaEvent;
pub(crate) use chapters::short_chapter_label;
use chapters::{dl_has, parse_chapter_ranges, scan_downloaded_chapters};
use crate::time::format_date;
use types::*;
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
    pub pending_scroll_chapters: bool,
    copied_title: bool,
    copied_title_gen: u64,
    copied_share_gen: u64,
    hero_more_open: bool,
    hero_more_closed: Option<std::time::Instant>,
    ch_sort_menu: bool,
    ch_sort_closed: Option<std::time::Instant>,
    ch_opts_open: bool,
    ch_opts_closed: Option<std::time::Instant>,
    local_sort: Option<(u8, bool)>,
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
    /// The chapter whose actions menu is open (keyed by stable chapter state key), and where.
    row_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    row_menu_scroll: Option<gpui::ListOffset>,
    row_menu_focus: FocusHandle,
    row_menu_idx: Option<usize>,
    row_menu_pending_focus: bool,
    ch_undo: Option<ChapterUndo>,
    ch_undo_task: Option<gpui::Task<()>>,
    ch_undo_seq: u64,
    layout_sig: u64,
    /// The trackers drawer, over the panel while open.
    tracking: Option<Entity<crate::tracking::Tracking>>,
    tracking_sub: Option<Subscription>,
    colliding_urls: Option<std::collections::HashSet<String>>,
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
    dl_scroll: ScrollHandle,
    vp_h: f32,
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
    ov_note: Option<(String, bool)>,
    merge_open: bool,
    merge_search: Entity<TextInput>,
    merge_scroll: ScrollHandle,
    edit_ov_scroll: ScrollHandle,
    recs_scroll: ScrollHandle,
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
    confirm_action: Option<String>,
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
        let default_filter = store.read(cx).prefs().chapter_filter.as_str();
        let ch_filter = if default_filter.is_empty() || default_filter == "All" {
            ChapterFilter::All
        } else {
            ChapterFilter::ALL.into_iter().find(|f| f.label() == default_filter).unwrap_or(ChapterFilter::All)
        };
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
            pending_scroll_chapters: false,
            copied_title: false,
            copied_title_gen: 0,
            copied_share_gen: 0,
            hero_more_open: false,
            hero_more_closed: None,
            ch_sort_menu: false,
            ch_sort_closed: None,
            ch_opts_open: false,
            ch_opts_closed: None,
            local_sort: None,
            search,
            zoom_seen: 0.,
            list: ListState::new(0, ListAlignment::Top, u(800.)),
            items: vec![],
            read: vec![],
            partial: vec![],
            bookmarks: Default::default(),
            row_menu: None,
            row_menu_scroll: None,
            row_menu_focus: cx.focus_handle(),
            row_menu_idx: None,
            row_menu_pending_focus: false,
            ch_undo: None,
            ch_undo_task: None,
            ch_undo_seq: 0,
            layout_sig: 0,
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
            tracking_sub: None,
            colliding_urls: None,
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
            dl_scroll: ScrollHandle::new(),
            vp_h: 720.,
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
            ov_note: None,
            merge_open: false,
            merge_search,
            merge_scroll: ScrollHandle::new(),
            edit_ov_scroll: ScrollHandle::new(),
            recs_scroll: ScrollHandle::new(),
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

}

impl Render for MangaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.vp_h = f32::from(crate::titlebar::viewport(window).height) / crate::zoom().max(0.5);
        if self.row_menu.is_some()
            && let Some(saved_off) = self.row_menu_scroll
            && self.list.logical_scroll_top() != saved_off
        {
            self.row_menu = None;
            self.row_menu_scroll = None;
            self.row_menu_idx = None;
            self.row_menu_pending_focus = false;
            if self.confirm_action.as_deref() == Some("row-dl-del") {
                self.confirm_action = None;
                self.confirm_task = None;
            }
        }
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
            if self.local && self.source.id != crate::local::SOURCE_ID {
                visible.retain(|c| self.is_ch_downloaded(c));
            }
            let eff_status = self.store.read(cx).effective_status(&self.source.id, self.url(), self.manga["status"].as_i64());
            self.interval = crate::library::forecast::predict_local(eff_status, &visible,
                crate::time::local_day(crate::store::now_ms())).map(|f| f.interval);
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
            let (sort_mode, asc, _) = if let Some((lm, la)) = self.local_sort {
                (lm, la, true)
            } else {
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
            self.colliding_urls = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters)
                .map(|set| set.into_iter().map(str::to_owned).collect());
            if !self.selected_urls.is_empty() {
                let colliding_refs: Option<std::collections::HashSet<&str>> = self
                    .colliding_urls
                    .as_ref()
                    .map(|set| set.iter().map(String::as_str).collect());
                let valid_keys: std::collections::HashSet<String> = self
                    .rows
                    .iter()
                    .map(|&i| {
                        crate::store::chapter_state_key_with(
                            &self.source.id,
                            &self.visible[i],
                            colliding_refs.as_ref(),
                        )
                        .into_owned()
                    })
                    .collect();
                self.selected_urls.retain(|k| valid_keys.contains(k));
            }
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
        let layout_sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            self.data_gen.hash(&mut h);
            self.expanded.hash(&mut h);
            self.select_mode.hash(&mut h);
            self.desc_open.hash(&mut h);
            self.desc_full.get().to_bits().hash(&mut h);
            self.recs_open.hash(&mut h);
            self.recs_loading.hash(&mut h);
            self.tags_open.hash(&mut h);
            self.updating.hash(&mut h);
            self.status.hash(&mut h);
            self.copied_share.hash(&mut h);
            self.interval.hash(&mut h);
            self.bookmarks.len().hash(&mut h);
            self.partial.iter().filter(|p| p.is_some()).count().hash(&mut h);
            self.zoom_seen.to_bits().hash(&mut h);
            cur_row_card.hash(&mut h);
            h.finish()
        };
        if layout_sig != self.layout_sig {
            self.layout_sig = layout_sig;
            self.list.remeasure();
        }
        if self.pending_scroll_chapters && items.len() > 2 {
            self.pending_scroll_chapters = false;
            self.list.scroll_to(gpui::ListOffset { item_ix: 2, offset_in_item: gpui::px(0.) });
        }
        self.items = items;
        let this = cx.entity();
        let menu = self.row_menu(window, cx);
        let bulk_bar = self.chapter_bulk_bar(cx);
        let undo_banner = self.chapter_undo_banner(cx);
        let big_cover = self.cover_overlay(window, cx);
        let edit_modal = self.edit_open.then(|| {
            let status_opts = [
                (None, "Default"),
                (Some(1), "Ongoing"),
                (Some(2), "Completed"),
                (Some(3), "Licensed"),
                (Some(4), "Finished"),
                (Some(5), "Canceled"),
                (Some(6), "Hiatus"),
            ];
            let field_lbl = |t: &'static str| mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(t);
            crate::ui::modal_backdrop("edit-ov-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit_open = false;
                    this.ov_pending_cover = None;
                    this.ov_note = None;
                    this.confirm_action = None;
                    this.confirm_task = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .relative()
                        .max_w_full()
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(
                            crate::ui::modal_shell("edit-ov-box", 520.)
                                .max_h(u((self.vp_h - 48.).clamp(320., 760.)))
                                .pr(u(18.))
                                .track_scroll(&self.edit_ov_scroll)
                                .on_click(|_, _, cx| cx.stop_propagation())
                        .child(crate::ui::modal_header(
                            "Edit series info & notes",
                            "edit-ov-close",
                            cx.listener(|this, _, _, cx| {
                                this.edit_open = false;
                                this.ov_pending_cover = None;
                                this.ov_note = None;
                                this.confirm_action = None;
                                this.confirm_task = None;
                                cx.notify();
                            }),
                        ))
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
                                    this.ov_pending_cover = None;
                                    this.ov_note = None;
                                    this.ov_cover.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                }))),
                        )
                        .when(self.folder.is_some(), |d| {
                            d.child(field_lbl("LOCAL COMICINFO.XML DATE (YEAR / MONTH / DAY)"))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(div().flex_1().min_w_0().child(self.ov_year.clone()))
                                        .child(div().flex_1().min_w_0().child(self.ov_month.clone()))
                                        .child(div().flex_1().min_w_0().child(self.ov_day.clone()))
                                        .child(crate::ui::action_button_compact("ov-comicinfo-save", "Save XML", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                            let _ = this.save_local_comic_info(cx);
                                        }))),
                                )
                        })
                        .when_some(self.ov_note.clone(), |d, (msg, is_err)| {
                            d.child(div().text_size(u(11.5)).text_color(rgb(if is_err { theme::danger_text() } else { theme::accent_text() })).child(msg))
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
                                .child(crate::ui::confirm_button_compact("ov-reset", "Reset", "Confirm reset?", self.confirm_action.as_deref() == Some("ov-reset")).on_click(cx.listener(|this, _, _, cx| {
                                    if this.confirm_action.as_deref() != Some("ov-reset") {
                                        this.arm_confirm("ov-reset".into(), cx);
                                        return;
                                    }
                                    this.confirm_action = None;
                                    this.confirm_task = None;
                                    this.ov_pending_cover = None;
                                    this.ov_note = None;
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
                                            this.ov_note = None;
                                            this.confirm_action = None;
                                            this.confirm_task = None;
                                            cx.notify();
                                        })))
                                        .child(crate::ui::action_button_compact("ov-save", "Save", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.save_override(cx)))),
                                ),
                        ),
                        )
                        .child(crate::scrollbar("manga-edit-ov", self.edit_ov_scroll.clone())),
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
                    this.merge_confirm_task = None;
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell_frame("merge-box", 420.)
                        .max_h(u(540.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(crate::ui::modal_header(
                            "Merge another series",
                            "merge-close",
                            cx.listener(|this, _, _, cx| {
                                this.merge_open = false;
                                this.merge_confirm = None;
                                this.merge_confirm_task = None;
                                cx.notify();
                            }),
                        ))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Combines chapters from another library entry into this series."))
                        .child(self.merge_search.clone())
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("merge-list")
                                        .track_scroll(&self.merge_scroll)
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .pr(u(14.))
                                        .flex()
                                        .flex_col()
                                        .gap(u(4.))
                                        .when(candidates.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .py(u(20.))
                                                    .flex()
                                                    .justify_center()
                                                    .text_size(u(12.5))
                                                    .text_color(rgb(theme::muted()))
                                                    .child("No matching library series to merge."),
                                            )
                                        })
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
                                                    .child(mono(div()).truncate().text_size(u(11.)).text_color(rgb(theme::faint())).child(format!("{src_name} · {ch_n} ch"))),
                                            )
                                            .when(is_match && !armed, |d| d.child(crate::ui::status_pill("Match", crate::ui::StatusTone::Accent)))
                                            .when(armed, |d| d.child(crate::ui::status_pill(crate::ui::confirm_label("merge"), crate::ui::StatusTone::Accent)))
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
                                .child(crate::scrollbar("manga-merge", self.merge_scroll.clone())),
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
                        })
                        .child(
                            div()
                                .flex_none()
                                .pt(u(6.))
                                .flex()
                                .justify_end()
                                .child(crate::ui::action_button_compact("merge-cancel", "Cancel", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                    this.merge_open = false;
                                    this.merge_confirm = None;
                                    this.merge_confirm_task = None;
                                    cx.notify();
                                }))),
                        ),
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
                    .pb(u(if self.select_mode && !top_strip { if self.expanded { 78. } else { 122. } } else { 24. }))
                    .child(list(self.list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.item(ix, cx))).size_full())
                    .child(if self.store.read(cx).prefs().adaptive_accent {
                        crate::scrollbar::tinted("manga-chapters", self.list.clone(), self.accent_color(cx)).into_any_element()
                    } else {
                        crate::scrollbar::scrollbar("manga-chapters", self.list.clone()).into_any_element()
                    })
                    .children(bot_bulk)
                    .children(undo_banner),
            )
            .children(menu)
            .children(self.tracking.clone())
            .children(edit_modal)
            .children(merge_modal)
            .children(big_cover)
    }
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
            let rows = Next(limit).select(30, false, available);
            assert_eq!(rows.len(), limit);
            assert_eq!(rows[0], 27);
            assert!(!rows.contains(&26));
        }
        assert_eq!(Bookmarked.select(30, false, available), [29, 27]);
        assert_eq!(Unread.select(30, false, available).len(), 27);
        assert_eq!(All.select(30, false, available).len(), 28);
        assert_eq!(Next(25).select(2, false, available), [1, 0]);
        assert_eq!(Next(2).select(30, true, available), [0, 1]);
    }

    #[test]
    fn shortens_chapter_button_labels() {
        assert_eq!(super::short_chapter_label("Chapter 27 - Questions and Answers"), "Ch. 27");
        assert_eq!(super::short_chapter_label("Ch. 431: First Clash"), "Ch. 431");
        assert_eq!(super::short_chapter_label("Chapter 12.5 — Side Story"), "Ch. 12.5");
        assert_eq!(super::short_chapter_label("Prologue"), "Prologue");
        assert_eq!(super::short_chapter_label("Episode 4"), "Episode 4");
    }

    #[test]
    fn format_chapter_label_preserves_subtitles_when_numbered() {
        use super::chapters::format_chapter_label;
        use serde_json::json;
        assert_eq!(format_chapter_label(&json!({"name": "Chapter 136 - S4 start"}), true), "Ch. 136 · S4 start");
        assert_eq!(format_chapter_label(&json!({"name": "Ch. 200: The Beginning"}), true), "Ch. 200 · The Beginning");
        assert_eq!(format_chapter_label(&json!({"name": "Chapter 42"}), true), "Ch. 42");
        assert_eq!(format_chapter_label(&json!({"name": "Chapter 136 - S4 start"}), false), "Chapter 136 - S4 start");
    }
}

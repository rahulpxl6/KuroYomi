//! One search across every source you browse, each source's first page as a row of covers.

use crate::browse::OpenManga;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover, mark_in_library};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::store::Store;
use crate::{Source, theme, u, ui};
use gpui::{
    ScrollHandle,
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder, rgb,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use serde_json::{Value, json};

const PAD: f32 = crate::ui::PAGE_PAD;
const CARD: f32 = 120.;
const CARD_GAP: f32 = 14.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentType {
    All,
    Manga,
    Manhwa,
    Manhua,
    Comics,
}

impl ContentType {
    const ALL: [ContentType; 5] = [Self::All, Self::Manga, Self::Manhwa, Self::Manhua, Self::Comics];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All types",
            Self::Manga => "Manga",
            Self::Manhwa => "Manhwa",
            Self::Manhua => "Manhua",
            Self::Comics => "Comics",
        }
    }
}

/// Best-effort content-type classifier from genre tags and explicit source-name hints.
/// Explicit origin types take precedence over format tags (`Webtoon`/`Long Strip`), and bare
/// `"comic"` in source names is ignored so manga sites like `ComicK` or `Comic Walker` aren't misclassified.
fn classify_content_type(manga: &Value, source_name: &str) -> Option<ContentType> {
    let mut tags: Vec<String> = Vec::new();
    match &manga["genre"] {
        Value::Array(arr) => {
            for v in arr {
                if let Some(s) = v.as_str() {
                    tags.push(s.trim().to_ascii_lowercase());
                }
            }
        }
        Value::String(s) => {
            for part in s.split(',') {
                let p = part.trim().to_ascii_lowercase();
                if !p.is_empty() {
                    tags.push(p);
                }
            }
        }
        _ => {}
    }
    let has_exact = |labels: &[&str]| tags.iter().any(|t| labels.contains(&t.as_str()));
    if has_exact(&["manhwa", "korean", "korean comic"]) {
        return Some(ContentType::Manhwa);
    }
    if has_exact(&["manhua", "chinese", "chinese comic"]) {
        return Some(ContentType::Manhua);
    }
    if has_exact(&["manga", "doujinshi", "4-koma", "yonkoma", "josei", "seinen", "shounen", "shoujo", "shonen", "shojo"]) {
        return Some(ContentType::Manga);
    }
    if has_exact(&["comic", "comics", "western comic", "western comics", "graphic novel", "bande dessinée", "bande dessinee", "franco-belgian"]) {
        return Some(ContentType::Comics);
    }
    if has_exact(&["webtoon", "long strip"]) {
        return Some(ContentType::Manhwa);
    }
    let sn = source_name.to_ascii_lowercase();
    if sn.contains("manhwa") || sn.contains("webtoon") {
        return Some(ContentType::Manhwa);
    }
    if sn.contains("manhua") {
        return Some(ContentType::Manhua);
    }
    None
}

enum Results {
    Loading,
    Found(Vec<Value>),
    Failed(String),
}

pub struct GlobalSearch {
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    pub input: Entity<TextInput>,
    query: String,
    rows: Vec<(Source, Results)>,
    /// Held here so the position survives the reader covering this screen
    scroll: ScrollHandle,
    shelves: Vec<ScrollHandle>,
    src_menu_scroll: ScrollHandle,
    src_menu_filter: Entity<TextInput>,
    src_menu_idx: usize,
    v_band: Cell<(usize, usize)>,
    h_bands: Vec<Cell<(usize, usize)>>,
    h_edges: Vec<Cell<(bool, bool)>>,
    /// The arrow slide running on each row
    slides: HashMap<usize, Task<()>>,
    covers: Covers,
    /// Bumped per search so late answers from the last one are dropped.
    generation: u64,
    recent: Vec<String>,
    merged_keys: HashSet<(String, String)>,
    pinned_only: bool,
    single_source: Option<String>,
    source_menu_open: bool,
    has_results: bool,
    content_type: ContentType,
    _subs: Vec<Subscription>,
}

/// Asks for one source's own page with the same search, which loads every result
pub struct SeeAll {
    pub source_id: String,
    pub query: String,
}

impl EventEmitter<OpenManga> for GlobalSearch {}
impl EventEmitter<SeeAll> for GlobalSearch {}

fn should_record_global_search(incognito: bool, query: &str) -> bool {
    !incognito && !query.trim().is_empty()
}

impl GlobalSearch {
    fn build_merged_keys(store: &Store) -> HashSet<(String, String)> {
        let mut keys = HashSet::new();
        for (primary, list) in &store.prefs().library_options.merged_sources {
            if list.is_empty() {
                continue;
            }
            if let Some((src, url)) = primary.split_once('\u{1}') {
                keys.insert((src.to_string(), url.to_string()));
            }
            for m in list {
                keys.insert((m.source.clone(), m.url.clone()));
            }
        }
        keys
    }

    fn sync_scope(&mut self, cx: &mut Context<Self>) {
        let reg = self.registry.read(cx);
        if !reg.ready {
            return;
        }
        let store = self.store.read(cx);
        let browsable = reg.browsable(store);
        let mut changed = false;
        if let Some(ref sid) = self.single_source
            && !browsable.iter().any(|s| &s.id == sid)
        {
            self.single_source = None;
            changed = true;
        }
        if self.pinned_only {
            let pinned = &store.prefs().pinned;
            if !browsable.iter().any(|s| pinned.contains(&s.pkg)) {
                self.pinned_only = false;
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.source_menu_open {
            self.source_menu_open = false;
            cx.notify();
            return true;
        }
        false
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.focus(window, cx));
    }

    fn cancel_search(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        for (_, res) in &mut self.rows {
            if matches!(res, Results::Loading) {
                *res = Results::Failed("Canceled".into());
            }
        }
        cx.notify();
    }

    fn clear_results(&mut self) {
        self.generation += 1;
        self.query.clear();
        self.rows.clear();
        self.shelves.clear();
        self.h_bands.clear();
        self.h_edges.clear();
        self.slides.clear();
        self.scroll.set_offset(Default::default());
        self.v_band.set((0, 0));
        self.source_menu_open = false;
        self.content_type = ContentType::All;
    }

    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("Search every source…", cx));
        let src_menu_filter = cx.new(|cx| {
            let mut t = TextInput::new("Filter sources…", cx);
            t.icon = false;
            t.compact = true;
            t
        });
        let subs = vec![
            cx.observe(&src_menu_filter, |this, _, cx| {
                this.src_menu_idx = 0;
                this.src_menu_scroll.set_offset(Default::default());
                cx.notify();
            }),
            cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Submit) {
                    return;
                }
                let q = input.read(cx).text.trim().to_string();
                this.search(q, cx);
            }),
            cx.subscribe(&input, |this, _, _: &crate::input::InputCleared, cx| {
                this.clear_results();
                cx.notify();
            }),
            cx.observe(&registry, |this, _, cx| {
                this.sync_scope(cx);
                cx.notify();
            }),
            cx.observe(&store, |this, store, cx| {
                let st = store.read(cx);
                this.recent = st.prefs().library_options.recent_global_searches.clone();
                this.merged_keys = Self::build_merged_keys(st);
                this.sync_scope(cx);
                cx.notify();
            }),
        ];
        let (recent, merged_keys) = {
            let st = store.read(cx);
            (st.prefs().library_options.recent_global_searches.clone(), Self::build_merged_keys(st))
        };
        GlobalSearch {
            registry,
            store,
            cache,
            input,
            query: String::new(),
            rows: vec![],
            scroll: ScrollHandle::new(),
            shelves: vec![],
            src_menu_scroll: ScrollHandle::new(),
            src_menu_filter,
            src_menu_idx: 0,
            v_band: Cell::new((0, 0)),
            h_bands: vec![],
            h_edges: vec![],
            slides: Default::default(),
            covers: Covers::default(),
            generation: 0,
            recent,
            merged_keys,
            pinned_only: false,
            single_source: None,
            source_menu_open: false,
            has_results: false,
            content_type: ContentType::All,
            _subs: subs,
        }
    }

    pub fn search(&mut self, query: String, cx: &mut Context<Self>) {
        let query = query.trim().to_string();
        if query.is_empty() {
            self.input.update(cx, |i, cx| i.set_text(String::new(), cx));
            self.clear_results();
            cx.notify();
            return;
        }
        self.input.update(cx, |i, cx| i.set_text(query.clone(), cx));
        if should_record_global_search(self.store.read(cx).prefs().incognito, &query) {
            let saved_recent = {
                let mut next = self.store.read(cx).prefs().library_options.recent_global_searches.clone();
                next.retain(|r| r != &query);
                next.insert(0, query.clone());
                next.truncate(8);
                next
            };
            self.recent = saved_recent.clone();
            self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.library_options.recent_global_searches = saved_recent));
        }
        self.query = query.clone();
        self.generation += 1;
        let generation = self.generation;
        let (sources, cleared_single, cleared_pinned) = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            let browsable = registry.browsable(store);
            let pinned = &store.prefs().pinned;
            let mut cleared_single = false;
            let mut cleared_pinned = false;
            let mut out: Vec<Source> = if let Some(ref sid) = self.single_source {
                if browsable.iter().any(|b| &b.id == sid) {
                    registry.source(sid).into_iter().collect()
                } else {
                    if registry.ready {
                        cleared_single = true;
                    }
                    Vec::new()
                }
            } else {
                browsable
                    .iter()
                    .filter(|s| !self.pinned_only || pinned.contains(&s.pkg))
                    .filter_map(|s| registry.source(&s.id))
                    .collect()
            };
            if out.is_empty() && self.pinned_only && self.single_source.is_none() {
                if registry.ready {
                    cleared_pinned = true;
                }
                out = browsable.iter().filter_map(|s| registry.source(&s.id)).collect();
            }
            (out, cleared_single, cleared_pinned)
        };
        if cleared_single {
            self.single_source = None;
        }
        if cleared_pinned {
            self.pinned_only = false;
        }
        self.rows = sources.iter().map(|s| (s.clone(), Results::Loading)).collect();
        self.scroll = ScrollHandle::new();
        self.v_band.set((0, 0));
        self.shelves = sources.iter().map(|_| ScrollHandle::new()).collect();
        self.h_bands = sources.iter().map(|_| Cell::new((0, 0))).collect();
        self.h_edges = sources.iter().map(|_| Cell::new((false, true))).collect();
        self.slides.clear();
        self.source_menu_open = false;
        // Bounded concurrency (5 workers) so large extension sets don't spike memory or get rate-limited.
        let queue = std::sync::Arc::new(std::sync::Mutex::new(
            sources.into_iter().enumerate().collect::<std::collections::VecDeque<_>>(),
        ));
        let workers = queue.lock().unwrap_or_else(|e| e.into_inner()).len().min(5);
        for _ in 0..workers {
            let queue = queue.clone();
            let query = query.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    let next = {
                        let Ok(mut q) = queue.lock() else { break };
                        q.pop_front()
                    };
                    let Some((i, source)) = next else { break };
                    let stale = this.read_with(cx, |this, _| this.generation != generation).unwrap_or(true);
                    if stale {
                        break;
                    }
                    let result = if source.id == crate::local::SOURCE_ID {
                        let dir = this.read_with(cx, |this, cx| this.store.read(cx).local_dir()).ok();
                        let Some(dir) = dir else { continue };
                        let q = query.to_lowercase();
                        let mangas = cx.background_executor().spawn(async move {
                            crate::local::list_series(&dir).into_iter()
                                .filter(|m| m["title"].as_str().unwrap_or_default().to_lowercase().contains(&q))
                                .collect::<Vec<_>>()
                        }).await;
                        Ok(json!({ "mangas": mangas }))
                    } else {
                        source.call(cx, "search", json!({ "page": 1, "query": query })).await
                    };
                    let _ = this.update(cx, |this, cx| {
                        if this.generation != generation {
                            return;
                        }
                        this.rows[i].1 = match result {
                            Ok(v) => Results::Found(v["mangas"].as_array().cloned().unwrap_or_default()),
                            Err(e) => Results::Failed(e),
                        };
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn retry_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((source, res)) = self.rows.get_mut(i) else { return };
        let source = source.clone();
        let query = self.query.clone();
        if query.trim().is_empty() {
            return;
        }
        let generation = self.generation;
        *res = Results::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = if source.id == crate::local::SOURCE_ID {
                let dir = this.read_with(cx, |this, cx| this.store.read(cx).local_dir()).ok();
                let Some(dir) = dir else { return };
                let q = query.to_lowercase();
                let mangas = cx.background_executor().spawn(async move {
                    crate::local::list_series(&dir)
                        .into_iter()
                        .filter(|m| m["title"].as_str().unwrap_or_default().to_lowercase().contains(&q))
                        .collect::<Vec<_>>()
                }).await;
                Ok(json!({ "mangas": mangas }))
            } else {
                source.call(cx, "search", json!({ "page": 1, "query": query })).await
            };
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation || i >= this.rows.len() {
                    return;
                }
                this.rows[i].1 = match result {
                    Ok(v) => Results::Found(v["mangas"].as_array().cloned().unwrap_or_default()),
                    Err(e) => Results::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn page(&mut self, i: usize, dir: i32, cx: &mut Context<Self>) {
        let Some(handle) = self.shelves.get(i).cloned() else { return };
        if let Some(slide) = crate::library::page_shelf(handle, dir, cx) {
            self.slides.insert(i, slide);
        }
    }

    fn row(&mut self, i: usize, near_vertical: bool, view_w: f32, r: &crate::design::ResolvedDesign, cx: &mut Context<Self>) -> AnyElement {
        let source = self.rows[i].0.clone();
        let label = if source.lang.is_empty() || source.lang.eq_ignore_ascii_case("en") {
            source.name.clone()
        } else {
            format!("{} · {}", source.name, crate::registry::lang_label(&source.lang))
        };
        let cover_w = ui::series_card_cover_w(CARD, r);
        let cover_h = cover_w * CARD_H / CARD_W;
        let scrim = r.families.cards == crate::design::Variant::C;
        let framed = matches!(r.families.cards, crate::design::Variant::B | crate::design::Variant::D);
        let divider_a = r.families.cards == crate::design::Variant::A;
        let art_rad = if matches!(r.families.cards, crate::design::Variant::A | crate::design::Variant::B | crate::design::Variant::D) {
            r.radii.ctrl
        } else {
            r.radii.card
        };
        let ct = self.content_type;
        let body: AnyElement = match &self.rows[i].1 {
            Results::Loading => div()
                .flex()
                .gap(u(CARD_GAP))
                .overflow_hidden()
                .children((0..5).map(|_| {
                    div()
                        .flex_none()
                        .w(u(cover_w))
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(div().w(u(cover_w)).h(u(cover_h)).rounded(u(art_rad)).bg(rgb(theme::surface())))
                        .child(div().w(u(cover_w * 0.78)).h(u(12.)).rounded(u(3.)).bg(rgb(theme::surface())))
                }))
                .into_any_element(),
            Results::Failed(e) => {
                let err_txt = e.clone();
                let is_cancel = err_txt == "Canceled";
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        div()
                            .text_size(u(13.))
                            .text_color(rgb(if is_cancel { theme::muted() } else { theme::danger_text() }))
                            .child(err_txt),
                    )
                    .child(
                        ui::action_button_compact(
                            SharedString::from(format!("gs-retry-{}", source.id)),
                            "Retry",
                            ui::ButtonTone::Secondary,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.retry_row(i, cx))),
                    )
                    .into_any_element()
            }
            Results::Found(list) if list.is_empty() => div().text_size(u(13.)).text_color(rgb(theme::faint())).child("Nothing found").into_any_element(),
            Results::Found(list) => {
                let matching: Vec<usize> = list
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| ct == ContentType::All || classify_content_type(m, &source.name) == Some(ct))
                    .map(|(j, _)| j)
                    .collect();
                if matching.is_empty() {
                    return div().into_any_element();
                }
                struct CardMeta {
                    j: usize,
                    url: Option<String>,
                    murl: String,
                    raw_title: String,
                }
                let metas: Vec<CardMeta> = matching
                    .into_iter()
                    .map(|j| {
                        let m = &list[j];
                        CardMeta {
                            j,
                            url: m["thumbnailUrl"].as_str().map(str::to_string),
                            murl: m["url"].as_str().unwrap_or_default().to_string(),
                            raw_title: m["title"].as_str().unwrap_or("Untitled").to_string(),
                        }
                    })
                    .collect();
                let shelf_x = (-f32::from(self.shelves[i].offset().x) / crate::zoom()).max(0.);
                let stride = CARD + CARD_GAP;
                let h_first = (shelf_x / stride).floor() as usize;
                let h_vis = ((view_w / stride).ceil() as usize).max(4);
                let h_lo = h_first.saturating_sub(4);
                let h_hi = h_first + h_vis + 8;
                self.h_bands[i].set((h_lo, h_hi));
                let cards: Vec<AnyElement> = metas
                    .into_iter()
                    .enumerate()
                    .map(|(pos, meta)| {
                        let (in_lib, is_merged, title, ov_cov, ov_gen) = {
                            let st = self.store.read(cx);
                            let in_lib = st.in_visible_library(crate::store::Area::Library, &source.id, &meta.murl);
                            let title = if in_lib {
                                st.display_title(&source.id, &meta.murl, &meta.raw_title).to_string()
                            } else {
                                meta.raw_title
                            };
                            let ov_cov = in_lib.then(|| st.override_cover(&source.id, &meta.murl)).flatten();
                            let ov_gen = st.overrides_gen();
                            let is_merged = in_lib && self.merged_keys.contains(&(source.id.clone(), meta.murl.clone()));
                            (in_lib, is_merged, title, ov_cov, ov_gen)
                        };
                        let ov_key = ov_cov.as_ref().map(|p| format!("ovcover:{ov_gen}:{}", p.display()));
                        let image = if near_vertical && pos >= h_lo && pos <= h_hi {
                            if let (Some(path), Some(key)) = (ov_cov, ov_key.as_deref()) {
                                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(key), |g: &mut GlobalSearch| &mut g.covers, cx)
                            } else {
                                self.covers.get(&self.cache, Some(Fetch::Cover(source.clone())), meta.url.as_deref(), |g: &mut GlobalSearch| &mut g.covers, cx)
                            }
                        } else if let Some(key) = ov_key.as_deref() {
                            self.covers.peek(&self.cache, Some(key), cx)
                        } else {
                            self.covers.peek(&self.cache, meta.url.as_deref(), cx)
                        };
                        let j = meta.j;
                        let title_tip: SharedString = title.clone().into();
                        let scrim_el = scrim.then(|| {
                            div()
                                .absolute()
                                .inset_0()
                                .child(crate::ui::cover_scrim_overlay())
                                .flex()
                                .flex_col()
                                .justify_end()
                                .p(u(8.))
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(u(12.))
                                        .line_height(u(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .text_color(rgb(crate::ui::COVER_SCRIM_TEXT))
                                        .child(title.clone()),
                                )
                        });
                        let cover_el = div()
                            .relative()
                            .w(u(cover_w))
                            .rounded(u(art_rad))
                            .overflow_hidden()
                            .child(mark_in_library(cover(image, &title, cover_w, cover_h, 0), in_lib))
                            .children(scrim_el)
                            .when(is_merged, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(u(8.))
                                        .right(u(8.))
                                        .h(u(22.))
                                        .px(u(6.))
                                        .rounded(u(r.status_badge_radius.min(4.)))
                                        .bg(theme::with_alpha(theme::accent(), 0xE6))
                                        .flex()
                                        .items_center()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(9.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(theme::on(theme::accent())))
                                        .child("MERGED"),
                                )
                            });
                        ui::series_card_frame(SharedString::from(format!("g-{}-{}", source.id, if meta.murl.is_empty() { j.to_string() } else { meta.murl.clone() })), r)
                            .w(u(CARD))
                            .flex_none()
                            .cursor_pointer()
                            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
                            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                if let Some((s, Results::Found(items))) = this.rows.get(i)
                                    && let Some(m) = items.get(j)
                                {
                                    crate::menu::show(s.clone(), m.clone(), None, ev.position, cx);
                                }
                            }))
                            .child(cover_el)
                            .when(!scrim, |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .px(u(if framed { 2. } else { 0. }))
                                        .when(divider_a && r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.pt(u(6.)).border_t_1().border_color(rgb(theme::rule()))
                                        })
                                        .when(divider_a && r.edge_style == crate::design::EdgeStyle::SolidFill, |d| {
                                            d.pt(u(6.))
                                        })
                                        .text_size(u(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(title),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some((s, Results::Found(items))) = this.rows.get(i)
                                    && let Some(m) = items.get(j)
                                {
                                    cx.emit(OpenManga { source: s.clone(), manga: m.clone() });
                                }
                            }))
                            .into_any_element()
                    })
                    .collect();
                let card_count = cards.len();
                let group = SharedString::from(format!("g-shelf-{}", source.id));
                let stride_total = (card_count as f32 * (CARD + CARD_GAP) - CARD_GAP).max(0.);
                let fits_viewport = stride_total <= (view_w - PAD * 2.).max(0.);
                let (can_left, can_right) = if fits_viewport {
                    (false, false)
                } else {
                    self.h_edges.get(i).map(Cell::get).unwrap_or((false, card_count >= 3))
                };
                let arrow = |dir: i32| {
                    let left = dir < 0;
                    let id = SharedString::from(format!("g-arrow-{}-{dir}", source.id));
                    crate::library::shelf_arrow(id, if left { "‹" } else { "›" }, left, group.clone(), cx.listener(move |this, _, _, cx| {
                        this.page(i, dir, cx);
                        cx.stop_propagation();
                    }))
                    // Centred on the cover, leaving the title below it out
                    .h(u(cover_h))
                };
                let (back, on) = (arrow(-1), arrow(1));
                div()
                    .relative()
                    .flex()
                    .group(group.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("g-row-{}", source.id)))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(u(CARD_GAP))
                            .overflow_x_scroll()
                            .restrict_scroll_to_axis()
                            .track_scroll(&self.shelves[i])
                            .on_scroll(cx.listener(move |this, _, window, cx| {
                                let Some(handle) = this.shelves.get(i) else { return };
                                let vp_w = (crate::content_width(window) / crate::zoom() - PAD * 2.).max(200.);
                                let sx = (-f32::from(handle.offset().x) / crate::zoom()).max(0.);
                                let max_x = f32::from(handle.max_offset().x) / crate::zoom();
                                let edges = (sx > 2., max_x > 2. && sx < max_x - 2.);
                                let hf = (sx / stride).floor() as usize;
                                let hv = ((vp_w / stride).ceil() as usize).max(4);
                                let next = (hf.saturating_sub(4), hf + hv + 8);
                                let mut dirty = false;
                                if let Some(ec) = this.h_edges.get(i)
                                    && ec.get() != edges
                                {
                                    ec.set(edges);
                                    dirty = true;
                                }
                                if let Some(cell) = this.h_bands.get(i)
                                    && cell.get() != next
                                {
                                    cell.set(next);
                                    dirty = true;
                                }
                                if dirty {
                                    cx.notify();
                                }
                            }))
                            .pb(u(6.))
                            .children(cards),
                    )
                    .when(can_right, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h(u(cover_h))
                                .w(u(34.))
                                .bg(gpui::linear_gradient(
                                    90.,
                                    gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0x00), 0.),
                                    gpui::linear_color_stop(theme::with_alpha(theme::bg(), 0xE6), 1.),
                                )),
                        )
                    })
                    .when(can_left, |d| d.child(back))
                    .when(can_right, |d| d.child(on))
                    .into_any_element()
            }
        };
        let see_all = matches!(&self.rows[i].1, Results::Found(l) if !l.is_empty()).then(|| {
            let (source_id, query) = (source.id.clone(), self.query.clone());
            div()
                .id(SharedString::from(format!("g-all-{}", source.id)))
                .cursor_pointer()
                .text_color(rgb(theme::accent_text()))
                .hover(|s| s.text_color(rgb(theme::text())))
                .child(div().flex().items_center().gap(u(3.)).child("See all").child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(theme::accent_text())).with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2)))))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(SeeAll { source_id: source_id.clone(), query: query.clone() })))
        });
        div()
            .pt(u(24.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(div().flex().gap(u(14.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::muted())).child(label.to_uppercase()).children(see_all))
            .child(body)
            .into_any_element()
    }
}

impl Render for GlobalSearch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let r_design = crate::design::resolved();
        let done = self.rows.iter().filter(|(_, r)| !matches!(r, Results::Loading)).count();
        let failed_count = self.rows.iter().filter(|(_, r)| matches!(r, Results::Failed(e) if e != "Canceled")).count();
        let loading_count = self.rows.len().saturating_sub(done);
        let streaming = loading_count > 0;
        let src_word = |n: usize| if n == 1 { "source" } else { "sources" };
        let note = if self.query.is_empty() {
            String::new()
        } else if streaming {
            format!("“{}” · {done} of {} {}", self.query, self.rows.len(), src_word(self.rows.len()))
        } else if failed_count > 0 {
            format!("“{}” · {} {} · {failed_count} failed", self.query, self.rows.len(), src_word(self.rows.len()))
        } else {
            format!("“{}” · {} {}", self.query, self.rows.len(), src_word(self.rows.len()))
        };
        let mut type_counts = [0usize; 5];
        let mut untagged_items = 0usize;
        for (src, res) in &self.rows {
            if let Results::Found(list) = res {
                for m in list {
                    type_counts[0] += 1;
                    match classify_content_type(m, &src.name) {
                        Some(ContentType::Manga) => type_counts[1] += 1,
                        Some(ContentType::Manhwa) => type_counts[2] += 1,
                        Some(ContentType::Manhua) => type_counts[3] += 1,
                        Some(ContentType::Comics) => type_counts[4] += 1,
                        Some(ContentType::All) | None => untagged_items += 1,
                    }
                }
            }
        }
        let ct = self.content_type;
        // Keep stable row order while streaming so rows don't jump under the cursor; sort once done.
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if self.has_results || ct != ContentType::All {
            order.retain(|&i| match &self.rows[i].1 {
                Results::Found(list) => list
                    .iter()
                    .any(|m| ct == ContentType::All || classify_content_type(m, &self.rows[i].0.name) == Some(ct)),
                Results::Loading => false,
                Results::Failed(_) => false,
            });
        }
        if !streaming {
            order.sort_by_key(|&i| match &self.rows[i].1 {
                Results::Found(l) if !l.is_empty() => 0,
                Results::Loading => 1,
                _ => 2,
            });
        }
        let vp = window.viewport_size();
        let view_h = f32::from(vp.height) / crate::zoom();
        let view_w = (crate::content_width(window) / crate::zoom()).max(280.);
        let scroll_y = (-f32::from(self.scroll.offset().y) / crate::zoom()).max(0.);
        let cover_w = ui::series_card_cover_w(CARD, &r_design);
        let cover_h = cover_w * CARD_H / CARD_W;
        let ps = r_design.density_pad_scale;
        let card_row_h = cover_h
            + match r_design.families.cards {
                crate::design::Variant::C => 56.,
                crate::design::Variant::A => 56. + (8. * ps).round() + 7. + 36.,
                crate::design::Variant::B => 92. + (18. * ps).round(),
                crate::design::Variant::D => 94. + (18. * ps).round(),
                crate::design::Variant::Current => 90. + (8. * ps).round(),
            };
        let header_wrap_pad = if view_w < 720. {
            80.
        } else if view_w < 920. {
            40.
        } else {
            0.
        };
        let recent_h = if !self.recent.is_empty() && !self.query.is_empty() {
            if view_w < 780. { 72. } else { 42. }
        } else {
            0.
        };
        let type_h = if !self.query.is_empty() {
            if view_w < 760. { 68. } else { 40. }
        } else {
            0.
        };
        let fail_h = if !streaming && (self.has_results || ct != ContentType::All) && failed_count > 0 {
            26.
        } else {
            0.
        };
        let header_offset = 148.
            + header_wrap_pad
            + if streaming { 34. } else { 0. }
            + recent_h
            + type_h
            + fail_h;
        let mut cursor = header_offset;
        let mut row_ranges: Vec<(f32, f32)> = Vec::with_capacity(order.len());
        for &i in &order {
            let h = match &self.rows[i].1 {
                Results::Loading => cover_h + 50.,
                Results::Failed(_) => 68.,
                Results::Found(l) if l.is_empty() => 68.,
                Results::Found(_) => card_row_h,
            };
            row_ranges.push((cursor, cursor + h));
            cursor += h;
        }
        let v_margin = 460.;
        let win_lo = (scroll_y - v_margin).max(0.);
        let win_hi = scroll_y + view_h + v_margin;
        let mut band_lo = usize::MAX;
        let mut band_hi = 0usize;
        for (pos, &(r_top, r_bot)) in row_ranges.iter().enumerate() {
            if r_bot >= win_lo && r_top <= win_hi {
                band_lo = band_lo.min(pos);
                band_hi = band_hi.max(pos);
            }
        }
        if band_lo == usize::MAX {
            band_lo = 0;
            band_hi = 0;
        }
        self.v_band.set((band_lo, band_hi));
        let rows: Vec<AnyElement> = order
            .into_iter()
            .enumerate()
            .map(|(pos, i)| {
                let (r_top, r_bot) = row_ranges[pos];
                let near = r_bot >= win_lo && r_top <= win_hi;
                self.row(i, near, view_w, &r_design, cx)
            })
            .collect();
        let recent = self.recent.clone();
        let (total_sources, pinned_count, all_src_list) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let all = reg.browsable(store);
            let p = all.iter().filter(|s| store.prefs().pinned.contains(&s.pkg)).count();
            let list: Vec<(String, String, String)> = all.iter().map(|s| (s.id.clone(), s.name.clone(), s.lang.clone())).collect();
            (all.len(), p, list)
        };
        let effective_pinned_only = self.pinned_only && pinned_count > 0;
        let single_name = self
            .single_source
            .as_deref()
            .and_then(|id| all_src_list.iter().find(|(sid, _, _)| sid == id).map(|(_, n, _)| n.clone()));
        let single_label = single_name.clone().unwrap_or_else(|| "One source".into());
        let src_count = all_src_list.len();
        let active_menu_idx = self.src_menu_idx.min(src_count.saturating_sub(1));
        let mut name_counts: HashMap<String, usize> = HashMap::new();
        for (_, sname, _) in &all_src_list {
            *name_counts.entry(sname.to_ascii_lowercase()).or_default() += 1;
        }
        let src_list_for_kbd = all_src_list.clone();
        let src_picker = div()
            .relative()
            .child(
                crate::catalog::chip("gs-scope-one", single_label, self.single_source.is_some())
                    .gap(u(4.))
                    .child(
                        gpui::svg()
                            .path("icons/chevron.svg")
                            .flex_none()
                            .size(u(11.))
                            .text_color(rgb(if self.single_source.is_some() { theme::accent_text() } else { theme::muted() })),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.source_menu_open = !this.source_menu_open;
                        this.src_menu_idx = 0;
                        cx.notify();
                    })),
            )
            .when(self.source_menu_open, |d| {
                const SRC_MENU_ROW_H: f32 = 28.;
                const SRC_MENU_STRIDE: f32 = 30.;
                let r_gs = crate::design::resolved();
                let needle = self.src_menu_filter.read(cx).text.trim().to_lowercase();
                let filtered_menu_srcs: Vec<(String, String, String)> = all_src_list
                    .into_iter()
                    .filter(|(_, sname, slang)| {
                        needle.is_empty()
                            || sname.to_lowercase().contains(&needle)
                            || crate::registry::lang_label(slang).to_lowercase().contains(&needle)
                    })
                    .collect();
                let menu_inner = div()
                    .id("gs-src-menu")
                    .w(u(240.))
                    .max_h(u(260.))
                    .overflow_y_scroll()
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.src_menu_scroll)
                    .p(u(5.))
                    .pr(u(5. + crate::ui::dynamic_scroll_gutter(f32::from(self.src_menu_scroll.max_offset().y))))
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .when(filtered_menu_srcs.is_empty(), |d| {
                        d.child(div().px(u(10.)).py(u(8.)).text_size(u(12.)).text_color(rgb(theme::muted())).child("No matching sources."))
                    })
                    .children(filtered_menu_srcs.into_iter().enumerate().map(|(oi, (sid, sname, slang))| {
                        let on = self.single_source.as_deref() == Some(sid.as_str());
                        let kbd_hi = oi == active_menu_idx;
                        let dup_name = name_counts.get(&sname.to_ascii_lowercase()).copied().unwrap_or(0) > 1;
                        let disp = if !slang.is_empty() && (dup_name || !slang.eq_ignore_ascii_case("en")) {
                            format!("{sname} · {}", crate::registry::lang_label(&slang))
                        } else {
                            sname
                        };
                        let tip: SharedString = disp.clone().into();
                        let opt_id = SharedString::from(format!("gs-src-opt-{sid}"));
                        div()
                            .id(opt_id)
                            .h(u(SRC_MENU_ROW_H))
                            .flex()
                            .items_center()
                            .min_w_0()
                            .px(u(10.))
                            .rounded(u(r_gs.radii.btn))
                            .text_size(u(12.5))
                            .cursor_pointer()
                            .text_color(rgb(if on { theme::accent_text() } else { theme::body() }))
                            .when(on || kbd_hi, |d| d.bg(rgb(theme::hover())))
                            .hover(|s| s.bg(rgb(theme::hover())))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                            .child(div().min_w_0().truncate().child(disp))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let still_valid = {
                                    let reg = this.registry.read(cx);
                                    reg.browsable(this.store.read(cx)).iter().any(|s| s.id == sid)
                                };
                                this.source_menu_open = false;
                                this.src_menu_filter.update(cx, |t, cx| t.set_text(String::new(), cx));
                                if still_valid {
                                    this.single_source = Some(sid.clone());
                                    this.pinned_only = false;
                                    let q = this.query.clone();
                                    if !q.is_empty() {
                                        this.search(q, cx);
                                        return;
                                    }
                                }
                                cx.notify();
                            }))
                    }));
                let _ = SRC_MENU_STRIDE;
                let menu = crate::ui::apply_overlay_rim_stateful(
                    div()
                        .id("gs-src-menu-wrap")
                        .relative()
                        .mt(u(4.))
                        .w(u(240.))
                        .rounded(u(r_gs.radii.ctrl))
                        .bg(rgb(theme::surface()))
                        .shadow_lg()
                        .overflow_hidden()
                        .occlude(),
                    &r_gs,
                )
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .child(div().p(u(6.)).border_b_1().border_color(rgb(theme::rule())).child(self.src_menu_filter.clone()))
                    .child(div().relative().child(menu_inner).child(crate::scrollbar("gs-src-menu-scroll", self.src_menu_scroll.clone())));
                d.child(div().absolute().left_0().top(u(34.)).child(gpui::deferred(gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(3)))
            });
        let scope_chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(crate::catalog::chip("gs-scope-all", format!("All · {total_sources}"), !effective_pinned_only && self.single_source.is_none()).on_click(cx.listener(|this, _, _, cx| {
                this.pinned_only = false;
                this.single_source = None;
                this.source_menu_open = false;
                let q = this.query.clone();
                if !q.is_empty() {
                    this.search(q, cx);
                } else {
                    cx.notify();
                }
            })))
            .when(pinned_count > 0, |d| {
                d.child(crate::catalog::chip("gs-scope-pinned", format!("Pinned · {pinned_count}"), effective_pinned_only && self.single_source.is_none()).on_click(cx.listener(|this, _, _, cx| {
                    this.pinned_only = true;
                    this.single_source = None;
                    this.source_menu_open = false;
                    let q = this.query.clone();
                    if !q.is_empty() {
                        this.search(q, cx);
                    } else {
                        cx.notify();
                    }
                })))
            })
            .child(src_picker);
        let type_chips = (!self.query.is_empty()).then(|| {
            div()
                .pt(u(10.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(6.))
                .children(ContentType::ALL.into_iter().enumerate().map(|(ti, kind)| {
                    let count = type_counts[ti];
                    let lbl = if type_counts[0] > 0 && (kind == ContentType::All || count > 0) {
                        format!("{} · {count}", kind.label())
                    } else {
                        kind.label().to_string()
                    };
                    let zero_dim = type_counts[0] > 0 && kind != ContentType::All && count == 0 && ct != kind;
                    crate::catalog::chip(SharedString::from(format!("gs-type-{}", kind.label())), lbl, ct == kind)
                        .when(zero_dim, |c| c.opacity(0.45))
                        .on_click(cx.listener(move |this, _, _, cx| {
                        this.content_type = kind;
                        this.scroll.set_offset(Default::default());
                        this.v_band.set((0, 0));
                        for s in &this.shelves {
                            s.set_offset(Default::default());
                        }
                        for b in &this.h_bands {
                            b.set((0, 0));
                        }
                        cx.notify();
                    }))
                }))
                .when(ct != ContentType::All && untagged_items > 0, |d| {
                    d.child(
                        div()
                            .pl(u(6.))
                            .text_size(u(11.5))
                            .text_color(rgb(theme::faint()))
                            .child(format!("{untagged_items} untagged {} hidden", if untagged_items == 1 { "result" } else { "results" })),
                    )
                })
        });
        let page = div()
            .id("global-search")
            .size_full()
            .overflow_y_scroll()
            // Without this a sideways swipe over a row also moves the page up and down
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(move |this, _, window, cx| {
                let mut dirty = false;
                if this.source_menu_open {
                    this.source_menu_open = false;
                    dirty = true;
                }
                let vh = f32::from(window.viewport_size().height) / crate::zoom();
                let sy = (-f32::from(this.scroll.offset().y) / crate::zoom()).max(0.);
                let w_lo = (sy - v_margin).max(0.);
                let w_hi = sy + vh + v_margin;
                let mut n_lo = usize::MAX;
                let mut n_hi = 0usize;
                for (pos, &(rt, rb)) in row_ranges.iter().enumerate() {
                    if rb >= w_lo && rt <= w_hi {
                        n_lo = n_lo.min(pos);
                        n_hi = n_hi.max(pos);
                    }
                }
                if n_lo == usize::MAX {
                    n_lo = 0;
                    n_hi = 0;
                }
                if this.v_band.get() != (n_lo, n_hi) {
                    this.v_band.set((n_lo, n_hi));
                    dirty = true;
                }
                if dirty {
                    cx.notify();
                }
            }))
            .px(u(PAD))
            .pt(u(ui::TOP_PAD))
            .pb(u(40.))
            .child(ui::page_header_bar(
                "Global search",
                None,
                Some(SharedString::from(note)).filter(|s| !s.is_empty()),
                vec![div().w(u(320.)).max_w_full().child(self.input.clone()).into_any_element()],
            ))
            .child(
                div()
                    .pt(u(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(scope_chips)
                    .child(crate::catalog::chip("gs-has-results", "Has results", self.has_results).on_click(cx.listener(|this, _, _, cx| {
                        this.has_results = !this.has_results;
                        this.scroll.set_offset(Default::default());
                        this.v_band.set((0, 0));
                        for s in &this.shelves {
                            s.set_offset(Default::default());
                        }
                        for b in &this.h_bands {
                            b.set((0, 0));
                        }
                        cx.notify();
                    }))),
            )
            .when(streaming, |d| {
                let pct = if self.rows.is_empty() { 0. } else { (done as f32 / self.rows.len() as f32).clamp(0., 1.) };
                d.child(
                    div()
                        .pt(u(10.))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(div().flex_1().min_w_0().child(ui::progress_bar(pct, theme::accent())))
                        .child(
                            div()
                                .flex_none()
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.5))
                                .text_color(rgb(theme::muted()))
                                .child(if failed_count > 0 {
                                    format!("{done}/{} · {failed_count} failed", self.rows.len())
                                } else {
                                    format!("{done}/{}", self.rows.len())
                                }),
                        )
                        .child(
                            ui::action_button_compact("gs-cancel-search", "Cancel", ui::ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_search(cx))),
                        ),
                )
            })
            .when(!streaming && (self.has_results || ct != ContentType::All) && failed_count > 0, |d| {
                let hint = match (self.has_results, ct != ContentType::All) {
                    (true, true) => "turn off Has results and select All types to see details.",
                    (true, false) => "turn off Has results to see details.",
                    (false, true) => "select All types to see details.",
                    (false, false) => "",
                };
                d.child(
                    div()
                        .pt(u(8.))
                        .text_size(u(12.))
                        .text_color(rgb(theme::danger_text()))
                        .child(format!("{failed_count} {} failed — {hint}", src_word(failed_count))),
                )
            })
            .when(!recent.is_empty() && !self.query.is_empty(), |d| {
                d.child(
                    div()
                        .pt(u(12.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .children(recent.clone().into_iter().map(|rq| {
                            let q_click = rq.clone();
                            crate::catalog::chip(SharedString::from(format!("g-recent-rq-{rq}")), rq, self.query == q_click).on_click(cx.listener(move |this, _, _, cx| this.search(q_click.clone(), cx)))
                        }))
                        .child(
                            ui::action_button_compact("g-recent-clear", "Clear", ui::ButtonTone::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.recent.clear();
                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.library_options.recent_global_searches.clear()));
                                    cx.notify();
                                })),
                        ),
                )
            })
            .children(type_chips)
            .when(self.query.is_empty(), |d| {
                let target_label = if let Some(name) = single_name {
                    name
                } else if effective_pinned_only {
                    format!("{pinned_count} pinned {}", src_word(pinned_count))
                } else {
                    format!("{total_sources} enabled {}", src_word(total_sources))
                };
                let recent_block = (!recent.is_empty()).then(|| {
                    div()
                        .pt(u(4.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(u(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .child(ui::section_label("RECENT SEARCHES", None))
                                .child(
                                    ui::action_button_compact("g-hero-recent-clear", "Clear", ui::ButtonTone::Ghost)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.recent.clear();
                                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.library_options.recent_global_searches.clear()));
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_center()
                                .gap(u(6.))
                                .children(recent.into_iter().map(|rq| {
                                    let q_click = rq.clone();
                                    crate::catalog::chip(SharedString::from(format!("g-hero-rq-{rq}")), rq, false).on_click(cx.listener(move |this, _, _, cx| this.search(q_click.clone(), cx)))
                                })),
                        )
                        .into_any_element()
                });
                let actions = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        ui::action_button("global-empty-browse", "Browse sources", ui::ButtonTone::Secondary).on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::ShowBrowse), cx);
                        }),
                    )
                    .children(recent_block)
                    .into_any_element();
                d.child(ui::empty_state(
                    "icons/search.svg",
                    "Search across your sources",
                    format!("Type a title above and press Enter to query {target_label} simultaneously."),
                    Some(actions),
                ))
            })
            .when((self.has_results || ct != ContentType::All) && !self.query.is_empty() && rows.is_empty(), |d| {
                let (title, message) = if streaming {
                    ("Searching sources", "Waiting for installed sources to respond.")
                } else if ct != ContentType::All {
                    ("No matching results", "No results matched this content type. Select All types to inspect every result.")
                } else {
                    ("No results found", "Turn off Has results to see source details or try another search.")
                };
                let reset_btn = (!streaming).then(|| {
                    ui::action_button("gs-reset-filters", "Reset filters", ui::ButtonTone::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.has_results = false;
                            this.content_type = ContentType::All;
                            cx.notify();
                        }))
                        .into_any_element()
                });
                d.child(ui::empty_state("icons/search.svg", title, message, reset_btn))
            })
            .children(rows);
        div()
            .relative()
            .size_full()
            .capture_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                if !this.source_menu_open {
                    return;
                }
                let needle = this.src_menu_filter.read(cx).text.trim().to_lowercase();
                let filtered_kbd: Vec<(String, String, String)> = src_list_for_kbd
                    .iter()
                    .filter(|(_, sname, slang)| {
                        needle.is_empty()
                            || sname.to_lowercase().contains(&needle)
                            || crate::registry::lang_label(slang).to_lowercase().contains(&needle)
                    })
                    .cloned()
                    .collect();
                if filtered_kbd.is_empty() {
                    return;
                }
                let z = crate::zoom().max(0.1);
                match ev.keystroke.key.as_str() {
                    "down" => {
                        this.src_menu_idx = (this.src_menu_idx.min(filtered_kbd.len() - 1) + 1).min(filtered_kbd.len() - 1);
                        let row_y = this.src_menu_idx as f32 * 30.;
                        let cur_y = (-f32::from(this.src_menu_scroll.offset().y) / z).max(0.);
                        if row_y + 30. > cur_y + 250. {
                            this.src_menu_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-(row_y + 30. - 250.) * z)));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        this.src_menu_idx = this.src_menu_idx.min(filtered_kbd.len() - 1).saturating_sub(1);
                        let row_y = this.src_menu_idx as f32 * 30.;
                        let cur_y = (-f32::from(this.src_menu_scroll.offset().y) / z).max(0.);
                        if row_y < cur_y {
                            this.src_menu_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-row_y * z)));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" => {
                        if let Some((sid, _, _)) = filtered_kbd.get(this.src_menu_idx) {
                            this.source_menu_open = false;
                            this.src_menu_filter.update(cx, |t, cx| t.set_text(String::new(), cx));
                            this.single_source = Some(sid.clone());
                            this.pinned_only = false;
                            let q = this.query.clone();
                            if !q.is_empty() {
                                this.search(q, cx);
                            } else {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }))
            .child(page)
            .when(self.source_menu_open, |d| {
                d.child(
                    div()
                        .id("gs-src-backdrop")
                        .absolute()
                        .inset_0()
                        .block_mouse_except_scroll()
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            this.source_menu_open = false;
                            cx.notify();
                        }))
                        .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                            this.source_menu_open = false;
                            cx.notify();
                        })),
                )
            })
            .child(crate::scrollbar("global-scroll", self.scroll.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incognito_and_blank_queries_are_not_recorded() {
        assert!(!should_record_global_search(true, "Solo Leveling"));
        assert!(!should_record_global_search(false, "   "));
        assert!(should_record_global_search(false, "Solo Leveling"));
    }

    #[test]
    fn classify_content_type_reads_genres_and_hints_honestly() {
        assert_eq!(classify_content_type(&json!({ "genre": ["Action", "Manhwa"] }), "MangaDex"), Some(ContentType::Manhwa));
        assert_eq!(classify_content_type(&json!({ "genre": "Fantasy, Long Strip" }), "Any"), Some(ContentType::Manhwa));
        assert_eq!(classify_content_type(&json!({ "genre": ["Manhua", "Long Strip"] }), "Any"), Some(ContentType::Manhua));
        assert_eq!(classify_content_type(&json!({ "genre": ["Manga", "Webtoon"] }), "Any"), Some(ContentType::Manga));
        assert_eq!(classify_content_type(&json!({ "genre": "Martial Arts, Manhua" }), "Any"), Some(ContentType::Manhua));
        assert_eq!(classify_content_type(&json!({ "genre": ["Graphic Novel", "Action"] }), "Any"), Some(ContentType::Comics));
        assert_eq!(classify_content_type(&json!({ "genre": ["Seinen", "Drama"] }), "Any"), Some(ContentType::Manga));
        assert_eq!(classify_content_type(&json!({ "genre": ["Tragicomic", "Western Fantasy"] }), "Any"), None);
        assert_eq!(classify_content_type(&json!({}), "Webtoon Hub"), Some(ContentType::Manhwa));
        assert_eq!(classify_content_type(&json!({}), "ComicK"), None);
        assert_eq!(classify_content_type(&json!({}), "MangaDex"), None);
    }
}

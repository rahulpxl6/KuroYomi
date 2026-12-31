//! One source's popular, latest or search results as a cover grid that only builds the rows on screen.

use crate::u;
use crate::ui;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover, grid, mark_in_library};
use crate::filters::{self, Path};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::segmented::Segmented;
use crate::registry::Registry;
use crate::store::Store;
use crate::{Source, theme};
use gpui::{
    UniformListScrollHandle,
    Animation, AnimationExt, AppContext,
    Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, rgb, uniform_list,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::Range;

const GAP: f32 = 24.;
const PAD: f32 = crate::ui::PAGE_PAD;

pub struct OpenManga {
    pub source: Source,
    pub manga: Value,
}

pub struct OpenSourceSettings(pub String);
pub struct BackToSources;

#[derive(Clone, Copy, PartialEq)]
enum Listing {
    Popular,
    Latest,
    Search,
}

pub struct Browse {
    /// Held here so the position survives the reader covering this screen
    grid: UniformListScrollHandle,
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    pub search: Entity<TextInput>,
    listing_switch: Segmented,
    /// What each option in the switch stands for, since Latest and Search come and go.
    listings: Vec<Listing>,
    source: Option<Source>,
    listing: Listing,
    query: String,
    mangas: Vec<Value>,
    visible: Vec<usize>,
    covers: Covers,
    page: u32,
    has_next: bool,
    loading: bool,
    failed: bool,
    /// Bumped on a source or listing change so stale pages get dropped.
    generation: u64,
    /// Bumped on every `load_filters` call so late filter RPCs never overwrite a newer source.
    filters_gen: u64,
    /// Set when a saved preset is applied while `load_filters` is in flight so defaults don't clobber it.
    filters_preset_applied: bool,
    /// True once `load_filters` received a valid JSON array for the current source (even `[]`).
    filters_loaded: bool,
    filters_error: Option<String>,
    status: SharedString,
    card_w: f32,
    /// The source's filters, their starting values, and the text fields among them.
    filters: Vec<Value>,
    filter_defaults: Vec<Value>,
    filter_inputs: HashMap<Path, Entity<TextInput>>,
    filter_input_subs: Vec<Subscription>,
    filters_open: bool,
    filters_scroll: gpui::ScrollHandle,
    saved_open: bool,
    saved_scroll: gpui::ScrollHandle,
    save_name: Entity<TextInput>,
    confirm_del_preset: Option<(i64, std::time::Instant)>,
    confirm_del_preset_task: Option<gpui::Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<OpenManga> for Browse {}
impl EventEmitter<OpenSourceSettings> for Browse {}
impl EventEmitter<BackToSources> for Browse {}

impl Browse {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search this source…", cx));
        let listing_switch = Segmented::new(&["Popular", "Latest"], 0);
        let subs = vec![
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Submit) || this.filters_open || this.saved_open {
                    return;
                }
                this.query = input.read(cx).text.trim().to_string();
                let live_texts: HashMap<Path, String> = this
                    .filter_inputs
                    .iter()
                    .map(|(&p, i)| (p, i.read(cx).text.clone()))
                    .collect();
                let has_filters = filters::changed_with_inputs(&this.filters, &this.filter_defaults, &live_texts) > 0;
                let listing = if this.query.is_empty() && !has_filters { Listing::Popular } else { Listing::Search };
                this.show(listing, cx);
            }),
            cx.subscribe(&search, |this, _, _: &crate::input::InputCleared, cx| {
                this.query.clear();
                if this.listing == Listing::Search {
                    let live_texts: HashMap<Path, String> = this
                        .filter_inputs
                        .iter()
                        .map(|(&p, i)| (p, i.read(cx).text.clone()))
                        .collect();
                    let has_filters = filters::changed_with_inputs(&this.filters, &this.filter_defaults, &live_texts) > 0;
                    this.show(if has_filters { Listing::Search } else { Listing::Popular }, cx);
                } else {
                    cx.notify();
                }
            }),
            // Pick a source once extensions load, or when the current one disappears.
            cx.observe(&registry, |this, _, cx| this.check_source(cx)),
            cx.observe(&store, |this, _, cx| {
                this.check_source(cx);
                this.filter_library(cx);
            }),
        ];
        let save_name = cx.new(|cx| {
            let mut t = TextInput::new("Preset name…", cx);
            t.icon = false;
            t
        });
        let mut subs = subs;
        subs.push(cx.subscribe(&save_name, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.save_search_preset(cx);
            }
        }));
        Browse {
            filters_scroll: Default::default(),
            saved_open: false,
            saved_scroll: Default::default(),
            save_name,
            confirm_del_preset: None,
            confirm_del_preset_task: None,
            grid: UniformListScrollHandle::new(),
            registry,
            store,
            cache,
            search,
            listing_switch,
            listings: vec![Listing::Popular, Listing::Latest],
            source: None,
            listing: Listing::Popular,
            query: String::new(),
            mangas: vec![],
            visible: vec![],
            covers: Covers::default(),
            page: 0,
            has_next: false,
            loading: false,
            failed: false,
            generation: 0,
            filters_gen: 0,
            filters_preset_applied: false,
            filters_loaded: false,
            filters_error: None,
            status: "".into(),
            card_w: CARD_W,
            filters: vec![],
            filter_defaults: vec![],
            filter_inputs: HashMap::new(),
            filter_input_subs: Vec::new(),
            filters_open: false,
            _subs: subs,
        }
    }

    fn check_source(&mut self, cx: &mut Context<Self>) {
        let r = self.registry.read(cx);
        let list = r.browsable(self.store.read(cx));
        let gone = self.source.as_ref().is_some_and(|s| !list.iter().any(|b| b.id == s.id));
        if gone || self.source.is_none() {
            // NANO_DEMO_SOURCE=<name> starts on that source (debug builds only).
            let wanted = if cfg!(debug_assertions) { std::env::var("NANO_DEMO_SOURCE").ok() } else { None };
            let first = list
                .iter()
                .find(|s| wanted.as_deref() == Some(s.name.as_str()))
                .or(list.iter().find(|s| s.lang.eq_ignore_ascii_case("en")))
                .or(list.first())
                .and_then(|s| r.source(&s.id));
            if wanted.is_some() && first.as_ref().is_some_and(|f| Some(f.name.as_str()) != wanted.as_deref()) && !r.ready {
                return; // wait until every extension has loaded
            }
            if first.is_some() || gone {
                self.forget_search(cx);
                self.source = first;
                self.load_filters(cx);
                self.show(Listing::Popular, cx);
            }
        }
        cx.notify();
    }

    pub fn source_id(&self) -> Option<&str> {
        self.source.as_ref().map(|s| s.id.as_str())
    }

    pub fn source_name(&self) -> Option<&str> {
        self.source.as_ref().map(|s| s.name.as_str())
    }

    /// A search belongs to the source it was typed into
    fn forget_search(&mut self, cx: &mut Context<Self>) {
        self.query.clear();
        self.search.update(cx, |s, cx| s.clear(cx));
    }

    fn remember_source(&self, id: &str, cx: &mut Context<Self>) {
        let prefs = self.store.read(cx).prefs();
        if self.source.is_none() || prefs.incognito || prefs.library_options.recent_sources.first().is_some_and(|s| s == id) {
            return;
        }
        self.store.update(cx, |store, cx| store.edit_view(cx, |p| {
            let recent = &mut p.library_options.recent_sources;
            recent.retain(|s| s != id);
            recent.insert(0, id.into());
            recent.truncate(3);
        }));
    }

    fn source_supports_latest(registry: &Registry, id: &str) -> bool {
        source_supports_latest_in(&registry.sources, id)
    }

    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        let same_source = self.source_id() == Some(id);
        if !same_source {
            self.forget_search(cx);
        }
        let (next, supports_latest) = {
            let r = self.registry.read(cx);
            (r.source(id), Self::source_supports_latest(r, id))
        };
        self.source = next;
        self.remember_source(id, cx);
        if !same_source || !self.filters_loaded {
            self.load_filters(cx);
        }
        let listing = match self.listing {
            Listing::Search if self.query.is_empty() => Listing::Popular,
            Listing::Latest if !supports_latest => Listing::Popular,
            other => other,
        };
        self.show(listing, cx);
    }

    pub fn select_latest(&mut self, id: &str, cx: &mut Context<Self>) {
        let (next, supports_latest) = {
            let r = self.registry.read(cx);
            (r.source(id), Self::source_supports_latest(r, id))
        };
        let Some(next) = next else {
            return;
        };
        self.forget_search(cx);
        self.source = Some(next);
        self.remember_source(id, cx);
        self.load_filters(cx);
        self.show(if supports_latest { Listing::Latest } else { Listing::Popular }, cx);
    }

    /// Opens a source already searching, as See all does from the search of every source
    pub fn search_for(&mut self, id: &str, query: String, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_text(query.clone(), cx));
        self.query = query;
        self.source = self.registry.read(cx).source(id);
        self.remember_source(id, cx);
        self.load_filters(cx);
        self.show(Listing::Search, cx);
    }

    /// Searches before the filters arrive just go out unfiltered.
    fn load_filters(&mut self, cx: &mut Context<Self>) {
        self.filters_gen = self.filters_gen.wrapping_add(1);
        let fgen = self.filters_gen;
        self.filters_preset_applied = false;
        self.filters_loaded = false;
        self.filters_error = None;
        self.filters.clear();
        self.filter_defaults.clear();
        self.filter_inputs.clear();
        self.filter_input_subs.clear();
        self.filters_open = false;
        self.saved_open = false;
        self.confirm_del_preset = None;
        self.confirm_del_preset_task = None;
        self.filters_scroll.set_offset(Default::default());
        self.saved_scroll.set_offset(Default::default());
        let Some(source) = self.source.clone() else { return };
        if source.id == crate::local::SOURCE_ID {
            self.filters_loaded = true;
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "filters", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                if this.filters_gen != fgen || this.source.as_ref().map(|s| &s.id) != Some(&source.id) {
                    return; // switched source meanwhile
                }
                match result {
                    Ok(Value::Array(list)) => {
                        this.filters_loaded = true;
                        this.filters_error = None;
                        this.filter_defaults = list.clone();
                        if !this.filters_preset_applied {
                            let (inputs, subs) = filters::text_inputs(&list, cx);
                            this.filter_inputs = inputs;
                            this.filter_input_subs = subs;
                            this.filters = list;
                        }
                    }
                    Ok(_) => {
                        this.filters_loaded = true;
                        this.filters_error = None;
                    }
                    Err(e) => {
                        tracing::warn!(target: "browse", "filters for {}: {e}", source.name);
                        this.filters_error = Some(format!("Couldn't load source filters: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Closes any open Browse drawer while preserving unsubmitted filter text.
    pub(crate) fn has_open_drawer(&self) -> bool {
        self.filters_open || self.saved_open
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.filters_open {
            self.sync_filter_texts(cx);
            self.filters_open = false;
            cx.notify();
            return true;
        }
        if self.saved_open {
            self.sync_filter_texts(cx);
            self.saved_open = false;
            cx.notify();
            return true;
        }
        false
    }

    fn save_search_preset(&mut self, cx: &mut Context<Self>) {
        let Some(src) = self.source.as_ref().map(|s| s.id.clone()) else { return };
        self.sync_filter_texts(cx);
        let name = self.save_name.read(cx).text.trim().to_string();
        let name = if name.is_empty() {
            if self.query.is_empty() { "Preset".into() } else { self.query.clone() }
        } else {
            name
        };
        let q = self.query.clone();
        let fjson = serde_json::to_string(&self.filters).unwrap_or_else(|_| "[]".into());
        self.store.update(cx, |s, cx| s.add_saved_search(&src, &name, &q, &fjson, cx));
        self.save_name.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    fn sync_filter_texts(&mut self, cx: &mut Context<Self>) {
        filters::sync_texts(&mut self.filters, &self.filter_inputs, cx);
    }

    fn show(&mut self, listing: Listing, cx: &mut Context<Self>) {
        self.sync_filter_texts(cx);
        self.listing = listing;
        self.generation += 1;
        self.mangas.clear();
        self.visible.clear();
        self.grid = UniformListScrollHandle::new(); // new results start at the top
        self.page = 0;
        self.has_next = false;
        self.loading = false;
        self.failed = false;
        self.load_next_page(cx);
    }

    /// The way past a members only site. Loads again once its panel closes.
    fn open_site_button(&self, id: &'static str, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.source.as_ref().filter(|s| !s.base_url.is_empty())?;
        Some(
            ui::action_button(id, "Site", ui::ButtonTone::Secondary)
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Open source site in browser to sign in or pass verification".into())).into())
                .on_click(cx.listener(|this, _, _, cx| {
            let Some(source) = &this.source else { return };
            let src_id = source.id.clone();
            let generation = this.generation;
            let closed = crate::challenge::browse(cx, source);
            cx.spawn(async move |this, cx| {
                if closed.await.is_ok() {
                    let _ = this.update(cx, |this, cx| {
                        if this.source.as_ref().map(|s| s.id.as_str()) != Some(src_id.as_str()) || this.generation != generation {
                            return;
                        }
                        this.covers = Covers::default();
                        if !this.filters_loaded && !this.filters_preset_applied && src_id != crate::local::SOURCE_ID {
                            this.load_filters(cx);
                        }
                        this.show(this.listing, cx);
                    });
                }
            })
            .detach();
        })))
    }

    fn filter_library(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let hide = store.prefs().hide_library_browse;
        self.visible.clear();
        self.visible.extend((0..self.mangas.len()).filter(|&i| {
            !hide || !self.source.as_ref().is_some_and(|s| store.in_visible_library(crate::store::Area::Library, &s.id, self.mangas[i]["url"].as_str().unwrap_or_default()))
        }));
        cx.notify();
    }

    fn load_next_page(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else { return };
        // After a failure, wait for Try again rather than asking on every frame.
        if self.loading || self.failed || (self.page > 0 && !self.has_next) {
            return;
        }
        self.loading = true;
        self.status = "loading…".into();
        cx.notify();
        let page = self.page + 1;
        let generation = self.generation;
        let (op, params) = match self.listing {
            Listing::Popular => ("popular", json!({ "page": page })),
            Listing::Latest => ("latest", json!({ "page": page })),
            Listing::Search if self.filters.is_empty() => ("search", json!({ "page": page, "query": self.query })),
            Listing::Search => ("search", json!({ "page": page, "query": self.query, "filters": self.filters })),
        };
        if source.id == crate::local::SOURCE_ID {
            let dir = self.store.read(cx).local_dir();
            let q = self.query.to_lowercase();
            cx.spawn(async move |this, cx| {
                let res = cx.background_executor().spawn(async move { crate::local::list_series_checked(&dir) }).await;
                let _ = this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return;
                    }
                    this.loading = false;
                    this.page = 1;
                    this.has_next = false;
                    match res {
                        Ok(mut found) => {
                            if !q.is_empty() {
                                found.retain(|m| m["title"].as_str().unwrap_or_default().to_lowercase().contains(&q));
                            }
                            this.mangas = found;
                            this.filter_library(cx);
                            this.status = if this.mangas.is_empty() { "No local series found".into() } else { "".into() };
                        }
                        Err(e) => {
                            this.failed = true;
                            this.status = e.into();
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, op, params).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(v) => {
                        this.page = page;
                        let batch = v["mangas"].as_array();
                        let new_unique = if let Some(items) = batch {
                            append_unique_mangas(&mut this.mangas, items)
                        } else {
                            0
                        };
                        this.has_next = v["hasNextPage"].as_bool().unwrap_or(false) && new_unique > 0;
                        this.filter_library(cx);
                        this.status = if this.mangas.is_empty() { "nothing found".into() } else { "".into() };
                        if let (Some(n), Some(source)) = (crate::demo(), this.source.clone())
                            && page == 1
                            && let Some(manga) = this.mangas.get(n).cloned()
                        {
                            cx.emit(OpenManga { source, manga });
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

    fn card(&mut self, i: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let r = crate::design::resolved();
        let cover_w = ui::series_card_cover_w(self.card_w, &r);
        let cover_h = cover_w * CARD_H / CARD_W;
        let scrim = r.families.cards == crate::design::Variant::C;
        let framed = matches!(r.families.cards, crate::design::Variant::B | crate::design::Variant::D);
        let divider_a = r.families.cards == crate::design::Variant::A;
        let art_rad = if matches!(r.families.cards, crate::design::Variant::A | crate::design::Variant::B | crate::design::Variant::D) {
            r.radii.ctrl
        } else {
            r.radii.card
        };
        let murl_id = self.mangas[i]["url"].as_str().filter(|s| !s.is_empty()).map_or_else(|| format!("{i}"), str::to_string);
        let url = self.mangas[i]["thumbnailUrl"].as_str().map(str::to_string);
        let (in_lib, title, ov_cov, ov_gen) = match self.source.as_ref() {
            Some(s) => {
                let murl = self.mangas[i]["url"].as_str().unwrap_or_default();
                let st = self.store.read(cx);
                let in_lib = st.in_visible_library(crate::store::Area::Library, &s.id, murl);
                let raw = self.mangas[i]["title"].as_str().unwrap_or("Untitled");
                let title = if in_lib { st.display_title(&s.id, murl, raw).to_string() } else { raw.to_string() };
                let ov_cov = in_lib.then(|| st.override_cover(&s.id, murl)).flatten();
                (in_lib, title, ov_cov, st.overrides_gen())
            }
            None => (false, self.mangas[i]["title"].as_str().unwrap_or("Untitled").to_string(), None, 0),
        };
        let image = if let Some(path) = ov_cov {
            let key = format!("ovcover:{ov_gen}:{}", path.display());
            self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |b: &mut Browse| &mut b.covers, cx)
        } else {
            self.covers.get(&self.cache, self.source.clone().map(Fetch::Cover), url.as_deref(), |b: &mut Browse| &mut b.covers, cx)
        };
        let title_tip: SharedString = title.clone().into();
        let quick_src = self.source.clone();
        let quick_manga = self.mangas[i].clone();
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
                        .text_size(u(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(rgb(crate::ui::COVER_SCRIM_TEXT))
                        .child(title.clone()),
                )
        });
        ui::series_card_frame(SharedString::from(format!("card-{murl_id}")), &r)
            .group("browse-card")
            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                if let Some(source) = this.source.clone() {
                    crate::menu::show(source, this.mangas[i].clone(), None, ev.position, cx);
                }
            }))
            .w(u(self.card_w))
            .cursor_pointer()
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(source) = this.source.clone() {
                    cx.emit(OpenManga { source, manga: this.mangas[i].clone() });
                }
            }))
            .child(
                div()
                    .relative()
                    .w(u(cover_w))
                    .rounded(u(art_rad))
                    .overflow_hidden()
                    .child(mark_in_library(cover(image, &title, cover_w, cover_h, 0), in_lib))
                    .children(scrim_el)
                    .when_some(quick_src, |d, src| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("quick-add-{murl_id}")))
                                .invisible()
                                .group_hover("browse-card", |s| s.visible())
                                .absolute()
                                .top(u(8.))
                                .right(u(8.))
                                .size(u(26.))
                                .rounded(u(ui::button_radius(&r, 26.)))
                                .bg(theme::with_alpha(if in_lib { theme::accent() } else { theme::surface() }, 0xE8))
                                .when(!in_lib && r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(ui::control_border_color(&r))
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(u(14.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(if in_lib { theme::on(theme::accent()) } else { theme::text() }))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| crate::Tip(if in_lib { "Remove from library (Undo available)" } else { "Add to library" }.into())).into()
                                })
                                .child(if in_lib {
                                    gpui::svg()
                                        .path("icons/check.svg")
                                        .size(u(13.))
                                        .text_color(rgb(theme::on(theme::accent())))
                                        .into_any_element()
                                } else {
                                    div().child("+").into_any_element()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let (s, m) = (src.clone(), quick_manga.clone());
                                    let url = m["url"].as_str().unwrap_or_default();
                                    let visible = this.store.read(cx).in_visible_library(crate::store::Area::Library, &s.id, url);
                                    let exists = this.store.read(cx).in_library(&s.id, url);
                                    if visible {
                                        this.store.update(cx, |store, cx| store.remove_from_library(&s.id, url, cx));
                                    } else if !exists {
                                        crate::menu::request_add(s, m, None, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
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
                        .h(u(if divider_a { 44. } else { 36. }))
                        .text_size(u(13.5))
                        .line_height(u(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(title),
                )
            })
    }
}

impl filters::Filtered for Browse {
    fn set_filter(&mut self, p: Path, value: usize, cx: &mut Context<Self>) {
        if let Some(f) = filters::get_mut(&mut self.filters, p) {
            f["state"] = filters::next_state(f, value);
            cx.notify();
        }
    }

    fn set_filter_state(&mut self, p: Path, state: Value, cx: &mut Context<Self>) {
        if let Some(f) = filters::get_mut(&mut self.filters, p) {
            f["state"] = state;
            cx.notify();
        }
    }

    fn apply_filters(&mut self, cx: &mut Context<Self>) {
        self.filters_open = false;
        self.show(Listing::Search, cx);
    }

    fn reset_filters(&mut self, cx: &mut Context<Self>) {
        self.filters_preset_applied = false;
        self.filters = self.filter_defaults.clone();
        let (inputs, subs) = filters::text_inputs(&self.filters, cx);
        self.filter_inputs = inputs;
        self.filter_input_subs = subs;
        cx.notify();
    }

    fn close_filters(&mut self, cx: &mut Context<Self>) {
        self.sync_filter_texts(cx);
        self.filters_open = false;
        cx.notify();
    }

    fn retry_filters(&mut self, cx: &mut Context<Self>) {
        let was_open = self.filters_open;
        self.load_filters(cx);
        self.filters_open = was_open;
        cx.notify();
    }
}

pub(crate) fn segment(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> gpui::Stateful<gpui::Div> {
    let tone = if on { ui::ButtonTone::AccentText } else { ui::ButtonTone::Secondary };
    ui::action_button(id, label, tone)
}

impl Render for Browse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = crate::content_width(window);
        let (cols, card_w) = grid(width, PAD, GAP, CARD_W);
        self.card_w = card_w;
        let rows = self.visible.len().div_ceil(cols);
        let hide = self.store.read(cx).prefs().hide_library_browse;
        let registry = self.registry.read(cx);
        let selected = self.source.as_ref().map(|s| s.id.clone());
        let title = self.source.as_ref().map_or("Browse".to_string(), |s| s.name.clone());
        let note: SharedString = if !registry.ready {
            registry.status.clone()
        } else if self.source.is_none() {
            "No sources installed — add one in Extensions".into()
        } else if !self.status.is_empty() && !self.failed {
            self.status.clone()
        } else {
            let lang_suffix = self
                .source
                .as_ref()
                .filter(|s| !s.lang.is_empty() && !s.lang.eq_ignore_ascii_case("en"))
                .map(|s| format!(" · {}", crate::registry::lang_label(&s.lang)))
                .unwrap_or_default();
            format!("{} series{lang_suffix}", self.visible.len()).into()
        };
        let listing = self.listing;
        let supports_latest = selected.as_deref().is_some_and(|id| Self::source_supports_latest(registry, id));
        let mut options = vec![(Listing::Popular, "Popular")];
        if supports_latest {
            options.push((Listing::Latest, "Latest"));
        }
        if listing == Listing::Search {
            options.push((Listing::Search, "Search"));
        }
        self.listings = options.iter().map(|(l, _)| *l).collect();
        let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
        let at = self.listings.iter().position(|l| *l == listing).unwrap_or(0);
        self.listing_switch.set(&labels, at);

        let live_filter_texts: std::collections::HashMap<Path, String> = self
            .filter_inputs
            .iter()
            .map(|(&p, input)| (p, input.read(cx).text.clone()))
            .collect();
        let active_filters = filters::changed_with_inputs(&self.filters, &self.filter_defaults, &live_filter_texts);
        let hide_row = div()
            .w_full()
            .py(u(8.))
            .border_b_1()
            .border_color(rgb(theme::rule()))
            .flex()
            .items_center()
            .justify_between()
            .gap(u(10.))
            .child(div().text_size(u(13.)).text_color(rgb(theme::body())).child("Hide in library"))
            .child(
                ui::toggle_switch("browse-hide", hide, None).on_click(cx.listener(|this, _, _, cx| {
                    this.grid = UniformListScrollHandle::new();
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_library_browse = !p.hide_library_browse));
                })),
            )
            .into_any_element();
        let drawer_note: SharedString = if self.filters.is_empty() && self.filters_error.is_none() {
            if !self.filters_loaded { "Loading source filters…" } else { "This source has no extra filters." }.into()
        } else {
            "".into()
        };
        let drawer = self.filters_open.then(|| {
            filters::drawer_ex(
                "browse-filters",
                "Filters".into(),
                drawer_note,
                "Apply",
                &self.filters,
                &self.filter_inputs,
                &self.filters_scroll,
                active_filters,
                Some(hide_row),
                self.filters_error.as_deref(),
                cx,
            )
        });

        let refresh = self.source.is_some().then(|| {
            let icon = gpui::svg().path("icons/refresh.svg").size(u(16.)).text_color(rgb(theme::muted())).group_hover("browse-refresh", |s| s.text_color(rgb(theme::text())));
            let icon = if self.loading {
                icon.with_animation("browse-refresh-spin", Animation::new(std::time::Duration::from_millis(900)).repeat(), |s, t| {
                    s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::TAU * t)))
                })
                .into_any_element()
            } else {
                icon.into_any_element()
            };
            div()
                .id("browse-refresh")
                .group("browse-refresh")
                .flex_none()
                .size(u(ui::CTRL_H))
                .rounded(u(crate::design::resolved().radii.btn))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(icon)
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Refresh".into())).into())
                .on_click(cx.listener(|this, _, _, cx| {
                    // Covers that failed get another try too.
                    this.covers = Default::default();
                    this.show(this.listing, cx);
                }))
        });

        let empty = self.source.is_some() && !self.loading && !self.failed && self.page > 0 && self.visible.is_empty();
        let hint = if !self.mangas.is_empty() {
            "All loaded entries are in your library.".into()
        } else if listing == Listing::Search && !self.query.is_empty() {
            format!("No results for “{}”. Try fewer words.", self.query)
        } else {
            format!("{title} has nothing here right now. Try another listing or come back later.")
        };
        let broken = self.failed && self.visible.is_empty();
        let failed_view = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .pb(u(80.))
            .child(div().text_size(u(48.)).text_color(rgb(theme::muted())).child("( x_x )"))
            .child(div().text_size(u(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child("The shelf won't open"))
            .child(div().max_w(u(560.)).text_color(rgb(theme::danger_text())).child(self.status.clone()))
            .child(div().pt(u(12.)).flex().flex_wrap().justify_center().gap_2().child(
                ui::action_button("retry", "Try again", ui::ButtonTone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| {
                this.failed = false;
                this.load_next_page(cx);
            }))));
        let placeholder = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .pb(u(80.))
            .child(div().text_size(u(48.)).text_color(rgb(theme::muted())).child("( o_O )"))
            .child(div().text_size(u(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child("The shelf is empty"))
            .child(div().text_color(rgb(theme::muted())).child(hint))
            .when(self.has_next, |d| d.child(segment("more-hidden", "Load more", false)
                .on_click(cx.listener(|this, _, _, cx| this.load_next_page(cx)))));

        let mut actions: Vec<gpui::AnyElement> = Vec::new();
        if let Some(el) = refresh {
            actions.push(el.into_any_element());
        }
        if let Some(el) = self.open_site_button("open-site", cx) {
            actions.push(el.into_any_element());
        }
        if let Some(sid) = selected.clone().filter(|id| id != crate::local::SOURCE_ID) {
            actions.push(
                ui::action_button("browse-source-settings", "Settings", ui::ButtonTone::Secondary)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(OpenSourceSettings(sid.clone()));
                    }))
                    .into_any_element(),
            );
        }
        actions.push(
            self.listing_switch
                .render("listing", cx.listener(|this, i: &usize, _, cx| {
                    this.listing_switch.pick(*i);
                    if let Some(&listing) = this.listings.get(*i)
                        && listing != Listing::Search
                    {
                        this.forget_search(cx);
                        this.show(listing, cx);
                    }
                }))
                .into_any_element(),
        );
        if self.source.is_some() {
            let n = active_filters + usize::from(hide);
            let label = if self.filters_error.is_some() && n == 0 {
                "Filters !".into()
            } else if n > 0 {
                format!("Filters · {n}")
            } else {
                "Filters".into()
            };
            actions.push(
                segment("filters", label, self.filters_open || n > 0)
                    .when(self.filters_error.is_some(), |b| {
                        b.tooltip(|_, cx| cx.new(|_| crate::Tip("Filters failed to load — click to retry".into())).into())
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sync_filter_texts(cx);
                        this.filters_open = !this.filters_open;
                        if this.filters_open {
                            this.saved_open = false;
                            this.filters_scroll.set_offset(Default::default());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if self.source.is_some() {
            actions.push(
                segment("saved-searches", "Saved", self.saved_open)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sync_filter_texts(cx);
                        this.saved_open = !this.saved_open;
                        if this.saved_open {
                            this.filters_open = false;
                            this.saved_scroll.set_offset(Default::default());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        actions.push(div().w(u(220.)).max_w_full().child(self.search.clone()).into_any_element());
        let note_opt = Some(note).filter(|s| !s.is_empty());
        let r_hdr = crate::design::resolved();
        let back_btn = div()
            .id("back-to-sources")
            .flex_none()
            .size(u(ui::CTRL_H))
            .rounded(u(r_hdr.radii.btn))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Back to Sources (Alt+Left)".into())).into())
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .size(u(16.))
                    .text_color(rgb(theme::muted()))
                    .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))),
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(BackToSources)));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .px(u(PAD))
                    .pt(u(ui::TOP_PAD))
                    .pb(u(10.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .gap(u(10.))
                            .child(div().self_center().child(back_btn))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(crate::fonts::display())
                                    .text_size(u(28.))
                                    .line_height(u(30.))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .text_color(rgb(theme::text()))
                                    .child(title.to_uppercase()),
                            )
                            .when_some(note_opt, |d, n| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .font_family(crate::fonts::sans())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_size(u(13.))
                                        .text_color(rgb(theme::muted()))
                                        .child(n),
                                )
                            }),
                    )
                    .child(div().flex().flex_wrap().items_center().gap(u(8.)).children(actions)),
            )
            .when(self.failed && !broken, |d| {
                d.child(
                    div()
                        .px(u(PAD))
                        .pt(u(16.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(div().min_w_0().text_size(u(14.)).text_color(rgb(theme::danger_text())).child(self.status.clone()))
                        .child(
                            ui::action_button("retry", "Try again", ui::ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                            this.failed = false;
                            this.load_next_page(cx);
                        }))),
                )
            })
            .child(if broken {
                failed_view.into_any_element()
            } else if empty {
                placeholder.into_any_element()
            } else {
                uniform_list(
                    "grid",
                    rows,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        if range.end + 2 >= rows {
                            cx.defer_in(window, |this, _, cx| this.load_next_page(cx));
                        }
                        range
                            .map(|row| {
                                let start = row * cols;
                                let end = (start + cols).min(this.visible.len());
                                let cards: Vec<_> = (start..end).map(|i| this.card(this.visible[i], cx)).collect();
                                div().flex().gap(u(GAP)).px(u(PAD)).py(u(GAP / 2.)).children(cards)
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.grid)
                .flex_1()
                .into_any_element()
            })
            .children((!broken && !empty).then(|| crate::scrollbar("browse-grid", self.grid.clone())))
            .children(drawer)
            .children(self.saved_open.then(|| {
                let src_id = self.source.as_ref().map(|s| s.id.clone()).unwrap_or_default();
                let presets = self.store.read(cx).saved_searches(&src_id);
                let panel = ui::drawer_shell("saved-search-drawer", 400.)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(u(24.))
                            .pt(u(24.))
                            .pb(u(12.))
                            .border_b_1()
                            .border_color(rgb(theme::rule()))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .child(div().min_w_0().truncate().text_size(u(17.)).font_weight(FontWeight::SEMIBOLD).child("Saved searches"))
                            .child(ui::action_button_compact("ss-close", "Close", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                this.saved_open = false;
                                this.confirm_del_preset = None;
                                this.confirm_del_preset_task = None;
                                cx.notify();
                            }))),
                    )
                    .child(
                        div()
                            .px(u(24.))
                            .py(u(12.))
                            .border_b_1()
                            .border_color(rgb(theme::rule()))
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_1().min_w_0().child(self.save_name.clone()))
                            .child(ui::action_button_compact("ss-save", "Save", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                this.save_search_preset(cx);
                            }))),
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
                                    .id("ss-list")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.saved_scroll)
                                    .px(u(24.))
                                    .py(u(12.))
                                    .flex()
                                    .flex_col()
                                    .gap(u(4.))
                                    .when(presets.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No saved searches for this source yet.")))
                                    .children(presets.into_iter().map(|p| {
                                        let (pid, pq, pf) = (p.id, p.query.clone(), p.filters_json.clone());
                                        let name_tip: SharedString = p.name.clone().into();
                                        let armed = self.confirm_del_preset.as_ref().is_some_and(|(id, t)| *id == pid && t.elapsed() < ui::CONFIRM_FOR);
                                        div()
                                            .id(("ss-row", pid as usize))
                                            .px(u(10.))
                                            .py(u(6.))
                                            .rounded(u(crate::design::resolved().radii.btn))
                                            .flex()
                                            .items_center()
                                            .gap(u(8.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::hover())))
                                            .child(
                                                div()
                                                    .id(("ss-name", pid as usize))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                                                    .child(p.name),
                                            )
                                            .child(
                                                div()
                                                    .id(("ss-del", pid as usize))
                                                    .flex_none()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if this.confirm_del_preset.as_ref().is_some_and(|(id, t)| *id == pid && t.elapsed() < ui::CONFIRM_FOR) {
                                                            this.confirm_del_preset = None;
                                                            this.confirm_del_preset_task = None;
                                                            this.store.update(cx, |s, cx| s.remove_saved_search(pid, cx));
                                                            cx.notify();
                                                        } else {
                                                            let stamp = std::time::Instant::now();
                                                            this.confirm_del_preset = Some((pid, stamp));
                                                            this.confirm_del_preset_task = Some(cx.spawn(async move |this, cx| {
                                                                cx.background_executor().timer(ui::CONFIRM_FOR).await;
                                                                let _ = this.update(cx, |this, cx| {
                                                                    if this.confirm_del_preset.as_ref().is_some_and(|(id, t)| *id == pid && *t == stamp) {
                                                                        this.confirm_del_preset = None;
                                                                        this.confirm_del_preset_task = None;
                                                                        cx.notify();
                                                                    }
                                                                });
                                                            }));
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(if armed {
                                                        ui::action_button_compact(("ss-del-arm", pid as usize), "Confirm?", ui::ButtonTone::Danger).into_any_element()
                                                    } else {
                                                        div()
                                                            .id(("ss-del-ic", pid as usize))
                                                            .size(u(26.))
                                                            .rounded(u(crate::design::resolved().radii.btn))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(rgb(theme::hover())))
                                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Delete preset".into())).into())
                                                            .child(gpui::svg().path("icons/close.svg").size(u(12.)).text_color(rgb(theme::muted())))
                                                            .into_any_element()
                                                    }),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.saved_open = false;
                                                this.filters_open = false;
                                                this.confirm_del_preset = None;
                                                this.confirm_del_preset_task = None;
                                                this.query = pq.clone();
                                                this.search.update(cx, |i, cx| i.set_text(pq.clone(), cx));
                                                let (next_filters, applied_preset) = resolve_preset_filters(&pf, &this.filter_defaults);
                                                this.filters_preset_applied = applied_preset;
                                                this.filters = next_filters;
                                                let (inputs, subs) = filters::text_inputs(&this.filters, cx);
                                                this.filter_inputs = inputs;
                                                this.filter_input_subs = subs;
                                                this.show(Listing::Search, cx);
                                            }))
                                    })),
                            )
                            .child(crate::scrollbar("browse-saved-searches", self.saved_scroll.clone())),
                    );
                div()
                    .id("ss-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(theme::scrim(0x66))
                    .flex()
                    .justify_end()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.saved_open = false;
                        cx.notify();
                    }))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                        this.saved_open = false;
                        cx.notify();
                    }))
                    .child(panel)
            }))
    }
}

/// Appends unseen items by normalized URL so shifted or repeating pages never duplicate cards or loop forever.
/// Blank-URL entries are kept at most once per title and never count toward `new_unique` pagination progress.
fn append_unique_mangas(existing: &mut Vec<Value>, incoming: &[Value]) -> usize {
    fn norm(s: &str) -> &str {
        s.trim().trim_end_matches('/')
    }
    let mut seen: std::collections::HashSet<String> = existing
        .iter()
        .filter_map(|m| m["url"].as_str().map(norm).filter(|u| !u.is_empty()).map(str::to_string))
        .collect();
    let mut seen_blank: std::collections::HashSet<String> = existing
        .iter()
        .filter(|m| m["url"].as_str().map(norm).unwrap_or("").is_empty())
        .map(|m| m["title"].as_str().unwrap_or("").to_string())
        .collect();
    let mut added = 0usize;
    for item in incoming {
        let url = norm(item["url"].as_str().unwrap_or(""));
        if url.is_empty() {
            let title = item["title"].as_str().unwrap_or("").to_string();
            if seen_blank.insert(title) {
                existing.push(item.clone());
            }
        } else if seen.insert(url.to_string()) {
            existing.push(item.clone());
            added += 1;
        }
    }
    added
}

/// Applying an empty preset `[]` clears active filters back to the source's defaults.
/// Returns `(filters, applied_non_empty_preset)`.
fn resolve_preset_filters(preset_json: &str, defaults: &[Value]) -> (Vec<Value>, bool) {
    match serde_json::from_str::<Vec<Value>>(preset_json) {
        Ok(fs) if !fs.is_empty() => (fs, true),
        Ok(_) | Err(_) => (defaults.to_vec(), false),
    }
}

fn source_supports_latest_in(sources: &[crate::registry::SourceInfo], id: &str) -> bool {
    id != crate::local::SOURCE_ID
        && sources
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.supports_latest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_unique_mangas_deduplicates_urls_and_detects_repeating_pages() {
        let mut existing = vec![
            json!({ "url": "/a", "title": "A" }),
            json!({ "url": "/b/", "title": "B" }),
        ];
        assert_eq!(append_unique_mangas(&mut existing, &[json!({ "url": "/a/" }), json!({ "url": " /b " })]), 0);
        assert_eq!(existing.len(), 2);
        let added = append_unique_mangas(
            &mut existing,
            &[json!({ "url": "/b" }), json!({ "url": "/c" }), json!({ "url": "", "title": "Blank" })],
        );
        assert_eq!(added, 1);
        assert_eq!(existing.len(), 4);
        assert_eq!(append_unique_mangas(&mut existing, &[json!({ "url": "", "title": "Blank" })]), 0);
        assert_eq!(existing.len(), 4);
    }

    #[test]
    fn resolve_preset_filters_clears_back_to_defaults_on_empty_array() {
        let defaults = vec![json!({ "type": "checkbox", "name": "Ongoing", "state": false })];
        assert_eq!(resolve_preset_filters("[]", &defaults), (defaults.clone(), false));
        assert_eq!(resolve_preset_filters("not json", &defaults), (defaults.clone(), false));
        let custom = vec![json!({ "type": "checkbox", "name": "Ongoing", "state": true })];
        assert_eq!(resolve_preset_filters(&serde_json::to_string(&custom).unwrap(), &defaults), (custom, true));
    }

    #[test]
    fn source_supports_latest_excludes_local_and_checks_flag() {
        let mk = |id: &str, supports_latest: bool| crate::registry::SourceInfo {
            id: id.into(),
            name: id.into(),
            lang: "en".into(),
            pkg: "pkg".into(),
            base_url: String::new(),
            supports_latest,
        };
        let sources = vec![
            mk(crate::local::SOURCE_ID, true),
            mk("no-latest", false),
            mk("with-latest", true),
        ];
        assert!(!source_supports_latest_in(&sources, crate::local::SOURCE_ID));
        assert!(!source_supports_latest_in(&sources, "no-latest"));
        assert!(source_supports_latest_in(&sources, "with-latest"));
        assert!(!source_supports_latest_in(&sources, "missing-source"));
    }
}

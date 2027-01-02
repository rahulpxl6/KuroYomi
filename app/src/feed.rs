//! Komikku-style universal Feed: latest releases across all enabled sources in one view.

use crate::browse::OpenManga;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover, mark_in_library};
use crate::global::SeeAll;
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::store::Store;
use crate::{Source, design, theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, div, prelude::FluentBuilder, rgb,
};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const PAD: f32 = crate::ui::PAGE_PAD;
const CARD: f32 = 132.;
const CARD_GAP: f32 = 14.;
const MAX_CONCURRENT: usize = 3;
const SHELF_BATCH: usize = 24;

struct ShelfData {
    items: Vec<Value>,
    shown: usize,
    page: u32,
    has_more: bool,
    loading_more: bool,
    load_more_error: Option<String>,
    supports_latest: bool,
}

enum ShelfState {
    Loading,
    Loaded(ShelfData),
    Failed(String),
}

fn dedup_manga_items(existing: &mut HashSet<String>, fresh: Vec<Value>) -> Vec<Value> {
    let mut out = Vec::with_capacity(fresh.len());
    for m in fresh {
        let u = m["url"].as_str().unwrap_or_default().trim();
        let key = if !u.is_empty() {
            u.to_string()
        } else {
            let t = m["title"].as_str().unwrap_or_default().trim();
            if t.is_empty() {
                continue;
            }
            format!("\u{0}{t}")
        };
        if existing.insert(key) {
            out.push(m);
        }
    }
    out
}

pub struct Feed {
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    covers: Covers,
    rows: Vec<(Source, ShelfState)>,
    shelves: Vec<ScrollHandle>,
    h_bands: Vec<Rc<Cell<(usize, usize)>>>,
    v_band: Rc<Cell<(usize, usize)>>,
    slides: HashMap<usize, Task<()>>,
    scroll: ScrollHandle,
    filter_source: Option<String>,
    filter_category: Option<String>,
    edit_cats: bool,
    manage_cat: Option<String>,
    cat_input: Entity<TextInput>,
    rename_input: Entity<TextInput>,
    confirm_del_cat: Option<(String, std::time::Instant)>,
    confirm_del_task: Option<Task<()>>,
    last_deleted_cat: Option<(String, Vec<String>, std::time::Instant)>,
    cat_editor_scroll: ScrollHandle,
    cat_chips_scroll: ScrollHandle,
    cat_note: String,
    generation: u64,
    loaded_once: bool,
    store_gen_seen: (u64, u64, u64),
    _subs: Vec<Subscription>,
}

impl EventEmitter<OpenManga> for Feed {}
impl EventEmitter<SeeAll> for Feed {}

impl Feed {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let cat_input = cx.new(|cx| {
            let mut t = TextInput::new("New category name…", cx);
            t.icon = false;
            t.compact = true;
            t
        });
        let rename_input = cx.new(|cx| {
            let mut t = TextInput::new("Rename category…", cx);
            t.icon = false;
            t.compact = true;
            t
        });
        let mut reg_seen = {
            let r = registry.read(cx);
            (r.ready, r.sources.len())
        };
        let subs = vec![
            cx.observe(&registry, move |this, reg, cx| {
                let cur = {
                    let r = reg.read(cx);
                    (r.ready, r.sources.len())
                };
                if cur.0 && !this.loaded_once {
                    reg_seen = cur;
                    this.refresh(cx);
                } else if cur != reg_seen {
                    reg_seen = cur;
                    if cur.0 {
                        this.fetch_new_sources(cx);
                    }
                    cx.notify();
                }
            }),
            cx.observe(&store, |this, store, cx| {
                let s = store.read(cx);
                let g = (s.library_gen(), s.overrides_gen(), s.prefs_gen());
                if g != this.store_gen_seen {
                    this.store_gen_seen = g;
                    cx.notify();
                }
            }),
            cx.subscribe(&cat_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.add_source_cat(cx);
                }
            }),
            cx.subscribe(&rename_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.rename_source_cat(cx);
                }
            }),
        ];
        let store_gen_seen = {
            let s = store.read(cx);
            (s.library_gen(), s.overrides_gen(), s.prefs_gen())
        };
        let mut feed = Feed {
            registry,
            store,
            cache,
            covers: Covers::default(),
            rows: vec![],
            shelves: vec![],
            h_bands: vec![],
            v_band: Rc::new(Cell::new((0, 0))),
            slides: Default::default(),
            scroll: ScrollHandle::new(),
            filter_source: None,
            filter_category: None,
            edit_cats: false,
            manage_cat: None,
            cat_input,
            rename_input,
            confirm_del_cat: None,
            confirm_del_task: None,
            last_deleted_cat: None,
            cat_editor_scroll: ScrollHandle::new(),
            cat_chips_scroll: ScrollHandle::new(),
            cat_note: String::new(),
            generation: 0,
            loaded_once: false,
            store_gen_seen,
            _subs: subs,
        };
        if feed.registry.read(cx).ready {
            feed.refresh(cx);
        }
        feed
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.confirm_del_cat.take().is_some() {
            self.confirm_del_task = None;
            cx.notify();
            return true;
        }
        if self.edit_cats {
            self.edit_cats = false;
            self.cat_note.clear();
            cx.notify();
            return true;
        }
        false
    }

    fn fetch_new_sources(&mut self, cx: &mut Context<Self>) {
        let existing: HashSet<String> = self.rows.iter().map(|(s, _)| s.id.clone()).collect();
        let added: Vec<(Source, bool)> = {
            let reg = self.registry.read(cx);
            reg.browsable(self.store.read(cx))
                .into_iter()
                .filter(|s| s.id != crate::local::SOURCE_ID && !existing.contains(&s.id))
                .filter_map(|info| Some((reg.source(&info.id)?, info.supports_latest)))
                .collect()
        };
        if added.is_empty() {
            return;
        }
        let generation = self.generation;
        for (source, supports_latest) in added {
            let i = self.rows.len();
            self.rows.push((source.clone(), ShelfState::Loading));
            self.shelves.push(ScrollHandle::default());
            self.h_bands.push(Rc::new(Cell::new((0, 0))));
            cx.spawn(async move |this, cx| {
                let op = if supports_latest { "latest" } else { "popular" };
                let result = source.call(cx, op, json!({ "page": 1 })).await;
                let _ = this.update(cx, |this, cx| {
                    if this.generation != generation || i >= this.rows.len() {
                        return;
                    }
                    this.rows[i].1 = match result {
                        Ok(v) => {
                            let raw = v["mangas"].as_array().cloned().unwrap_or_default();
                            let mut seen = HashSet::new();
                            let items = dedup_manga_items(&mut seen, raw);
                            let has_more = v["hasNextPage"].as_bool().unwrap_or(!items.is_empty());
                            ShelfState::Loaded(ShelfData {
                                items,
                                shown: SHELF_BATCH,
                                page: 1,
                                has_more,
                                loading_more: false,
                                load_more_error: None,
                                supports_latest,
                            })
                        }
                        Err(e) => ShelfState::Failed(e),
                    };
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn add_source_cat(&mut self, cx: &mut Context<Self>) {
        let raw = self.cat_input.read(cx).text.clone();
        let Some(name) = crate::store::LibraryOptions::clean_source_cat_name(&raw) else {
            self.cat_note = "Enter a valid category name.".into();
            return cx.notify();
        };
        let mut chosen = name.clone();
        let mut existed = false;
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                if let Some(k) = p
                    .library_options
                    .source_categories
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(&name))
                    .cloned()
                {
                    chosen = k;
                    existed = true;
                } else {
                    p.library_options.source_categories.insert(name.clone(), Vec::new());
                }
            });
        });
        self.manage_cat = Some(chosen.clone());
        self.rename_input.update(cx, |i, cx| i.set_text(chosen, cx));
        self.cat_input.update(cx, |i, cx| i.clear(cx));
        self.confirm_del_cat = None;
        self.confirm_del_task = None;
        self.cat_note = if existed { "Category already exists.".into() } else { String::new() };
        cx.notify();
    }

    fn rename_source_cat(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.manage_cat.clone() else { return };
        let raw = self.rename_input.read(cx).text.clone();
        let Some(next) = crate::store::LibraryOptions::clean_source_cat_name(&raw) else {
            self.cat_note = "Enter a valid category name.".into();
            return cx.notify();
        };
        if old == next {
            self.rename_input.update(cx, |i, cx| i.set_text(next, cx));
            self.cat_note.clear();
            return cx.notify();
        }
        let mut conflict = false;
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                let map = &mut p.library_options.source_categories;
                if map.keys().any(|k| *k != old && k.eq_ignore_ascii_case(&next)) {
                    conflict = true;
                    return;
                }
                if let Some(ids) = map.remove(&old) {
                    map.insert(next.clone(), ids);
                }
            });
        });
        if conflict {
            self.cat_note = "Another category already has that name.".into();
            return cx.notify();
        }
        if self.filter_category.as_deref() == Some(old.as_str()) {
            self.filter_category = Some(next.clone());
        }
        self.confirm_del_cat = None;
        self.confirm_del_task = None;
        self.rename_input.update(cx, |i, cx| i.set_text(next.clone(), cx));
        self.manage_cat = Some(next);
        self.cat_note.clear();
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let sources: Vec<(Source, bool)> = {
            let reg = self.registry.read(cx);
            reg.browsable(self.store.read(cx))
                .into_iter()
                .filter(|s| s.id != crate::local::SOURCE_ID)
                .filter_map(|info| Some((reg.source(&info.id)?, info.supports_latest)))
                .collect()
        };
        self.loaded_once = true;
        self.generation += 1;
        if sources.is_empty() {
            self.rows.clear();
            self.shelves.clear();
            self.h_bands.clear();
            self.slides.clear();
            self.filter_source = None;
            return cx.notify();
        }
        let generation = self.generation;
        // Preserve horizontal scroll handles and previously loaded shelves across refreshes so the page doesn't flash empty.
        let mut prev_shelves: HashMap<String, (ScrollHandle, ShelfState)> = self
            .rows
            .drain(..)
            .zip(self.shelves.drain(..))
            .map(|((s, st), sh)| (s.id.clone(), (sh, st)))
            .collect();
        self.rows = sources
            .iter()
            .map(|(s, _)| {
                let prev = prev_shelves.get_mut(&s.id).map(|(_, st)| std::mem::replace(st, ShelfState::Loading));
                let state = match prev {
                    Some(st @ ShelfState::Loaded(_)) => st,
                    _ => ShelfState::Loading,
                };
                (s.clone(), state)
            })
            .collect();
        self.shelves = sources
            .iter()
            .map(|(s, _)| prev_shelves.remove(&s.id).map(|(sh, _)| sh).unwrap_or_default())
            .collect();
        self.h_bands = sources.iter().map(|_| Rc::new(Cell::new((0, 0)))).collect();
        self.slides.clear();
        let queue: Arc<Mutex<VecDeque<(usize, Source, bool)>>> = Arc::new(Mutex::new(
            sources.into_iter().enumerate().map(|(i, (s, lat))| (i, s, lat)).collect(),
        ));
        let workers = queue.lock().unwrap_or_else(|e| e.into_inner()).len().clamp(1, MAX_CONCURRENT);
        cx.spawn(async move |this, cx| {
            let mut tasks = Vec::with_capacity(workers);
            for _ in 0..workers {
                let (this, queue) = (this.clone(), queue.clone());
                let mut cx = cx.clone();
                tasks.push(async move {
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some((i, source, supports_latest)) = next else { break };
                        let op = if supports_latest { "latest" } else { "popular" };
                        let result = source.call(&mut cx, op, json!({ "page": 1 })).await;
                        let Ok(()) = this.update(&mut cx, |this, cx| {
                            if this.generation != generation || i >= this.rows.len() {
                                return;
                            }
                            this.rows[i].1 = match result {
                                Ok(v) => {
                                    let raw = v["mangas"].as_array().cloned().unwrap_or_default();
                                    let mut seen = HashSet::new();
                                    let items = dedup_manga_items(&mut seen, raw);
                                    let has_more = v["hasNextPage"].as_bool().unwrap_or(!items.is_empty());
                                    ShelfState::Loaded(ShelfData {
                                        items,
                                        shown: SHELF_BATCH,
                                        page: 1,
                                        has_more,
                                        loading_more: false,
                                        load_more_error: None,
                                        supports_latest,
                                    })
                                }
                                Err(e) => ShelfState::Failed(e),
                            };
                            cx.notify();
                        }) else {
                            break;
                        };
                    }
                });
            }
            futures::future::join_all(tasks).await;
        })
        .detach();
        cx.notify();
    }

    fn retry_shelf(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(source) = self.rows.get(i).map(|(s, _)| s.clone()) else { return };
        let supports_latest = self
            .registry
            .read(cx)
            .sources
            .iter()
            .find(|s| s.id == source.id)
            .is_some_and(|s| s.supports_latest);
        let generation = self.generation;
        self.rows[i].1 = ShelfState::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let op = if supports_latest { "latest" } else { "popular" };
            let result = source.call(cx, op, json!({ "page": 1 })).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation || i >= this.rows.len() {
                    return;
                }
                this.rows[i].1 = match result {
                    Ok(v) => {
                        let raw = v["mangas"].as_array().cloned().unwrap_or_default();
                        let mut seen = HashSet::new();
                        let items = dedup_manga_items(&mut seen, raw);
                        let has_more = v["hasNextPage"].as_bool().unwrap_or(!items.is_empty());
                        ShelfState::Loaded(ShelfData {
                            items,
                            shown: SHELF_BATCH,
                            page: 1,
                            has_more,
                            loading_more: false,
                            load_more_error: None,
                            supports_latest,
                        })
                    }
                    Err(e) => ShelfState::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn filtered_count(&self, source_id: &str, items: &[Value], cx: &gpui::App) -> usize {
        let store = self.store.read(cx);
        if !store.prefs().hide_library_feed {
            return items.len();
        }
        items
            .iter()
            .filter(|m| !store.in_visible_library(crate::store::Area::Library, source_id, m["url"].as_str().unwrap_or_default()))
            .count()
    }

    fn load_more(&mut self, i: usize, cx: &mut Context<Self>) {
        let (source_id, visible_total) = match self.rows.get(i) {
            Some((s, ShelfState::Loaded(data))) => (s.id.clone(), self.filtered_count(&s.id, &data.items, cx)),
            _ => return,
        };
        let (source, next_page, op, generation) = match self.rows.get_mut(i) {
            Some((_, ShelfState::Loaded(data))) if data.shown < visible_total => {
                data.shown = (data.shown + SHELF_BATCH).min(visible_total);
                data.load_more_error = None;
                cx.notify();
                return;
            }
            Some((source, ShelfState::Loaded(data))) if data.has_more && !data.loading_more => {
                data.loading_more = true;
                data.load_more_error = None;
                let op = if data.supports_latest { "latest" } else { "popular" };
                (source.clone(), data.page + 1, op, self.generation)
            }
            _ => return,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = source.call(cx, op, json!({ "page": next_page })).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation || i >= this.rows.len() {
                    return;
                }
                let prev_visible_total = match this.rows.get(i) {
                    Some((_, ShelfState::Loaded(d))) => this.filtered_count(&source_id, &d.items, cx),
                    _ => 0,
                };
                let unique_to_add = match &res {
                    Ok(v) => {
                        let fresh = v["mangas"].as_array().cloned().unwrap_or_default();
                        let mut existing: HashSet<String> = match &this.rows[i].1 {
                            ShelfState::Loaded(d) => d
                                .items
                                .iter()
                                .filter_map(|m| {
                                    let u = m["url"].as_str().unwrap_or_default().trim();
                                    if !u.is_empty() {
                                        Some(u.to_string())
                                    } else {
                                        m["title"].as_str().map(|t| format!("\u{0}{}", t.trim()))
                                    }
                                })
                                .collect(),
                            _ => HashSet::new(),
                        };
                        Some((dedup_manga_items(&mut existing, fresh), v["hasNextPage"].as_bool()))
                    }
                    Err(_) => None,
                };
                if let ShelfState::Loaded(data) = &mut this.rows[i].1 {
                    data.loading_more = false;
                    match (unique_to_add, res) {
                        (Some((unique, server_has_more)), _) => {
                            let added = unique.len();
                            let new_total_cap = data.items.len().saturating_add(added);
                            if added > 0 {
                                data.items.extend(unique);
                                data.page = next_page;
                                data.shown = data.shown.saturating_add(SHELF_BATCH).min(new_total_cap.max(prev_visible_total + added));
                                data.load_more_error = None;
                            } else if server_has_more == Some(true) {
                                // Keep `data.page` unchanged so Retry re-requests this exact page instead of skipping ahead.
                                data.load_more_error = Some("No new releases returned on this page.".into());
                            } else {
                                data.page = next_page;
                                data.load_more_error = None;
                            }
                            data.has_more = server_has_more.unwrap_or(added > 0);
                        }
                        (None, Err(e)) => {
                            data.load_more_error = Some(e);
                        }
                        (None, Ok(_)) => {}
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn page(&mut self, i: usize, dir: i32, cx: &mut Context<Self>) {
        if let Some(slide) = crate::library::page_shelf(self.shelves[i].clone(), dir, cx) {
            self.slides.insert(i, slide);
        }
    }

    fn row(&mut self, i: usize, near_vertical: bool, view_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let live_source = self.registry.read(cx).source(&self.rows[i].0.id);
        let source = live_source.unwrap_or_else(|| self.rows[i].0.clone());
        let label = if source.lang.is_empty() || source.lang.eq_ignore_ascii_case("en") {
            source.name.clone()
        } else {
            format!("{} · {}", source.name, crate::registry::lang_label(&source.lang))
        };
        let r = design::resolved();
        let framed = matches!(r.families.cards, design::Variant::B | design::Variant::D);
        let divider_card = r.families.cards == design::Variant::A;
        let scrim = r.families.cards == design::Variant::C;
        let cover_w = ui::series_card_cover_w(CARD, &r);
        let cover_h = cover_w * CARD_H / CARD_W;
        let art_rad = if framed || divider_card { r.radii.ctrl } else { r.radii.card };
        let body: AnyElement = match &self.rows[i].1 {
            ShelfState::Loading => div()
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(div().text_size(u(12.)).font_family(crate::fonts::mono()).text_color(rgb(theme::faint())).child("Loading latest releases…"))
                .child(
                    div().flex().gap(u(CARD_GAP)).overflow_hidden().children((0..6).map(|si| {
                        ui::series_card_frame(SharedString::from(format!("feed-skel-{i}-{si}")), &r)
                            .w(u(CARD))
                            .flex_none()
                            .child(div().w(u(cover_w)).h(u(cover_h)).rounded(u(art_rad)).bg(rgb(theme::hover())))
                            .when(!scrim, |d| {
                                d.child(div().w(u(cover_w * 0.72)).h(u(11.)).rounded(u(r.radii.badge)).bg(rgb(theme::hover())))
                            })
                    })),
                )
                .into_any_element(),
            ShelfState::Failed(e) => {
                let friendly = crate::app::readable(e);
                let raw_tip: SharedString = e.clone().into();
                div()
                    .py(u(8.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        div()
                            .id(SharedString::from(format!("feed-err-{}", source.id)))
                            .text_size(u(13.))
                            .text_color(rgb(theme::danger_text()))
                            .when(raw_tip != friendly.as_str(), |d| {
                                d.tooltip(move |_, cx| cx.new(|_| crate::Tip(raw_tip.clone())).into())
                            })
                            .child(friendly),
                    )
                    .child(
                        ui::action_button_compact(
                            SharedString::from(format!("feed-retry-{}", source.id)),
                            "Retry",
                            ui::ButtonTone::Secondary,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.retry_shelf(i, cx))),
                    )
                    .into_any_element()
            }
            ShelfState::Loaded(data) if data.items.is_empty() && !data.has_more => div()
                .py(u(8.))
                .text_size(u(13.))
                .text_color(rgb(theme::faint()))
                .child("No releases returned.")
                .into_any_element(),
            ShelfState::Loaded(data) => {
                let (shown_limit, server_more, loading_more, lm_err) = (
                    data.shown,
                    data.has_more,
                    data.loading_more,
                    data.load_more_error.clone(),
                );
                let store = self.store.read(cx);
                let hide_lib = store.prefs().hide_library_feed;
                let filtered: Vec<Value> = data
                    .items
                    .iter()
                    .filter(|m| {
                        !hide_lib
                            || !store.in_visible_library(
                                crate::store::Area::Library,
                                &source.id,
                                m["url"].as_str().unwrap_or_default(),
                            )
                    })
                    .cloned()
                    .collect();
                let visible_total = filtered.len();
                let list: Vec<Value> = filtered.into_iter().take(shown_limit).collect();
                let has_more = server_more || visible_total > shown_limit;
                let shelf_x = (-f32::from(self.shelves[i].offset().x) / crate::zoom()).max(0.);
                let stride = CARD + CARD_GAP;
                let h_first = (shelf_x / stride).floor() as usize;
                let h_vis = ((view_w / stride).ceil() as usize).max(4);
                let h_lo = h_first.saturating_sub(4);
                let h_hi = h_first + h_vis + 8;
                self.h_bands[i].set((h_lo, h_hi));
                let mut cards: Vec<AnyElement> = list
                    .into_iter()
                    .enumerate()
                    .map(|(j, manga)| {
                        let url = manga["thumbnailUrl"].as_str().map(str::to_string);
                        let murl = manga["url"].as_str().unwrap_or_default();
                        let (in_lib, title, ov_cov, ov_gen) = {
                            let st = self.store.read(cx);
                            let in_lib = st.in_visible_library(crate::store::Area::Library, &source.id, murl);
                            let raw = manga["title"].as_str().unwrap_or("Untitled");
                            let title = if in_lib { st.display_title(&source.id, murl, raw).to_string() } else { raw.to_string() };
                            let ov_cov = in_lib.then(|| st.override_cover(&source.id, murl)).flatten();
                            (in_lib, title, ov_cov, st.overrides_gen())
                        };
                        let ov_key = ov_cov.as_ref().map(|p| format!("ovcover:{ov_gen}:{}", p.display()));
                        let image = if near_vertical && j >= h_lo && j <= h_hi {
                            if let (Some(path), Some(key)) = (ov_cov, ov_key.as_deref()) {
                                self.covers.get(&self.cache, Some(Fetch::File(path)), Some(key), |f: &mut Feed| &mut f.covers, cx)
                            } else {
                                self.covers.get(&self.cache, Some(Fetch::Cover(source.clone())), url.as_deref(), |f: &mut Feed| &mut f.covers, cx)
                            }
                        } else if let Some(key) = ov_key.as_deref() {
                            self.covers.peek(&self.cache, Some(key), cx)
                        } else {
                            self.covers.peek(&self.cache, url.as_deref(), cx)
                        };
                        let title_tip = title.clone();
                        let (open_src, open_manga) = (source.clone(), manga.clone());
                        let (menu_src, menu_manga) = (source.clone(), manga.clone());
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
                        ui::series_card_frame(SharedString::from(format!("feed-{i}-{j}")), &r)
                            .w(u(CARD))
                            .flex_none()
                            .cursor_pointer()
                            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
                            .when(!framed, |d| d.hover(|s| s.opacity(0.92)))
                            .on_mouse_down(gpui::MouseButton::Right, move |ev, _, cx| {
                                crate::menu::show(menu_src.clone(), menu_manga.clone(), None, ev.position, cx)
                            })
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                            .child(
                                div()
                                    .relative()
                                    .rounded(u(art_rad))
                                    .overflow_hidden()
                                    .child(mark_in_library(cover(image, &title, cover_w, cover_h, 0), in_lib))
                                    .children(scrim_el),
                            )
                            .when(!scrim, |d| {
                                d.child(
                                    div()
                                        .min_h(u(if divider_card && r.edge_style != design::EdgeStyle::SolidFill { 38. } else { 34. }))
                                        .px(u(if framed { 2. } else { 0. }))
                                        .when(divider_card && r.edge_style != design::EdgeStyle::SolidFill, |d| {
                                            d.pt(u(4.)).border_t_1().border_color(rgb(theme::rule()))
                                        })
                                        .text_size(u(12.))
                                        .line_height(u(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(title),
                                )
                            })
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(OpenManga { source: open_src.clone(), manga: open_manga.clone() });
                            }))
                            .into_any_element()
                    })
                    .collect();
                let all_hidden_by_lib = cards.is_empty() && !data.items.is_empty();
                if all_hidden_by_lib {
                    div()
                        .py(u(6.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(10.))
                        .child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child("All fetched releases are in your library."))
                        .when(has_more, |d| {
                            d.child(
                                ui::action_button_compact(
                                    SharedString::from(format!("feed-more-empty-{}", source.id)),
                                    if loading_more { "Loading…" } else if lm_err.is_some() { "Retry next page" } else { "Load more" },
                                    ui::ButtonTone::Secondary,
                                )
                                .when(loading_more, |b| b.opacity(0.6).cursor_default())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !loading_more {
                                        this.load_more(i, cx);
                                    }
                                })),
                            )
                        })
                        .when_some(lm_err, |d, e| {
                            d.child(div().text_size(u(12.)).text_color(rgb(theme::danger_text())).child(e))
                        })
                        .into_any_element()
                } else {
                    if has_more {
                        let more_label = if loading_more {
                            "Loading…"
                        } else if lm_err.is_some() {
                            "Retry"
                        } else {
                            "Load more"
                        };
                        let title_h = if scrim {
                            0.
                        } else if divider_card && r.edge_style != crate::design::EdgeStyle::SolidFill {
                            38. + (8. * r.density_pad_scale).round()
                        } else {
                            34. + (8. * r.density_pad_scale).round()
                        };
                        let tile_h = cover_h + title_h + if framed { (6. * r.density_pad_scale).round() * 2. } else { 0. };
                        let more_tile = {
                            let tile = div()
                                .id(SharedString::from(format!("feed-more-{}", source.id)))
                                .w(u(CARD))
                                .h(u(tile_h))
                                .flex_none()
                                .rounded(u(if divider_card { r.radii.ctrl } else { r.radii.card }))
                                .bg(rgb(theme::surface()));
                            if framed {
                                ui::apply_surface_rim(tile, &r, r.radii.card)
                            } else {
                                ui::apply_overlay_rim_stateful(tile, &r)
                            }
                        }
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(u(6.))
                        .px(u(8.))
                        .when(loading_more, |d| d.opacity(0.6).cursor_default())
                        .when(!loading_more, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                        .child({
                            let svg_el = gpui::svg()
                                .path(if loading_more || lm_err.is_some() {
                                    "icons/refresh.svg"
                                } else {
                                    "icons/chevron.svg"
                                })
                                .size(u(16.))
                                .text_color(rgb(if lm_err.is_some() { theme::danger_text() } else { theme::accent_text() }));
                            if loading_more {
                                use gpui::AnimationExt;
                                svg_el
                                    .with_animation(
                                        SharedString::from(format!("feed-more-spin-{}", source.id)),
                                        gpui::Animation::new(std::time::Duration::from_millis(900)).repeat(),
                                        |el, t| {
                                            el.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                                std::f32::consts::TAU * t,
                                            )))
                                        },
                                    )
                                    .into_any_element()
                            } else if lm_err.is_some() {
                                svg_el.into_any_element()
                            } else {
                                svg_el
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2)))
                                    .into_any_element()
                            }
                        })
                        .child(div().text_size(u(12.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::muted())).child(more_label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !loading_more {
                                this.load_more(i, cx);
                            }
                        }));
                        let more_tile = if let Some(err) = lm_err {
                            more_tile.tooltip(move |_, cx| cx.new(|_| crate::Tip(err.clone().into())).into()).into_any_element()
                        } else {
                            more_tile.into_any_element()
                        };
                        cards.push(more_tile);
                    }
                    if cards.is_empty() {
                        div().text_size(u(13.)).text_color(rgb(theme::muted())).child("No releases returned.").into_any_element()
                    } else {
                        let group = SharedString::from(format!("feed-shelf-{}", source.id));
                        let pad_top = if framed { (6. * r.density_pad_scale).round() } else { 0. };
                        let border_top = if r.families.cards == design::Variant::D && r.edge_style != design::EdgeStyle::SolidFill { 1. } else { 0. };
                        let z = crate::zoom().max(0.1);
                        let shelf_max_x = f32::from(self.shelves[i].max_offset().x) / z;
                        let can_left = shelf_x > 2.;
                        let can_right = shelf_max_x > 2. && shelf_x < shelf_max_x - 2.;
                        let arrow = |dir: i32| {
                            let left = dir < 0;
                            let id = SharedString::from(format!("feed-arr-{}-{dir}", source.id));
                            crate::library::shelf_arrow(id, if left { "‹" } else { "›" }, left, group.clone(), cx.listener(move |this, _, _, cx| {
                                this.page(i, dir, cx);
                                cx.stop_propagation();
                            }))
                            .top(u(pad_top + border_top))
                            .h(u(cover_h))
                        };
                        let h_band = self.h_bands[i].clone();
                        let shelf_handle = self.shelves[i].clone();
                        div()
                            .relative()
                            .flex()
                            .group(group.clone())
                            .child(
                                div()
                                    .id(SharedString::from(format!("feed-row-{}", source.id)))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .gap(u(CARD_GAP))
                                    .overflow_x_scroll()
                                    .restrict_scroll_to_axis()
                                    .track_scroll(&self.shelves[i])
                                    .on_scroll(cx.listener(move |_, _, _, cx| {
                                        let z = crate::zoom().max(0.1);
                                        let sx = (-f32::from(shelf_handle.offset().x) / z).max(0.);
                                        let mx = f32::from(shelf_handle.max_offset().x) / z;
                                        let now_left = sx > 2.;
                                        let now_right = mx > 2. && sx < mx - 2.;
                                        let first = (sx / stride).floor() as usize;
                                        let band = (first.saturating_sub(4), first + h_vis + 8);
                                        if h_band.get() != band || now_left != can_left || now_right != can_right {
                                            h_band.set(band);
                                            cx.notify();
                                        }
                                    }))
                                    .pb(u(6.))
                                    .children(cards),
                            )
                            .when(can_left, |d| d.child(arrow(-1)))
                            .when(can_right, |d| d.child(arrow(1)))
                            .into_any_element()
                    }
                }
            }
        };
        let see_all = matches!(&self.rows[i].1, ShelfState::Loaded(d) if !d.items.is_empty()).then(|| {
            let source_id = source.id.clone();
            div()
                .id(SharedString::from(format!("feed-all-{}", source.id)))
                .cursor_pointer()
                .text_color(rgb(theme::accent_text()))
                .hover(|s| s.text_color(rgb(theme::text())))
                .child(div().flex().items_center().gap(u(3.)).child("See all").child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(theme::accent_text())).with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2)))))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(SeeAll { source_id: source_id.clone(), query: String::new() });
                }))
        });
        div()
            .pt(u(24.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(14.))
                    .font_family(crate::fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .child(label.to_uppercase())
                    .children(see_all),
            )
            .child(body)
            .into_any_element()
    }

    fn category_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let r = design::resolved();
        let mut cat_names: Vec<String> = self
            .store
            .read(cx)
            .prefs()
            .library_options
            .source_categories
            .keys()
            .filter(|k| !k.is_empty())
            .cloned()
            .collect();
        cat_names.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
        let managing = self.manage_cat.clone().filter(|m| cat_names.contains(m));
        let (browsable, known_ids, reg_ready): (Vec<(String, String)>, HashSet<String>, bool) = {
            let reg = self.registry.read(cx);
            let b: Vec<(String, String)> = reg
                .browsable(self.store.read(cx))
                .into_iter()
                .filter(|s| s.id != crate::local::SOURCE_ID)
                .map(|s| (s.id, s.name))
                .collect();
            let mut k: HashSet<String> = reg.sources.iter().map(|s| s.id.clone()).collect();
            k.insert(crate::local::SOURCE_ID.to_string());
            (b, k, reg.ready)
        };
        let assigned: Vec<String> = managing
            .as_ref()
            .and_then(|m| self.store.read(cx).prefs().library_options.source_categories.get(m).cloned())
            .unwrap_or_default();
        // Wait until extensions finish loading before labeling source IDs unavailable.
        let orphans: Vec<String> = if reg_ready {
            assigned
                .iter()
                .filter(|id| !known_ids.contains(*id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        if self.last_deleted_cat.as_ref().is_some_and(|(_, _, t)| t.elapsed() >= std::time::Duration::from_secs(8)) {
            self.last_deleted_cat = None;
        }
        let undo_deleted = self.last_deleted_cat.as_ref().map(|(n, ids, _)| (n.clone(), ids.clone()));
        ui::apply_surface_rim(
            div()
                .relative()
                .mt(u(10.))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::surface())),
            &r,
            r.radii.card,
        )
        .child(
            div()
                .id("feed-cat-editor-scroll")
                .track_scroll(&self.cat_editor_scroll)
                .max_h(u(340.))
                .overflow_y_scroll()
                .p(u(14.))
                .pr(u(14. + crate::ui::dynamic_scroll_gutter(f32::from(self.cat_editor_scroll.max_offset().y))))
                .flex()
                .flex_col()
                .gap(u(10.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(8.))
                .child(ui::section_label("SOURCE CATEGORIES", Some(cat_names.len())))
                .child(
                    ui::icon_button_compact("feed-cat-close", "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Close".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit_cats = false;
                            this.confirm_del_cat = None;
                            this.confirm_del_task = None;
                            this.cat_note.clear();
                            cx.notify();
                        })),
                ),
        )
        .when_some(undo_deleted, |d, (del_name, del_ids)| {
            d.child(
                div()
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(r.radii.btn))
                    .bg(rgb(theme::bg()))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(div().min_w_0().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(format!("Removed category “{del_name}”.")))
                    .child(
                        ui::action_button_compact("feed-cat-undo", "Undo", ui::ButtonTone::AccentText).on_click(cx.listener(move |this, _, _, cx| {
                            let (n, ids) = (del_name.clone(), del_ids.clone());
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    p.library_options.source_categories.insert(n.clone(), ids.clone());
                                });
                            });
                            this.last_deleted_cat = None;
                            cx.notify();
                        })),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .child(div().flex_1().min_w_0().child(self.cat_input.clone()))
                .child(
                    ui::action_button_compact("feed-cat-add", "Add", ui::ButtonTone::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.add_source_cat(cx))),
                ),
        )
        .when(!self.cat_note.is_empty(), |d| {
            d.child(div().text_size(u(11.5)).text_color(rgb(theme::danger_text())).child(self.cat_note.clone()))
        })
        .when(!cat_names.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap(u(4.)).children(cat_names.into_iter().map(|cname| {
                let on = managing.as_deref() == Some(cname.as_str());
                let c_pick = cname.clone();
                ui::filter_chip_compact(SharedString::from(format!("feed-cat-pick-{cname}")), cname, on).on_click(cx.listener(move |this, _, _, cx| {
                    if on {
                        this.manage_cat = None;
                    } else {
                        this.manage_cat = Some(c_pick.clone());
                        this.rename_input.update(cx, |i, cx| i.set_text(c_pick.clone(), cx));
                    }
                    this.confirm_del_cat = None;
                    this.confirm_del_task = None;
                    this.cat_note.clear();
                    cx.notify();
                }))
            })))
        })
        .when_some(managing, |d, mname| {
            let armed = self.confirm_del_cat.as_ref().is_some_and(|(k, t)| k == &mname && t.elapsed() < ui::CONFIRM_FOR);
            let m_del = mname.clone();
            let m_assign = mname.clone();
            d.child(
                div()
                    .pt(u(8.))
                    .border_t_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(div().flex_1().min_w(u(140.)).child(self.rename_input.clone()))
                            .child(
                                ui::action_button_compact("feed-cat-rename", "Rename", ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| this.rename_source_cat(cx))),
                            )
                            .child(
                                ui::confirm_button_compact("feed-cat-del", "Delete", "Confirm?", armed)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let is_armed = this.confirm_del_cat.as_ref().is_some_and(|(k, t)| k == &m_del && t.elapsed() < ui::CONFIRM_FOR);
                                        if !is_armed {
                                            let stamp = std::time::Instant::now();
                                            let key = m_del.clone();
                                            this.confirm_del_cat = Some((key.clone(), stamp));
                                            this.confirm_del_task = Some(cx.spawn(async move |this, cx| {
                                                cx.background_executor().timer(ui::CONFIRM_FOR).await;
                                                let _ = this.update(cx, |this, cx| {
                                                    if this.confirm_del_cat.as_ref().is_some_and(|(k, t)| k == &key && *t == stamp) {
                                                        this.confirm_del_cat = None;
                                                        this.confirm_del_task = None;
                                                        cx.notify();
                                                    }
                                                });
                                            }));
                                            return cx.notify();
                                        }
                                        this.confirm_del_cat = None;
                                        this.confirm_del_task = None;
                                        let mut removed_ids = Vec::new();
                                        this.store.update(cx, |s, cx| {
                                            s.edit_prefs(cx, |p| {
                                                if let Some(ids) = p.library_options.source_categories.remove(&m_del) {
                                                    removed_ids = ids;
                                                }
                                            });
                                        });
                                        let del_stamp = std::time::Instant::now();
                                        this.last_deleted_cat = Some((m_del.clone(), removed_ids, del_stamp));
                                        cx.spawn(async move |this, cx| {
                                            cx.background_executor().timer(std::time::Duration::from_secs(8)).await;
                                            let _ = this.update(cx, |this, cx| {
                                                if this.last_deleted_cat.as_ref().is_some_and(|(_, _, t)| *t == del_stamp) {
                                                    this.last_deleted_cat = None;
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .detach();
                                        if this.filter_category.as_deref() == Some(m_del.as_str()) {
                                            this.filter_category = None;
                                        }
                                        this.manage_cat = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .id("feed-cat-chips-scroll")
                                    .track_scroll(&self.cat_chips_scroll)
                                    .max_h(u(140.))
                                    .overflow_y_scroll()
                                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                                    .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.cat_chips_scroll.max_offset().y))))
                                    .flex()
                                    .flex_wrap()
                                    .gap(u(4.))
                                    .children(browsable.into_iter().map(|(sid, sname)| {
                                        let has = assigned.contains(&sid);
                                        let m_tg = m_assign.clone();
                                        let id = SharedString::from(format!("feed-cat-src-{sid}"));
                                        ui::filter_chip_compact(id, sname, has).on_click(cx.listener(move |this, _, _, cx| {
                                            let (m_tg, sid) = (m_tg.clone(), sid.clone());
                                            this.store.update(cx, |s, cx| {
                                                s.edit_prefs(cx, |p| {
                                                    let entry = p.library_options.source_categories.entry(m_tg).or_default();
                                                    if entry.iter().any(|x| x == &sid) {
                                                        entry.retain(|x| x != &sid);
                                                    } else {
                                                        entry.push(sid);
                                                        entry.sort();
                                                        entry.dedup();
                                                    }
                                                });
                                            });
                                            cx.notify();
                                        }))
                                    })),
                            )
                            .child(crate::scrollbar("feed-cat-chips-bar", self.cat_chips_scroll.clone())),
                    )
                    .when(!orphans.is_empty(), |d| {
                        let m_clean = mname.clone();
                        let orphan_word = if orphans.len() == 1 { "unavailable source" } else { "unavailable sources" };
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(6.))
                                .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(format!("{} {orphan_word} in this category", orphans.len())))
                                .child(
                                    ui::action_button_compact("feed-cat-prune", "Remove unavailable", ui::ButtonTone::Secondary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let m_clean = m_clean.clone();
                                            let orphans = orphans.clone();
                                            this.store.update(cx, |s, cx| {
                                                s.edit_prefs(cx, |p| {
                                                    if let Some(entry) = p.library_options.source_categories.get_mut(&m_clean) {
                                                        entry.retain(|id| !orphans.contains(id));
                                                    }
                                                });
                                            });
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
        }),
        )
        .child(crate::scrollbar("feed-cat-editor-bar", self.cat_editor_scroll.clone()))
        .into_any_element()
    }
}

impl Render for Feed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Re-filter live against current browsable sources so NSFW/uninstall changes apply immediately.
        let (live_ids, total_installed) = {
            let reg = self.registry.read(cx);
            let ids: HashSet<String> = reg
                .browsable(self.store.read(cx))
                .into_iter()
                .filter(|s| s.id != crate::local::SOURCE_ID)
                .map(|s| s.id)
                .collect();
            let inst = reg.sources.iter().filter(|s| s.id != crate::local::SOURCE_ID).count();
            (ids, inst)
        };
        let source_cats = self.store.read(cx).prefs().library_options.source_categories.clone();
        if let Some(fc) = &self.filter_category
            && !source_cats.contains_key(fc)
        {
            self.filter_category = None;
        }
        let mut cat_names: Vec<String> = source_cats.keys().cloned().collect();
        cat_names.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
        let cat_filter = self.filter_category.as_ref().and_then(|c| source_cats.get(c));
        let live_indices: Vec<usize> = (0..self.rows.len())
            .filter(|&i| live_ids.contains(&self.rows[i].0.id))
            .collect();
        if let Some(fs) = &self.filter_source
            && (!live_indices.iter().any(|&i| &self.rows[i].0.id == fs)
                || cat_filter.is_some_and(|ids| !ids.contains(fs)))
        {
            self.filter_source = None;
        }
        let source_chips: Vec<(String, String)> = {
            let reg = self.registry.read(cx);
            live_indices
                .iter()
                .filter(|&&i| cat_filter.is_none_or(|ids| ids.contains(&self.rows[i].0.id)))
                .map(|&i| {
                    let s = &self.rows[i].0;
                    let name = reg.source(&s.id).map_or_else(|| s.name.clone(), |live| live.name);
                    (s.id.clone(), name)
                })
                .collect()
        };
        let order: Vec<usize> = live_indices
            .iter()
            .copied()
            .filter(|&i| self.filter_source.as_deref().is_none_or(|id| self.rows[i].0.id == id))
            .filter(|&i| cat_filter.is_none_or(|ids| ids.contains(&self.rows[i].0.id)))
            .collect();
        let done = live_indices
            .iter()
            .filter(|&&i| !matches!(self.rows[i].1, ShelfState::Loading))
            .count();
        let note = if live_indices.is_empty() {
            if total_installed > 0 { "filtered out".to_string() } else { "no sources yet".to_string() }
        } else if done < live_indices.len() {
            format!("Checking {done}/{}", live_indices.len())
        } else if self.filter_category.is_some() || self.filter_source.is_some() {
            format!("{} shown", order.len())
        } else {
            "latest releases".to_string()
        };
        let vp = window.viewport_size();
        let z = crate::zoom().max(0.1);
        let view_h = f32::from(vp.height) / z;
        let view_w = crate::content_width(window) / z;
        let scroll_y = (-f32::from(self.scroll.offset().y) / z).max(0.);
        let r_est = design::resolved();
        let cover_h_est = ui::series_card_cover_w(CARD, &r_est) * CARD_H / CARD_W;
        let full_row_h = (cover_h_est + if r_est.families.cards == design::Variant::C { 56. } else { 98. }).max(180.);
        let hide_lib = self.store.read(cx).prefs().hide_library_feed;
        let header_offset = if self.edit_cats {
            let chip_rows = ((source_chips.len().max(1) + cat_names.len()) as f32 / 5.).ceil();
            let manage_h = if self.manage_cat.is_some() { 160. + chip_rows * 28. } else { 0. };
            160. + manage_h + (cat_names.len() as f32 / 5.).ceil() * 28.
        } else {
            110. + ((source_chips.len() + cat_names.len()) as f32 / 7.).floor() * 28.
        };
        let mut row_ranges: Vec<(f32, f32)> = Vec::with_capacity(order.len());
        let mut y_acc = header_offset;
        for &i in &order {
            let h = match &self.rows[i].1 {
                ShelfState::Loaded(d) if !d.items.is_empty() && hide_lib && self.filtered_count(&self.rows[i].0.id, &d.items, cx) == 0 => 92.,
                ShelfState::Loaded(d) if d.items.is_empty() && !d.has_more => 84.,
                ShelfState::Failed(_) => 84.,
                _ => full_row_h,
            };
            row_ranges.push((y_acc, y_acc + h));
            y_acc += h;
        }
        let v_margin = full_row_h.max(600.);
        let v_lo = (scroll_y - v_margin).max(0.);
        let v_hi = scroll_y + view_h + v_margin;
        let band_idx = (
            row_ranges.iter().position(|&(_, y1)| y1 >= v_lo).unwrap_or(row_ranges.len()),
            row_ranges.iter().rposition(|&(y0, _)| y0 <= v_hi).map_or(0, |k| k + 1),
        );
        self.v_band.set(band_idx);
        let rows: Vec<AnyElement> = order
            .iter()
            .copied()
            .enumerate()
            .map(|(pos, i)| {
                let (y0, y1) = row_ranges[pos];
                self.row(i, y1 >= v_lo && y0 <= v_hi, view_w, cx)
            })
            .collect();
        let v_band = self.v_band.clone();
        let v_scroll = self.scroll.clone();
        let cat_editor_el = self.edit_cats.then(|| self.category_editor(cx));
        let page = div()
            .id("feed-scroll")
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(move |_, _, _, cx| {
                let sy = (-f32::from(v_scroll.offset().y) / crate::zoom()).max(0.);
                let lo_y = (sy - v_margin).max(0.);
                let hi_y = sy + view_h + v_margin;
                let band = (
                    row_ranges.iter().position(|&(_, y1)| y1 >= lo_y).unwrap_or(row_ranges.len()),
                    row_ranges.iter().rposition(|&(y0, _)| y0 <= hi_y).map_or(0, |k| k + 1),
                );
                if v_band.get() != band {
                    v_band.set(band);
                    cx.notify();
                }
            }))
            .px(u(PAD))
            .pt(u(ui::TOP_PAD))
            .pb(u(40.))
            .child(ui::page_header_bar(
                "Feed",
                (!live_indices.is_empty()).then(|| (SharedString::from(if live_indices.len() == 1 { "1 source".into() } else { format!("{} sources", live_indices.len()) }), ui::StatusTone::Accent)),
                Some(note.into()),
                vec![
                    ui::action_button(
                        "feed-edit-cats",
                        if self.edit_cats { "Done" } else { "Categories" },
                        if self.edit_cats { ui::ButtonTone::AccentText } else { ui::ButtonTone::Secondary },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.edit_cats = !this.edit_cats;
                        this.confirm_del_cat = None;
                        this.confirm_del_task = None;
                        this.cat_note.clear();
                        cx.notify();
                    }))
                    .into_any_element(),
                    ui::toggle_switch("feed-hide", self.store.read(cx).prefs().hide_library_feed, Some("Hide in library".into()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_library_feed = !p.hide_library_feed));
                        }))
                        .into_any_element(),
                    ui::action_button("feed-refresh", "Refresh", ui::ButtonTone::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
                        .into_any_element(),
                ],
            ))
            .children(cat_editor_el)
            .when(source_chips.len() > 1 || !cat_names.is_empty(), |d| {
                let has_cats = !cat_names.is_empty();
                let show_src_div = !source_chips.is_empty() && (source_chips.len() > 1 || has_cats);
                let tab_div = || div().flex_none().self_center().w(gpui::px(1.)).h(u(16.)).mx(u(4.)).bg(rgb(theme::rule()));
                d.child(
                    div()
                        .pt(u(14.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(4.))
                        .child(ui::scope_tab("feed-src-all", "All sources", None, self.filter_source.is_none() && self.filter_category.is_none()).on_click(cx.listener(|this, _, _, cx| {
                            this.filter_source = None;
                            this.filter_category = None;
                            cx.notify();
                        })))
                        .children(cat_names.into_iter().enumerate().map(|(ci, cname)| {
                            let on = self.filter_category.as_deref() == Some(cname.as_str());
                            let cname_c = cname.clone();
                            let id = SharedString::from(format!("feed-scat-item-{cname}"));
                            let chip = ui::scope_tab(id, cname, None, on).on_click(cx.listener(move |this, _, _, cx| {
                                this.filter_source = None;
                                this.filter_category = if on { None } else { Some(cname_c.clone()) };
                                cx.notify();
                            }));
                            if ci == 0 && has_cats {
                                div().flex().items_center().gap(u(4.)).child(tab_div()).child(chip).into_any_element()
                            } else {
                                chip.into_any_element()
                            }
                        }))
                        .children(source_chips.into_iter().enumerate().map(|(si, (sid, sname))| {
                            let on = self.filter_source.as_deref() == Some(sid.as_str());
                            let id = SharedString::from(format!("feed-src-item-{sid}"));
                            let chip = ui::scope_tab(id, sname, None, on).on_click(cx.listener(move |this, _, _, cx| {
                                this.filter_source = if on { None } else { Some(sid.clone()) };
                                cx.notify();
                            }));
                            if si == 0 && show_src_div {
                                div().flex().items_center().gap(u(4.)).child(tab_div()).child(chip).into_any_element()
                            } else {
                                chip.into_any_element()
                            }
                        })),
                )
            })
            .when(rows.is_empty(), |d| {
                let (icon, heading, body, cta): (&'static str, &'static str, &'static str, AnyElement) = if !live_indices.is_empty() {
                    (
                        "icons/search.svg",
                        "No sources match this filter",
                        "Pick another source category or click All sources to see every enabled feed.",
                        ui::action_button("feed-empty-all", "All sources", ui::ButtonTone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_source = None;
                                this.filter_category = None;
                                cx.notify();
                            }))
                            .into_any_element(),
                    )
                } else if total_installed > 0 {
                    (
                        "icons/search.svg",
                        "All sources are currently filtered out",
                        "Check your enabled languages, sites, or NSFW filters in Settings or Browse.",
                        ui::action_button("feed-empty-settings", "Open Settings", ui::ButtonTone::Primary)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::ShowSettings), cx);
                            })
                            .into_any_element(),
                    )
                } else {
                    (
                        "icons/icon-folder.svg",
                        "Nothing in your Feed yet",
                        "Install extensions to pull latest releases from your sources here.",
                        ui::action_button("feed-empty-ext", "Browse extensions", ui::ButtonTone::Primary)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::ShowExtensions), cx);
                            })
                            .into_any_element(),
                    )
                };
                d.child(ui::empty_state(icon, heading, body, Some(cta)))
            })
            .children(rows);
        div().relative().size_full().child(page).child(crate::scrollbar("feed-scroll", self.scroll.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_manga_items_drops_intra_page_and_cross_page_duplicates() {
        let mut seen = HashSet::new();
        let page1 = vec![
            json!({ "url": "/a", "title": "Alpha" }),
            json!({ "url": "/a", "title": "Alpha dup" }),
            json!({ "url": "", "title": "NoUrl" }),
            json!({ "url": "", "title": "NoUrl" }),
            json!({ "url": "", "title": "" }),
        ];
        let kept1 = dedup_manga_items(&mut seen, page1);
        assert_eq!(kept1.len(), 2);
        let page2 = vec![
            json!({ "url": "/a", "title": "Alpha again" }),
            json!({ "url": "/b", "title": "Beta" }),
            json!({ "url": "/b", "title": "Beta dup" }),
        ];
        let kept2 = dedup_manga_items(&mut seen, page2);
        assert_eq!(kept2.len(), 1);
        assert_eq!(kept2[0]["url"], "/b");
    }
}

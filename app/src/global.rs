//! One search across every source you browse, each source's first page as a row of covers.

use crate::browse::OpenManga;
use crate::covers::{CARD_H, CARD_W, Covers, Fetch, cover, mark_in_library};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::store::Store;
use crate::{Source, heading, theme, u};
use gpui::{
    ScrollHandle,
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder, rgb,
};
use std::collections::HashMap;
use serde_json::{Value, json};

const PAD: f32 = crate::ui::PAGE_PAD;
const CARD: f32 = 120.;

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
    /// The arrow slide running on each row
    slides: HashMap<usize, Task<()>>,
    covers: Covers,
    /// Bumped per search so late answers from the last one are dropped.
    generation: u64,
    recent: Vec<String>,
    pinned_only: bool,
    has_results: bool,
    _subs: Vec<Subscription>,
}

/// Asks for one source's own page with the same search, which loads every result
pub struct SeeAll {
    pub source_id: String,
    pub query: String,
}

impl EventEmitter<OpenManga> for GlobalSearch {}
impl EventEmitter<SeeAll> for GlobalSearch {}

impl GlobalSearch {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("Search every source…", cx));
        let subs = vec![cx.subscribe(&input, |this, input, _: &InputEvent, cx| {
            let q = input.read(cx).text.trim().to_string();
            this.search(q, cx);
        }), cx.observe(&store, |_, _, cx| cx.notify())];
        GlobalSearch { registry, store, cache, input, query: String::new(), rows: vec![], scroll: ScrollHandle::new(), shelves: vec![], slides: Default::default(), covers: Covers::default(), generation: 0, recent: vec![], pinned_only: false, has_results: false, _subs: subs }
    }

    pub fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if query.is_empty() {
            return;
        }
        self.input.update(cx, |i, cx| i.set_text(query.clone(), cx));
        self.recent.retain(|r| r != &query);
        self.recent.insert(0, query.clone());
        self.recent.truncate(8);
        self.query = query.clone();
        self.generation += 1;
        let generation = self.generation;
        let registry = self.registry.read(cx);
        let store = self.store.read(cx);
        let pinned = &store.prefs().pinned;
        let mut sources: Vec<Source> = registry
            .browsable(store)
            .iter()
            .filter(|s| !self.pinned_only || pinned.contains(&s.pkg))
            .filter_map(|s| registry.source(&s.id))
            .collect();
        if sources.is_empty() && self.pinned_only {
            sources = registry.browsable(store).iter().filter_map(|s| registry.source(&s.id)).collect();
        }
        self.rows = sources.iter().map(|s| (s.clone(), Results::Loading)).collect();
        self.scroll = ScrollHandle::new();
        self.shelves = sources.iter().map(|_| ScrollHandle::new()).collect();
        self.slides.clear();
        // All at once, so slow sites don't hold up the rest.
        for (i, source) in sources.into_iter().enumerate() {
            let query = query.clone();
            cx.spawn(async move |this, cx| {
                let result = if source.id == crate::local::SOURCE_ID {
                    let dir = this.read_with(cx, |this, cx| this.store.read(cx).local_dir()).ok();
                    let Some(dir) = dir else { return };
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
            })
            .detach();
        }
        cx.notify();
    }

    fn page(&mut self, i: usize, dir: i32, cx: &mut Context<Self>) {
        if let Some(slide) = crate::library::page_shelf(self.shelves[i].clone(), dir, cx) {
            self.slides.insert(i, slide);
        }
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let source = self.rows[i].0.clone();
        let label = if source.lang.is_empty() || source.lang == "en" { source.name.clone() } else { format!("{} · {}", source.name, source.lang) };
        let body: AnyElement = match &self.rows[i].1 {
            Results::Loading => div().h(u(CARD * CARD_H / CARD_W)).flex().items_center().text_color(rgb(theme::faint())).child("Searching…").into_any_element(),
            Results::Failed(e) => div().text_size(u(13.)).text_color(rgb(theme::accent_text())).child(e.clone()).into_any_element(),
            Results::Found(list) if list.is_empty() => div().text_size(u(13.)).text_color(rgb(theme::faint())).child("Nothing found").into_any_element(),
            Results::Found(list) => {
                let list = list.clone();
                let cards: Vec<AnyElement> = list
                    .into_iter()
                    .enumerate()
                    .map(|(j, manga)| {
                        let title = manga["title"].as_str().unwrap_or("Untitled").to_string();
                        let url = manga["thumbnailUrl"].as_str().map(str::to_string);
                        let murl = manga["url"].as_str().unwrap_or_default();
                        let in_lib = self.store.read(cx).in_library(&source.id, murl);
                        let image = self.covers.get(&self.cache, Some(Fetch::Cover(source.clone())), url.as_deref(), |g: &mut GlobalSearch| &mut g.covers, cx);
                        let source = source.clone();
                        let (menu_source, menu_manga) = (source.clone(), manga.clone());
                        div()
                            .id(SharedString::from(format!("g-{i}-{j}")))
                            .w(u(CARD))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .cursor_pointer()
                            .on_mouse_down(gpui::MouseButton::Right, move |ev, _, cx| crate::menu::show(menu_source.clone(), menu_manga.clone(), None, ev.position, cx))
                            .child(mark_in_library(cover(image, &title, CARD, CARD * CARD_H / CARD_W, 0), in_lib))
                            .child(div().text_size(u(12.5)).font_weight(FontWeight::MEDIUM).line_clamp(2).child(title))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenManga { source: source.clone(), manga: manga.clone() })))
                            .into_any_element()
                    })
                    .collect();
                let group = SharedString::from(format!("g-shelf-{i}"));
                let arrow = |dir: i32| {
                    let left = dir < 0;
                    let id = SharedString::from(format!("g-arrow-{i}-{dir}"));
                    crate::library::shelf_arrow(id, if left { "‹" } else { "›" }, left, group.clone(), cx.listener(move |this, _, _, cx| {
                        this.page(i, dir, cx);
                        cx.stop_propagation();
                    }))
                    // Centred on the cover, leaving the title below it out
                    .h(u(CARD * CARD_H / CARD_W))
                };
                let (back, on) = (arrow(-1), arrow(1));
                div()
                    .relative()
                    .flex()
                    .group(group.clone())
                    .child(div().id(SharedString::from(format!("g-row-{i}"))).flex_1().min_w_0().flex().gap(u(14.)).overflow_x_scroll().restrict_scroll_to_axis().track_scroll(&self.shelves[i]).pb(u(6.)).children(cards))
                    .child(back)
                    .child(on)
                    .into_any_element()
            }
        };
        let see_all = matches!(&self.rows[i].1, Results::Found(l) if !l.is_empty()).then(|| {
            let (source_id, query) = (source.id.clone(), self.query.clone());
            div()
                .id(SharedString::from(format!("g-all-{i}")))
                .cursor_pointer()
                .text_color(rgb(theme::accent_text()))
                .hover(|s| s.text_color(rgb(theme::text())))
                .child("See all ›")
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let done = self.rows.iter().filter(|(_, r)| !matches!(r, Results::Loading)).count();
        let note = if self.query.is_empty() {
            String::new()
        } else if done < self.rows.len() {
            format!("“{}” · {done} of {} sources", self.query, self.rows.len())
        } else {
            format!("“{}” · {} sources", self.query, self.rows.len())
        };
        // Sources with results first, so the useful rows are at the top.
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if self.has_results {
            order.retain(|&i| matches!(&self.rows[i].1, Results::Found(list) if !list.is_empty()));
        }
        order.sort_by_key(|&i| match &self.rows[i].1 {
            Results::Found(l) if !l.is_empty() => 0,
            Results::Loading => 1,
            _ => 2,
        });
        let rows: Vec<AnyElement> = order.into_iter().map(|i| self.row(i, cx)).collect();
        let recent = self.recent.clone();
        let (total_sources, pinned_count) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let all = reg.browsable(store);
            let p = all.iter().filter(|s| store.prefs().pinned.contains(&s.pkg)).count();
            (all.len(), p)
        };
        let pinned_only = self.pinned_only;
        let scope_chips = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(crate::catalog::chip("gs-scope-all", format!("All · {total_sources}"), !pinned_only).on_click(cx.listener(|this, _, _, cx| {
                this.pinned_only = false;
                let q = this.query.clone();
                if !q.is_empty() {
                    this.search(q, cx);
                } else {
                    cx.notify();
                }
            })))
            .when(pinned_count > 0, |d| {
                d.child(crate::catalog::chip("gs-scope-pinned", format!("Pinned · {pinned_count}"), pinned_only).on_click(cx.listener(|this, _, _, cx| {
                    this.pinned_only = true;
                    let q = this.query.clone();
                    if !q.is_empty() {
                        this.search(q, cx);
                    } else {
                        cx.notify();
                    }
                })))
            });
        let page = div()
            .id("global-search")
            .size_full()
            .overflow_y_scroll()
            // Without this a sideways swipe over a row also moves the page up and down
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .px(u(PAD))
            .pt(u(28.))
            .pb(u(40.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(heading("Search", note)))
                    .child(scope_chips)
                    .child(crate::catalog::chip("gs-has-results", "Has results", self.has_results)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.has_results = !this.has_results;
                            this.scroll.set_offset(Default::default());
                            cx.notify();
                        })))
                    .child(div().w(u(360.)).max_w_full().child(self.input.clone())),
            )
            .when(!recent.is_empty() && !self.query.is_empty(), |d| {
                d.child(
                    div()
                        .pt(u(12.))
                        .flex()
                        .flex_wrap()
                        .gap(u(6.))
                        .children(recent.clone().into_iter().enumerate().map(|(ri, rq)| {
                            let q_click = rq.clone();
                            crate::catalog::chip(("g-recent", ri), rq, self.query == q_click).on_click(cx.listener(move |this, _, _, cx| this.search(q_click.clone(), cx)))
                        })),
                )
            })
            .when(self.query.is_empty(), |d| {
                let target_label = if pinned_only && pinned_count > 0 {
                    format!("{pinned_count} pinned sources")
                } else {
                    format!("{total_sources} enabled sources")
                };
                d.child(
                    div()
                        .w_full()
                        .pt(u(56.))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .w(u(540.))
                                .max_w_full()
                                .p(u(30.))
                                .rounded(u(14.))
                                .bg(rgb(theme::surface()))
                                .border_1()
                                .border_color(rgb(theme::border()))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(u(12.))
                                .child(
                                    div()
                                        .size(u(46.))
                                        .rounded(u(12.))
                                        .bg(rgb(theme::bg()))
                                        .border_1()
                                        .border_color(rgb(theme::line()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(gpui::svg().path("icons/search.svg").size(u(20.)).text_color(rgb(theme::accent_text()))),
                                )
                                .child(div().text_size(u(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child("Search across your sources"))
                                .child(div().text_size(u(13.)).text_color(rgb(theme::muted())).text_center().child(format!("Type a title above and press Enter to query {target_label} simultaneously.")))
                                .when(!recent.is_empty(), |c| {
                                    c.child(
                                        div()
                                            .pt(u(6.))
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(u(6.))
                                            .child(div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("RECENT SEARCHES"))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .justify_center()
                                                    .gap(u(6.))
                                                    .children(recent.into_iter().enumerate().map(|(ri, rq)| {
                                                        let q_click = rq.clone();
                                                        crate::catalog::chip(("g-hero-recent", ri), rq, false).on_click(cx.listener(move |this, _, _, cx| this.search(q_click.clone(), cx)))
                                                    })),
                                            ),
                                    )
                                }),
                        ),
                )
            })
            .when(self.has_results && !self.query.is_empty() && rows.is_empty(), |d| {
                let message = if done < self.rows.len() { "Searching…" } else { "No results. Turn off Has results to see source details." };
                d.child(div().pt(u(24.)).text_color(rgb(theme::muted())).child(message))
            })
            .children(rows);
        div().size_full().child(page).child(crate::scrollbar(self.scroll.clone()))
    }
}

//! The right-click menu for a series, shared by every list of them.

use crate::browse::OpenManga;
use crate::library::Resume;
use crate::saved::OpenSaved;
use crate::store::{Series, Store, now_ms};
use crate::{theme, Source, u, ui};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, Global, InteractiveElement, IntoElement,
    MouseDownEvent, ParentElement, Pixels, Point, Render, ScrollHandle, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder, px, rgb,
};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
struct Target {
    source: Source,
    manga: Value,
    /// The chapters on disk, when it was opened from Downloaded
    local: Option<Vec<Value>>,
    /// Whether the menu offers starting Library multi-select on this series
    select: bool,
}

/// Starts multi-select in the library with this series selected.
pub struct Select(pub String, pub String);

impl Target {
    fn url(&self) -> &str {
        self.manga["url"].as_str().unwrap_or_default()
    }
}

type Detail = gpui::WeakEntity<crate::manga::MangaView>;

struct Duplicate {
    source: String,
    url: String,
    title: String,
    description: String,
}

struct PendingAdd {
    target: Target,
    detail: Option<Detail>,
    matches: Vec<Duplicate>,
}

use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuCmd {
    Resume,
    Open,
    Select,
    MarkRead,
    MarkUnread,
    Categories,
    DeleteRead,
    DeleteAll,
    Forget,
    Remove,
    Add,
}

pub struct SeriesMenu {
    pending: Option<PendingAdd>,
    store: Entity<Store>,
    registry: Entity<crate::registry::Registry>,
    open: Option<(Target, Point<Pixels>)>,
    scanned_disk: Option<Vec<Value>>,
    scan_gen: u64,
    menu_categories: bool,
    /// "Delete all chapters" / "Delete read chapters" take a second click within `ui::CONFIRM_FOR`.
    confirm_delete: Option<Instant>,
    confirm_read: Option<Instant>,
    confirm_task: Option<gpui::Task<()>>,
    categories_scroll: ScrollHandle,
    duplicate_scroll: ScrollHandle,
    /// Where the Categories row and its list were last drawn
    categories_row: Rc<Cell<Bounds<Pixels>>>,
    categories_list: Rc<Cell<Bounds<Pixels>>>,
    categories_on_right: Rc<Cell<bool>>,
    submenu_anchor: Option<Point<Pixels>>,
    undo_bottom: Cell<f32>,
    menu_focus: gpui::FocusHandle,
    focused_cmd: Option<MenuCmd>,
    cat_focused_idx: Option<usize>,
    pending_focus: bool,
    _sub: Subscription,
}

impl EventEmitter<OpenManga> for SeriesMenu {}
impl EventEmitter<OpenSaved> for SeriesMenu {}
impl EventEmitter<Resume> for SeriesMenu {}
impl EventEmitter<Select> for SeriesMenu {}
impl EventEmitter<crate::library::BulkMigrate> for SeriesMenu {}

struct Shared(Entity<SeriesMenu>);
impl Global for Shared {}

pub fn init(store: Entity<Store>, registry: Entity<crate::registry::Registry>, cx: &mut App) -> Entity<SeriesMenu> {
    let menu = cx.new(|cx| SeriesMenu {
        _sub: cx.observe(&store, |_, _, cx| cx.notify()),
        store,
        registry,
        pending: None,
        open: None,
        scanned_disk: None,
        scan_gen: 0,
        menu_categories: false,
        confirm_delete: None,
        confirm_read: None,
        confirm_task: None,
        categories_scroll: ScrollHandle::new(),
        duplicate_scroll: ScrollHandle::new(),
        categories_row: Default::default(),
        categories_list: Default::default(),
        categories_on_right: Rc::new(Cell::new(true)),
        submenu_anchor: None,
        undo_bottom: Cell::new(24.),
        menu_focus: cx.focus_handle(),
        focused_cmd: None,
        cat_focused_idx: None,
        pending_focus: false,
    });
    cx.set_global(Shared(menu.clone()));
    menu
}

pub fn show(source: Source, manga: Value, local: Option<Vec<Value>>, at: Point<Pixels>, cx: &mut App) {
    open(Target { source, manga, local, select: false }, at, cx);
}

pub fn show_with_select(source: Source, manga: Value, at: Point<Pixels>, cx: &mut App) {
    open(Target { source, manga, local: None, select: true }, at, cx);
}

fn open(target: Target, at: Point<Pixels>, cx: &mut App) {
    cx.global::<Shared>().0.clone().update(cx, |m, cx| {
        let scan_info = if target.local.is_none() {
            let store = m.store.read(cx);
            let reg = m.registry.read(cx);
            store.get(&target.source.id, target.url()).map(|s| {
                let jobs: Vec<(Source, Value)> = s
                    .chapters
                    .iter()
                    .map(|ch| (reg.source_for_chapter(&target.source, ch), ch.clone()))
                    .collect();
                (s.title().to_string(), jobs)
            })
        } else {
            None
        };
        m.open = Some((target, at));
        m.scanned_disk = None;
        m.scan_gen = m.scan_gen.wrapping_add(1);
        let seq = m.scan_gen;
        m.menu_categories = false;
        m.submenu_anchor = None;
        m.focused_cmd = None;
        m.cat_focused_idx = None;
        m.pending_focus = true;
        m.categories_row.set(Bounds::default());
        m.categories_list.set(Bounds::default());
        m.categories_on_right.set(true);
        m.confirm_delete = None;
        m.confirm_read = None;
        m.confirm_task = None;
        m.categories_scroll = ScrollHandle::new();
        if let Some((title, jobs)) = scan_info
            && !jobs.is_empty()
        {
            cx.spawn(async move |this, cx| {
                let found: Vec<Value> = cx
                    .background_executor()
                    .spawn(async move {
                        let mut cache: std::collections::HashMap<String, (std::collections::HashSet<String>, usize)> =
                            std::collections::HashMap::new();
                        jobs
                            .into_iter()
                            .filter_map(|(ch_src, ch)| {
                                let (files, budget) = cache
                                    .entry(ch_src.id.clone())
                                    .or_insert_with(|| (crate::downloads::downloaded(&ch_src, &title), crate::downloads::chapter_budget_for(&ch_src, &title)));
                                crate::downloads::contains_chapter(files, *budget, &ch).then_some(ch)
                            })
                            .collect()
                    })
                    .await;
                let _ = this.update(cx, |m, cx| {
                    if m.scan_gen == seq && m.open.is_some() {
                        m.scanned_disk = Some(found);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    });
}

pub fn request_add(source: Source, manga: Value, detail: Option<Detail>, cx: &mut App) {
    cx.global::<Shared>().0.clone().update(cx, |menu, cx| {
        menu.check_add(Target { source, manga, local: None, select: false }, detail, cx);
    });
}

impl SeriesMenu {
    pub fn is_open(&self) -> bool {
        self.open.is_some() || self.pending.is_some()
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.open = None;
        self.scanned_disk = None;
        self.scan_gen = self.scan_gen.wrapping_add(1);
        self.menu_categories = false;
        self.submenu_anchor = None;
        self.focused_cmd = None;
        self.cat_focused_idx = None;
        self.pending_focus = false;
        self.categories_row.set(Bounds::default());
        self.categories_list.set(Bounds::default());
        self.categories_on_right.set(true);
        self.confirm_delete = None;
        self.confirm_read = None;
        self.confirm_task = None;
        cx.notify();
    }

    fn check_submenu_leave(&mut self, pos: Point<Pixels>, pressed: Option<gpui::MouseButton>, cx: &mut Context<Self>) {
        if !self.menu_categories || pressed.is_some() {
            return;
        }
        let row = self.categories_row.get();
        let list = self.categories_list.get();
        let row_rect = (
            f32::from(row.origin.x),
            f32::from(row.origin.y),
            f32::from(row.size.width),
            f32::from(row.size.height),
        );
        let list_rect = (
            f32::from(list.origin.x),
            f32::from(list.origin.y),
            f32::from(list.size.width),
            f32::from(list.size.height),
        );
        let anchor = self.submenu_anchor.map(|p| (f32::from(p.x), f32::from(p.y)));
        if !in_submenu_grace_zone_side(
            (f32::from(pos.x), f32::from(pos.y)),
            row_rect,
            list_rect,
            anchor,
            7. * crate::zoom(),
            self.categories_on_right.get(),
        ) {
            self.menu_categories = false;
            self.cat_focused_idx = None;
            self.submenu_anchor = None;
            cx.notify();
        }
    }

    /// Changes the series' record, creating it if needed
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Series)) {
        let Some((t, _)) = self.open.clone() else { return };
        self.store.update(cx, |store, cx| store.update(&t.source.id, &t.source.name, &t.manga, cx, f));
        crate::sync::run(self.store.clone(), cx);
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        if let Some((target, _)) = self.open.take() {
            self.check_add(target, None, cx);
        }
    }

    fn check_add(&mut self, target: Target, detail: Option<Detail>, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let raw_title = target.manga["title"].as_str().unwrap_or_default();
        let disp_title = store.display_title(&target.source.id, target.url(), raw_title);
        let title_key = Series::title_key(disp_title);
        let raw_key = Series::title_key(raw_title);
        let tracks = store.get(&target.source.id, target.url()).map_or(&[][..], |s| s.tracks.as_slice());
        let mut matched_set = std::collections::HashSet::new();
        let mut matches_raw = store.matching_add(&target.source.id, target.url(), &title_key, tracks);
        if !raw_key.is_empty() && raw_key != title_key {
            for s in store.matching_add(&target.source.id, target.url(), &raw_key, &[]) {
                if matches_raw.iter().all(|e| !(e.source == s.source && e.url() == s.url())) {
                    matches_raw.push(s);
                }
            }
        }
        let matches: Vec<_> = matches_raw
            .into_iter()
            .filter(|s| matched_set.insert((s.source.clone(), s.url().to_string())))
            .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
            .map(|s| Duplicate {
                source: s.source.clone(),
                url: s.url().into(),
                title: store.display_title(&s.source, s.url(), s.title()).into(),
                description: format!("{} · {} chapters", s.source_name, s.chapters.len()),
            })
            .collect();
        if matches.is_empty() {
            self.add_confirmed(target, detail, cx);
        } else {
            self.duplicate_scroll = ScrollHandle::new();
            self.pending = Some(PendingAdd { target, detail, matches });
            cx.notify();
        }
    }

    fn add_confirmed(&mut self, t: Target, detail: Option<Detail>, cx: &mut Context<Self>) {
        self.close(cx);
        if self.store.read(cx).in_library(&t.source.id, t.url()) {
            return;
        }
        if let Some(view) = detail {
            // The detail panel owns the latest chapters and scanlator selection.
            cx.defer(move |cx| {
                let _ = view.update(cx, |v, cx| v.add_confirmed(cx));
            });
            return;
        }
        self.store.update(cx, |store, cx| {
            let defaults = store.default_category_ids();
            store.update(&t.source.id, &t.source.name, &t.manga, cx, |s| {
                s.in_library = true;
                s.added_at = now_ms();
                if s.categories.is_empty() {
                    s.categories = defaults;
                }
            });
        });
        crate::sync::run(self.store.clone(), cx);
        let known = self.store.read(cx).get(&t.source.id, t.url()).is_some_and(|s| s.chapter_count > 0 || !s.chapters.is_empty());
        let prefs = self.store.read(cx).prefs();
        let chapters = !known && !prefs.skip_fetch_chapters;
        let details = !prefs.skip_fetch_metadata && t.source.id != crate::local::SOURCE_ID
            && !t.manga["initialized"].as_bool().unwrap_or(false);
        if !(chapters || details) || !t.source.installed {
            return;
        }
        let store = self.store.clone();
        cx.spawn(async move |_, cx| {
            let v = if t.source.id == crate::local::SOURCE_ID {
                let path = std::path::PathBuf::from(t.url());
                let chapters = cx.background_executor().spawn(async move { crate::local::chapters(&path) }).await;
                json!({ "manga": t.manga, "chapters": chapters })
            } else {
                let Ok(v) = t.source.call(cx, "update", json!({ "manga": t.manga, "chapters": [], "needsDetails": details, "needsChapters": chapters })).await else { return };
                v
            };
            store.update(cx, |store, cx| {
                if store.in_library(&t.source.id, t.url()) {
                    store.update(&t.source.id, &t.source.name, &t.manga, cx, |s| {
                        if details && v["manga"].is_object() {
                            s.manga = v["manga"].clone();
                        }
                        if chapters && s.chapters.is_empty() && let Some(list) = v["chapters"].as_array() {
                            s.chapters = Arc::new(list.clone());
                        }
                    });
                }
            });
        })
        .detach();
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        let Some((t, _)) = self.open.clone() else { return };
        let saved = self.store.read(cx).get(&t.source.id, t.url());
        let chapters = t.local.clone().unwrap_or_else(|| saved.map(Series::visible).unwrap_or_default());
        let target = match saved {
            Some(s) => s.resume_at(&chapters),
            None => chapters.len().checked_sub(1).map(|i| (i, 0)),
        };
        // With nothing to read next, or no extension to read it with, the series page is the place to go
        let Some((index, page)) = target.filter(|_| t.local.is_some() || t.source.installed) else {
            return self.open_series(cx);
        };
        self.open = None;
        cx.notify();
        cx.emit(Resume { source: t.source, manga: t.manga, chapters: Arc::new(chapters), index, page });
    }

    fn open_series(&mut self, cx: &mut Context<Self>) {
        let Some((t, _)) = self.open.take() else { return };
        cx.notify();
        match t.local {
            Some(chapters) => cx.emit(OpenSaved { source: t.source, manga: t.manga, chapters }),
            None => cx.emit(OpenManga { source: t.source, manga: t.manga }),
        }
    }

    fn delete(&mut self, chapters: &[Value], cx: &mut Context<Self>) {
        let Some((t, _)) = self.open.take() else { return };
        self.scanned_disk = None;
        self.scan_gen = self.scan_gen.wrapping_add(1);
        let title = self
            .store
            .read(cx)
            .get(&t.source.id, t.url())
            .map(|s| s.title().to_string())
            .unwrap_or_else(|| t.manga["title"].as_str().unwrap_or_default().to_string());
        let reg = self.registry.read(cx);
        let dl_state = crate::downloads::get(cx).read(cx);
        let jobs: Vec<_> = chapters
            .iter()
            .filter_map(|ch| {
                let src = reg.source_for_chapter(&t.source, ch);
                let cu = ch["url"].as_str().unwrap_or_default();
                (!dl_state.has_job(&src.id, cu)).then(|| (src, title.clone(), ch.clone()))
            })
            .collect();
        if jobs.is_empty() {
            cx.notify();
            return;
        }
        let store = self.store.clone();
        let dl = crate::downloads::get(cx);
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .spawn(async move {
                    for (src, title, chapter) in jobs {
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
        cx.notify();
    }

    fn mark_all(&mut self, urls: &[String], read: bool, cx: &mut Context<Self>) {
        let duplicates = self.store.read(cx).prefs().mark_duplicates_read;
        self.edit(cx, |s| s.mark_chapters(urls, read, duplicates));
        self.close(cx);
    }
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let cross = |o: (f32, f32), u: (f32, f32), v: (f32, f32)| (u.0 - o.0) * (v.1 - o.1) - (u.1 - o.1) * (v.0 - o.0);
    // Reject degenerate zero-area triangles so collinear vertical travel never sticks open.
    if cross(a, b, c).abs() < 1e-3 {
        return false;
    }
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_neg = d1 < 0. || d2 < 0. || d3 < 0.;
    let has_pos = d1 > 0. || d2 > 0. || d3 > 0.;
    !(has_neg && has_pos)
}

fn rect_contains(rect: (f32, f32, f32, f32), p: (f32, f32)) -> bool {
    let (x, y, w, h) = rect;
    w > 0. && h > 0. && p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h
}

/// Keeps the Categories submenu open across the gap and diagonal travel triangle toward the list.
fn in_submenu_grace_zone_side(
    pos: (f32, f32),
    row: (f32, f32, f32, f32),
    list: (f32, f32, f32, f32),
    anchor: Option<(f32, f32)>,
    bridge: f32,
    list_on_right: bool,
) -> bool {
    let bridged_row = (row.0 - bridge, row.1, row.2 + bridge * 2., row.3);
    if rect_contains(bridged_row, pos) || rect_contains(list, pos) {
        return true;
    }
    let Some(apex) = anchor else { return false };
    if list.2 <= 0. || list.3 <= 0. {
        return false;
    }
    let edge_x = if list_on_right { list.0 } else { list.0 + list.2 };
    let pad_y = bridge.max(0.);
    let top_corner = (edge_x, list.1 - pad_y);
    let bot_corner = (edge_x, list.1 + list.3 + pad_y);
    point_in_triangle(pos, apex, top_corner, bot_corner)
}

#[cfg(test)]
fn in_submenu_grace_zone(
    pos: (f32, f32),
    row: (f32, f32, f32, f32),
    list: (f32, f32, f32, f32),
    anchor: Option<(f32, f32)>,
    bridge: f32,
) -> bool {
    in_submenu_grace_zone_side(pos, row, list, anchor, bridge, list.0 >= row.0)
}

fn measure(into: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |bounds, _, _| into.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl SeriesMenu {
    pub(crate) fn set_undo_bottom(&self, bottom_px: f32) {
        self.undo_bottom.set(bottom_px);
    }

    /// Offers to undo a removal from the library using the shared `#15 D` countdown banner.
    fn undo_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let message = match store.library_undo() {
            [] => return None,
            [one] => format!("Removed {} from library.", store.display_title(&one.source, one.url(), one.title())),
            many => format!("Removed {} series from library.", many.len()),
        };
        let bottom = self.undo_bottom.get().max(24.);
        let undo_seq = store.library_undo_seq();
        let (undo, dismiss) = (self.store.clone(), self.store.clone());
        let r = crate::design::resolved();
        let undo_btn = ui::action_button_compact("library-undo-button", "Undo", ui::ButtonTone::AccentText)
            .on_click(move |_, _, cx| {
                undo.update(cx, |s, cx| s.undo_library_removal(cx));
                crate::sync::run(undo.clone(), cx);
            })
            .into_any_element();
        let dismiss_btn = div()
            .id("library-undo-dismiss")
            .flex_none()
            .size(u(24.))
            .rounded(u(r.radii.pill))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(rgb(theme::muted()))
            .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
            .child(gpui::svg().path("icons/close.svg").size(u(12.)).text_color(rgb(theme::muted())))
            .on_click(move |_, _, cx| dismiss.update(cx, |s, cx| s.dismiss_library_undo(cx)))
            .into_any_element();
        Some(
            div()
                .id("library-undo")
                .occlude()
                .absolute()
                .bottom(u(bottom))
                .left(u(20.))
                .right(u(20.))
                .max_w(u(480.))
                .ml_auto()
                .shadow_lg()
                .rounded(u(r.radii.ctrl))
                .child(ui::undo_banner(
                    "library",
                    message,
                    Some((gpui::SharedString::from(format!("library-undo-cd-{undo_seq}")), crate::store::UNDO_FOR)),
                    undo_btn,
                    dismiss_btn,
                ))
                .into_any_element(),
        )
    }
}

impl Render for SeriesMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().absolute().top_0().left_0().size_full().children(self.undo_pill(cx)).children(self.panel(window, cx)).children(self.duplicate_modal(cx))
    }
}

impl SeriesMenu {
    fn duplicate_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = self.pending.as_ref()?;
        let rows = pending.matches.iter().enumerate().map(|(i, entry)| {
            let (source, url) = (entry.source.clone(), entry.url.clone());
            div().flex().items_center().gap(u(12.)).py(u(10.)).border_b_1().border_color(rgb(theme::rule()))
                .child(div().flex_1().min_w_0()
                    .child(div().truncate().child(entry.title.clone()))
                    .child(div().truncate().text_size(u(12.)).text_color(rgb(theme::muted())).child(entry.description.clone())))
                .child(ui::action_button_compact(("duplicate-migrate", i), "Migrate", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                    this.close(cx);
                    if let Some(s) = this.store.read(cx).get(&source, &url).filter(|s| this.store.read(cx).is_visible(crate::store::Area::Library, s, false) && s.in_library).cloned() {
                        cx.emit(crate::library::BulkMigrate(vec![s]));
                    }
                })))
        });
        let panel = ui::modal_shell_frame("duplicate-panel", 460.)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(ui::modal_header(
                "Possible duplicates",
                "duplicate-close",
                cx.listener(|this, _, _, cx| this.close(cx)),
            ))
            .child(div().text_color(rgb(theme::muted())).line_clamp(2).text_ellipsis().child(format!("Adding \"{}\" from {}",
                self.store.read(cx).display_title(
                    &pending.target.source.id,
                    pending.target.url(),
                    pending.target.manga["title"].as_str().unwrap_or("Untitled"),
                ),
                pending.target.source.name)))
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("duplicate-list")
                            .track_scroll(&self.duplicate_scroll)
                            .max_h(u(240.))
                            .overflow_y_scroll()
                            .pr(u(ui::dynamic_scroll_gutter(f32::from(self.duplicate_scroll.max_offset().y))))
                            .children(rows),
                    )
                    .child(crate::scrollbar("menu-duplicates", self.duplicate_scroll.clone())),
            )
            .child(div().flex().justify_end().gap(u(8.))
                .child(ui::action_button("duplicate-cancel", "Cancel", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .child(ui::action_button("duplicate-add", "Add anyway", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(pending) = this.pending.take() {
                        this.add_confirmed(pending.target, pending.detail, cx);
                    }
                }))));
        Some(ui::modal_backdrop("duplicate-modal")
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(panel).into_any_element())
    }

    fn panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (t, at) = self.open.clone()?;
        let window_width = window.viewport_size().width;
        let saved = self.store.read(cx).get(&t.source.id, t.url());
        let visible_saved = saved.filter(|s| self.store.read(cx).is_visible(crate::store::Area::Library, s, false));
        let chapters = t.local.clone().unwrap_or_else(|| saved.map(Series::visible).unwrap_or_default());
        let flags = saved.map(|s| s.read_flags(&chapters)).unwrap_or_else(|| vec![false; chapters.len()]);
        let has_chapters = !chapters.is_empty();
        let started = visible_saved.is_some_and(|s| s.progress.is_some());
        let in_library = visible_saved.is_some_and(|s| s.in_library);
        let unread = flags.contains(&false);
        let any_read = flags.contains(&true);
        let mine = visible_saved.map(|s| s.categories.clone()).unwrap_or_default();
        let urls: Rc<Vec<String>> = Rc::new(match saved {
            Some(s) => s.chapter_keys_in(&chapters),
            None => chapters.iter().filter_map(|c| c["url"].as_str().map(String::from)).collect(),
        });
        let (all_read, all_unread) = (urls.clone(), urls);
        let on_disk = t.local.clone().or_else(|| self.scanned_disk.clone()).unwrap_or_default();
        let read_on_disk: Vec<Value> = match saved {
            Some(s) => {
                let d_flags = s.read_flags(&on_disk);
                on_disk.iter().zip(d_flags).filter(|(_, read)| *read).map(|(c, _)| c.clone()).collect()
            }
            None => on_disk.iter().zip(&flags).filter(|(_, read)| **read).map(|(c, _)| c.clone()).collect(),
        };
        if self.confirm_delete.is_some_and(|t| t.elapsed() >= crate::ui::CONFIRM_FOR) {
            self.confirm_delete = None;
        }
        if self.confirm_read.is_some_and(|t| t.elapsed() >= crate::ui::CONFIRM_FOR) {
            self.confirm_read = None;
        }
        if self.confirm_delete.is_none() && self.confirm_read.is_none() {
            self.confirm_task = None;
        }
        let confirm = self.confirm_delete.is_some();
        let confirm_rd = self.confirm_read.is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR);
        let mut cmds: Vec<MenuCmd> = Vec::new();
        if has_chapters {
            cmds.push(MenuCmd::Resume);
        }
        cmds.push(MenuCmd::Open);
        if t.select {
            cmds.push(MenuCmd::Select);
        }
        if has_chapters {
            if unread {
                cmds.push(MenuCmd::MarkRead);
            }
            if any_read {
                cmds.push(MenuCmd::MarkUnread);
            }
        }
        let has_cats = !self.store.read(cx).categories().is_empty() && in_library;
        if has_cats {
            cmds.push(MenuCmd::Categories);
        }
        if !on_disk.is_empty() {
            if !read_on_disk.is_empty() {
                cmds.push(MenuCmd::DeleteRead);
            }
            cmds.push(MenuCmd::DeleteAll);
        }
        if started {
            cmds.push(MenuCmd::Forget);
        }
        cmds.push(if in_library { MenuCmd::Remove } else { MenuCmd::Add });
        if self.pending_focus {
            self.pending_focus = false;
            self.menu_focus.focus(window, cx);
        }
        let focused_cmd = self.focused_cmd;
        let item = |id: &'static str, icon: &'static str, label: &'static str, hint: Option<&'static str>, danger: bool, target: MenuCmd| {
            let active = focused_cmd == Some(target);
            ui::apply_menu_focus(
                ui::context_menu_item(id, Some(icon), label, hint.map(Into::into), danger),
                active,
                danger,
            )
        };
        let rule = || div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule()));
        let r_menu = crate::design::resolved();
        let cat_entries: Vec<crate::store::Category> = if in_library {
            self.store.read(cx).categories()
        } else {
            Vec::new()
        };
        let cat_ids_kb: Vec<i64> = cat_entries.iter().map(|c| c.id).collect();
        let cat_focused = self.cat_focused_idx;
        let categories: Vec<AnyElement> = cat_entries
            .into_iter()
            .enumerate()
            .map(|(ci, c)| {
                let (id, on) = (c.id, mine.contains(&c.id));
                let focused = cat_focused == Some(ci);
                ui::apply_menu_focus(
                    div()
                        .id(("menu-category", id as usize))
                        .px(u(8.))
                        .h(u(ui::context_item_height(&r_menu)))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .rounded(u(r_menu.radii.btn))
                        .text_size(u(12.5))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(ui::checkbox(on, ui::ControlState::Normal))
                        .child(div().flex_1().min_w_0().truncate().child(c.name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit(cx, |s| match s.categories.iter().position(|o| *o == id) {
                                Some(i) => _ = s.categories.remove(i),
                                None => s.categories.push(id),
                            })
                        })),
                    focused,
                    false,
                )
                .into_any_element()
            })
            .collect();
        let panel = |id: &'static str| ui::context_menu_shell(id);
        let any_categories = !categories.is_empty();
        let categories_row = item("menu-categories", "icons/grid.svg", "Categories", None, false, MenuCmd::Categories)
            .relative()
            .justify_between()
            .when(self.menu_categories, |d| d.bg(rgb(theme::hover())))
            .child(gpui::svg().path("icons/chevron.svg").flex_none().size(u(12.)).text_color(rgb(theme::muted())).with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))))
            .child(measure(self.categories_row.clone()))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if *over && !this.menu_categories {
                    this.menu_categories = true;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, _| {
                this.submenu_anchor = Some(ev.position);
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.menu_categories = true;
                cx.notify();
            }));
        // Beside the menu, on whichever side has room (skip frame 0 before row bounds are measured)
        let row = self.categories_row.get();
        let list = (self.menu_categories && any_categories && row.size.width > px(0.)).then(|| {
            let z = crate::zoom();
            let (width, edge) = (px(210. * z), px(5. * z));
            let vp_h = f32::from(crate::titlebar::viewport(window).height);
            let max_list_h = (vp_h - 24. * z).max(0.).min(280. * z);
            let right = row.origin.x + row.size.width + edge;
            let on_right = right + width + u(8.) <= window_width;
            self.categories_on_right.set(on_right);
            let x = if on_right { right } else { row.origin.x - edge - width };
            let list = panel("category-menu-shell")
                .relative()
                .w(width)
                .child(measure(self.categories_list.clone()))
                .child(
                    div()
                        .id("category-list")
                        .track_scroll(&self.categories_scroll)
                        .max_h(px(max_list_h))
                        .overflow_y_scroll()
                        .pr(u(ui::dynamic_scroll_gutter(f32::from(self.categories_scroll.max_offset().y))))
                        .children(categories),
                )
                .child(crate::scrollbar("menu-categories", self.categories_scroll.clone()));
            gpui::deferred(gpui::anchored().position(gpui::point(x, row.origin.y - edge)).snap_to_window_with_margin(u(8.)).child(list)).with_priority(3)
        });
        let (all_read_kb, all_unread_kb) = (all_read.clone(), all_unread.clone());
        let (read_on_disk_kb, on_disk_kb) = (read_on_disk.clone(), on_disk.clone());
        let cmds_kb = cmds.clone();
        let menu = panel("series-actions")
            .track_focus(&self.menu_focus)
            .w(u(248.))
            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                let len = cmds_kb.len();
                if len == 0 {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "down" => {
                        if this.menu_categories && !cat_ids_kb.is_empty() {
                            let next = this.cat_focused_idx.map_or(0, |i| (i + 1) % cat_ids_kb.len());
                            this.cat_focused_idx = Some(next);
                            this.categories_scroll.scroll_to_item(next);
                        } else {
                            let cur = this.focused_cmd.and_then(|fc| cmds_kb.iter().position(|&c| c == fc));
                            let next = cur.map_or(0, |i| (i + 1) % len);
                            this.focused_cmd = Some(cmds_kb[next]);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        if this.menu_categories && !cat_ids_kb.is_empty() {
                            let next = this.cat_focused_idx.map_or(cat_ids_kb.len() - 1, |i| (i + cat_ids_kb.len() - 1) % cat_ids_kb.len());
                            this.cat_focused_idx = Some(next);
                            this.categories_scroll.scroll_to_item(next);
                        } else {
                            let cur = this.focused_cmd.and_then(|fc| cmds_kb.iter().position(|&c| c == fc));
                            let next = cur.map_or(len - 1, |i| (i + len - 1) % len);
                            this.focused_cmd = Some(cmds_kb[next]);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "right" => {
                        if this.focused_cmd == Some(MenuCmd::Categories) && !cat_ids_kb.is_empty() {
                            this.menu_categories = true;
                            this.cat_focused_idx = Some(0);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "left" => {
                        if this.menu_categories {
                            this.menu_categories = false;
                            this.cat_focused_idx = None;
                            this.submenu_anchor = None;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "home" => {
                        if this.menu_categories && !cat_ids_kb.is_empty() {
                            this.cat_focused_idx = Some(0);
                            this.categories_scroll.scroll_to_item(0);
                        } else {
                            this.focused_cmd = Some(cmds_kb[0]);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "end" => {
                        if this.menu_categories && !cat_ids_kb.is_empty() {
                            let last = cat_ids_kb.len() - 1;
                            this.cat_focused_idx = Some(last);
                            this.categories_scroll.scroll_to_item(last);
                        } else {
                            this.focused_cmd = Some(cmds_kb[len - 1]);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "escape" => {
                        if this.menu_categories {
                            this.menu_categories = false;
                            this.cat_focused_idx = None;
                            this.submenu_anchor = None;
                            cx.notify();
                        } else {
                            this.close(cx);
                        }
                        cx.stop_propagation();
                    }
                    "enter" | "space" => {
                        if this.menu_categories && let Some(ci) = this.cat_focused_idx.filter(|&i| i < cat_ids_kb.len()) {
                            let cid = cat_ids_kb[ci];
                            cx.stop_propagation();
                            this.edit(cx, |s| match s.categories.iter().position(|o| *o == cid) {
                                Some(i) => _ = s.categories.remove(i),
                                None => s.categories.push(cid),
                            });
                            return;
                        }
                        let Some(cmd) = this.focused_cmd.filter(|fc| cmds_kb.contains(fc)) else {
                            if ev.keystroke.key == "space" {
                                cx.stop_propagation();
                            }
                            return;
                        };
                        if ev.keystroke.key == "space" && cmd != MenuCmd::Categories {
                            cx.stop_propagation();
                            return;
                        }
                        cx.stop_propagation();
                        match cmd {
                            MenuCmd::Resume => this.resume(cx),
                            MenuCmd::Open => this.open_series(cx),
                            MenuCmd::Select => {
                                if let Some((t, _)) = this.open.take() {
                                    cx.emit(Select(t.source.id.clone(), t.url().to_string()));
                                    cx.notify();
                                }
                            }
                            MenuCmd::MarkRead => this.mark_all(&all_read_kb, true, cx),
                            MenuCmd::MarkUnread => this.mark_all(&all_unread_kb, false, cx),
                            MenuCmd::Categories => {
                                this.menu_categories = true;
                                this.cat_focused_idx = Some(0);
                                cx.notify();
                            }
                            MenuCmd::DeleteRead => {
                                if this.confirm_read.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                                    this.confirm_task = None;
                                    this.delete(&read_on_disk_kb, cx);
                                } else {
                                    this.confirm_delete = None;
                                    let armed = Instant::now();
                                    this.confirm_read = Some(armed);
                                    this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                        let _ = this.update(cx, |this, cx| {
                                            if this.confirm_read == Some(armed) {
                                                this.confirm_read = None;
                                                this.confirm_task = None;
                                                cx.notify();
                                            }
                                        });
                                    }));
                                    cx.notify();
                                }
                            }
                            MenuCmd::DeleteAll => {
                                if this.confirm_delete.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                                    this.confirm_task = None;
                                    this.delete(&on_disk_kb, cx);
                                } else {
                                    this.confirm_read = None;
                                    let armed = Instant::now();
                                    this.confirm_delete = Some(armed);
                                    this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                        let _ = this.update(cx, |this, cx| {
                                            if this.confirm_delete == Some(armed) {
                                                this.confirm_delete = None;
                                                this.confirm_task = None;
                                                cx.notify();
                                            }
                                        });
                                    }));
                                    cx.notify();
                                }
                            }
                            MenuCmd::Forget => {
                                if let Some((t, _)) = this.open.take() {
                                    this.store.update(cx, |store, cx| store.remove_from_history(&t.source.id, t.url(), cx));
                                    cx.notify();
                                }
                            }
                            MenuCmd::Remove => {
                                if let Some((t, _)) = this.open.take() {
                                    this.store.update(cx, |store, cx| store.remove_from_library(&t.source.id, t.url(), cx));
                                    crate::sync::run(this.store.clone(), cx);
                                    cx.notify();
                                }
                            }
                            MenuCmd::Add => this.add(cx),
                        }
                    }
                    _ => {}
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                this.check_submenu_leave(ev.position, ev.pressed_button, cx);
            }))
            .when(has_chapters, |d| {
                d.child(item("resume", "icons/play.svg", if started { "Continue reading" } else { "Start reading" }, Some("Enter"), false, MenuCmd::Resume).on_click(cx.listener(|this, _, _, cx| this.resume(cx))))
            })
            .child(item("open", "icons/book-open.svg", "Open series", None, false, MenuCmd::Open).on_click(cx.listener(|this, _, _, cx| this.open_series(cx))))
            .when(t.select, |d| {
                d.child(item("select", "icons/rows.svg", "Select", None, false, MenuCmd::Select).on_click(cx.listener(|this, _, _, cx| {
                    let Some((t, _)) = this.open.take() else { return };
                    cx.emit(Select(t.source.id.clone(), t.url().to_string()));
                    cx.notify();
                })))
            })
            .when(has_chapters, |d| {
                d.child(rule())
                    .when(unread, |d| d.child(item("mark-read", "icons/check.svg", "Mark all as read", None, false, MenuCmd::MarkRead).on_click(cx.listener(move |this, _, _, cx| this.mark_all(&all_read, true, cx)))))
                    .when(any_read, |d| d.child(item("mark-unread", "icons/circle.svg", "Mark all as unread", None, false, MenuCmd::MarkUnread).on_click(cx.listener(move |this, _, _, cx| this.mark_all(&all_unread, false, cx)))))
            })
            .when(any_categories, |d| d.child(rule()).child(categories_row))
            .when(!on_disk.is_empty(), |d| {
                d.child(rule())
                    .when(!read_on_disk.is_empty(), |d| {
                        d.child(
                            if confirm_rd {
                                ui::context_menu_item_armed("delete-read", Some("icons/trash.svg"), ui::confirm_label("delete read"))
                            } else {
                                item("delete-read", "icons/trash.svg", "Delete read chapters", None, true, MenuCmd::DeleteRead)
                            }
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.confirm_read.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                                        this.confirm_task = None;
                                        this.delete(&read_on_disk, cx);
                                    } else {
                                        this.confirm_delete = None;
                                        let armed = Instant::now();
                                        this.confirm_read = Some(armed);
                                        this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                            let _ = this.update(cx, |this, cx| {
                                                if this.confirm_read == Some(armed) {
                                                    this.confirm_read = None;
                                                    this.confirm_task = None;
                                                    cx.notify();
                                                }
                                            });
                                        }));
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .child(
                        if confirm {
                            ui::context_menu_item_armed("delete-all", Some("icons/trash.svg"), ui::confirm_label("delete all"))
                        } else {
                            item("delete-all", "icons/trash.svg", "Delete all chapters", None, true, MenuCmd::DeleteAll)
                        }
                        .on_click(cx.listener(move |this, _, _, cx| {
                        if this.confirm_delete.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                            this.confirm_task = None;
                            this.delete(&on_disk, cx);
                        } else {
                            this.confirm_read = None;
                            let armed = Instant::now();
                            this.confirm_delete = Some(armed);
                            this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                let _ = this.update(cx, |this, cx| {
                                    if this.confirm_delete == Some(armed) {
                                        this.confirm_delete = None;
                                        this.confirm_task = None;
                                        cx.notify();
                                    }
                                });
                            }));
                            cx.notify();
                        }
                    })))
            })
            .child(rule())
            .when(started, |d| {
                d.child(item("forget", "icons/clock.svg", "Remove from history", None, false, MenuCmd::Forget).on_click(cx.listener(|this, _, _, cx| {
                    let Some((t, _)) = this.open.take() else { return };
                    this.store.update(cx, |store, cx| store.remove_from_history(&t.source.id, t.url(), cx));
                    cx.notify();
                })))
            })
            .map(|d| {
                if in_library {
                    d.child(item("remove", "icons/trash.svg", "Remove from library", None, true, MenuCmd::Remove).on_click(cx.listener(|this, _, _, cx| {
                        let Some((t, _)) = this.open.take() else { return };
                        this.store.update(cx, |store, cx| store.remove_from_library(&t.source.id, t.url(), cx));
                        crate::sync::run(this.store.clone(), cx);
                        cx.notify();
                    })))
                } else {
                    d.child(item("add", "icons/bookmark.svg", "Add to library", None, false, MenuCmd::Add).on_click(cx.listener(|this, _, _, cx| this.add(cx))))
                }
            })
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                // A press in the category list is outside this panel but still in the menu
                if !(this.menu_categories && this.categories_list.get().contains(&ev.position)) {
                    this.close(cx);
                }
            }));
        let menu = gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2);
        let watch = (self.menu_categories && any_categories).then(|| {
            gpui::deferred(
                div()
                    .id("menu-categories-watch")
                    .absolute()
                    .inset_0()
                    .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                        this.check_submenu_leave(ev.position, ev.pressed_button, cx);
                    })),
            )
            .with_priority(1)
        });
        Some(div().absolute().inset_0().child(menu).children(list).children(watch).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{in_submenu_grace_zone, point_in_triangle, rect_contains};

    #[test]
    fn point_in_triangle_checks_interior_and_outside() {
        assert!(point_in_triangle((5., 5.), (0., 0.), (10., 0.), (10., 10.)));
        assert!(!point_in_triangle((2., 8.), (0., 0.), (10., 0.), (10., 10.)));
        assert!(!point_in_triangle((5., 50.), (5., 0.), (5., 10.), (5., 20.)));
    }

    #[test]
    fn grace_triangle_holds_submenu_open_for_diagonal_travel_on_either_side() {
        let row = (100., 200., 200., 28.);
        let right_list = (305., 195., 210., 180.);
        assert!(in_submenu_grace_zone((280., 290.), row, right_list, Some((140., 214.)), 7.));
        assert!(!in_submenu_grace_zone((140., 150.), row, right_list, Some((140., 214.)), 7.));
        assert!(in_submenu_grace_zone((302., 214.), row, right_list, None, 7.));

        let left_list = (100., 195., 210., 180.);
        let shifted_row = (315., 200., 200., 28.);
        assert!(in_submenu_grace_zone((330., 290.), shifted_row, left_list, Some((450., 214.)), 7.));
        assert!(!in_submenu_grace_zone((450., 150.), shifted_row, left_list, Some((450., 214.)), 7.));
    }

    #[test]
    fn rect_contains_includes_edges_and_rejects_outside() {
        let r = (10., 20., 100., 50.);
        assert!(rect_contains(r, (10., 20.)));
        assert!(rect_contains(r, (110., 70.)));
        assert!(rect_contains(r, (60., 45.)));
        assert!(!rect_contains(r, (9.9, 45.)));
        assert!(!rect_contains(r, (110.1, 45.)));
        assert!(!rect_contains(r, (60., 70.1)));
    }
}

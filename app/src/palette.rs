//! ⌘K / Ctrl+K: jump to a series in your library, a source, or a page, or search the current source.

use crate::input::{InputEvent, TextInput};
use crate::*;
use gpui::{Animation, AnimationExt, ListAlignment, ListState, list};

#[derive(Clone)]
enum Go {
    Series(String, String),
    Source(String),
    Tab(Tab),
    Search(String),
    SearchAll(String),
    Sync,
    ToggleIncognito,
    RefreshLibrary,
    RandomSeries,
    Shortcuts,
    OpenDataFolder,
    Theme(String),
}

struct Entry {
    group: &'static str,
    label: String,
    hint: String,
    go: Go,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteRow {
    Header(&'static str),
    Entry(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteNav {
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PaletteLayout {
    pad_x: f32,
    pad_top: f32,
    pad_bottom: f32,
    box_w: f32,
    box_max_h: f32,
    chrome_h: f32,
    rise_px: f32,
    page_step: usize,
}

const PALETTE_HEADER_H_LOGICAL: f32 = 28.;
const PALETTE_ROW_H_LOGICAL: f32 = 36.;
const PALETTE_LIST_PAD_LOGICAL: f32 = 6.;

fn palette_chrome_h_logical(box_w_logical: f32) -> f32 {
    if box_w_logical < 200. {
        240.
    } else if box_w_logical < 230. {
        204.
    } else if box_w_logical < 310. {
        166.
    } else if box_w_logical < 580. {
        138.
    } else {
        112.
    }
}

fn palette_list_height(rows: &[PaletteRow], box_max_h: f32, chrome_h: f32, zoom: f32) -> f32 {
    let z = zoom.max(0.01);
    let max_list_h = (box_max_h - chrome_h).max(0.);
    if rows.is_empty() {
        return (68. * z).min(max_list_h);
    }
    let content_h: f32 = rows
        .iter()
        .map(|row| match row {
            PaletteRow::Header(_) => PALETTE_HEADER_H_LOGICAL * z,
            PaletteRow::Entry(_) => PALETTE_ROW_H_LOGICAL * z,
        })
        .sum::<f32>()
        + PALETTE_LIST_PAD_LOGICAL * 2. * z;
    content_h.max(PALETTE_ROW_H_LOGICAL * z).min(max_list_h)
}

fn palette_layout(vp_w: f32, vp_h: f32, zoom: f32) -> PaletteLayout {
    let z = zoom.max(0.01);
    let vp_w = vp_w.max(1.);
    let vp_h = vp_h.max(1.);
    let pad_x = (16. * z).min(vp_w * 0.05);
    let pad_bottom = (16. * z).min(vp_h * 0.06);
    let pad_top = (vp_h * 0.12).clamp((16. * z).min(vp_h * 0.1), 110. * z);
    let rise_px = (12. * z).min((vp_h - pad_top - pad_bottom - 140. * z).max(0.) * 0.25);
    let avail_h = (vp_h - pad_top - pad_bottom - rise_px).max(1.);
    let box_max_h = avail_h.min(520. * z);
    let box_w = (vp_w - pad_x * 2.).max(1.).min(620. * z);
    let chrome_h = palette_chrome_h_logical(box_w / z) * z;
    let list_h = (box_max_h - chrome_h).max(PALETTE_ROW_H_LOGICAL * z);
    let page_step = (list_h / (PALETTE_ROW_H_LOGICAL * z)).floor().max(1.) as usize;
    PaletteLayout { pad_x, pad_top, pad_bottom, box_w, box_max_h, chrome_h, rise_px, page_step }
}

fn should_include_themes(query_lower: &str) -> bool {
    !query_lower.is_empty()
}

fn palette_rows(groups: impl IntoIterator<Item = &'static str>) -> (Vec<PaletteRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut entry_to_row = Vec::new();
    let mut last = "";
    for (i, group) in groups.into_iter().enumerate() {
        if group != last {
            last = group;
            rows.push(PaletteRow::Header(group));
        }
        entry_to_row.push(rows.len());
        rows.push(PaletteRow::Entry(i));
    }
    (rows, entry_to_row)
}

fn move_selection(current: usize, len: usize, page_step: usize, nav: PaletteNav) -> usize {
    if len == 0 {
        return 0;
    }
    let last = len - 1;
    let cur = current.min(last);
    let step = page_step.max(1);
    match nav {
        PaletteNav::Up => cur.saturating_sub(1),
        PaletteNav::Down => (cur + 1).min(last),
        PaletteNav::Home => 0,
        PaletteNav::End => last,
        PaletteNav::PageUp => cur.saturating_sub(step),
        PaletteNav::PageDown => cur.saturating_add(step).min(last),
    }
}

fn index_from_seed(len: usize, seed: u64) -> Option<usize> {
    (len > 0).then(|| (seed % (len as u64)) as usize)
}

fn pick_random_index(len: usize, fallback_seed: u64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let mut bytes = [0u8; 8];
    let seed = match getrandom::fill(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        Err(e) => {
            tracing::warn!(target: "palette", "getrandom failed ({e}); using clock seed");
            fallback_seed
        }
    };
    index_from_seed(len, seed)
}

fn scroll_target_for_entry(selected: usize, entry_to_row: &[usize]) -> usize {
    let row_ix = entry_to_row.get(selected).copied().unwrap_or(0);
    if selected == 0 && row_ix == 1 { 0 } else { row_ix }
}

pub struct Palette {
    list: ListState,
    zoom_seen: f32,
    input: Entity<TextInput>,
    last_query: String,
    entries_query: Option<String>,
    entries: Vec<Entry>,
    rows: Vec<PaletteRow>,
    entry_to_row: Vec<usize>,
    dirty: bool,
    reset_list: bool,
    selected: usize,
    page_step: usize,
    _subs: Vec<Subscription>,
}

impl Root {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new("Series, sources, or something to do…", cx);
            i.icon = false;
            i
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.pick(None, window, cx);
            }
        });
        let obs = cx.observe(&input, |this, input, cx| {
            let Some(p) = this.palette.as_mut() else { return };
            let query = input.read(cx).text.clone();
            if query != p.last_query {
                p.last_query = query;
                p.selected = 0;
                p.dirty = true;
                p.reset_list = true;
                cx.notify();
            }
        });
        let store_obs = cx.observe(&self.store, |this, _, cx| {
            if let Some(p) = this.palette.as_mut() {
                p.dirty = true;
                cx.notify();
            }
        });
        let reg_obs = cx.observe(&self.registry, |this, _, cx| {
            if let Some(p) = this.palette.as_mut() {
                p.dirty = true;
                cx.notify();
            }
        });
        self.palette = Some(Palette {
            list: ListState::new(0, ListAlignment::Top, u(240.)),
            zoom_seen: crate::zoom(),
            input,
            last_query: String::new(),
            entries_query: None,
            entries: vec![],
            rows: vec![],
            entry_to_row: vec![],
            dirty: true,
            reset_list: true,
            selected: 0,
            page_step: 8,
            _subs: vec![sub, obs, store_obs, reg_obs],
        });
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn build_entries(&self, query: &str, cx: &App) -> Vec<Entry> {
        let query = query.trim().to_string();
        let q = query.to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let store = self.store.read(cx);
        let mut out: Vec<Entry> = store
            .library()
            .into_iter()
            .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
            .filter(|s| hit(s.title()) || hit(&s.source_name))
            .map(|s| Entry {
                group: "YOUR SERIES",
                label: s.title().into(),
                hint: match s.unread() {
                    0 => s.source_name.clone(),
                    n => format!("{n} new"),
                },
                go: Go::Series(s.source.clone(), s.url().into()),
            })
            .collect();
        out.extend(self.registry.read(cx).browsable(store).into_iter().filter(|s| hit(&format!("Browse {}", s.name))).map(|s| Entry {
            group: "BROWSE",
            label: format!("Browse {}", s.name),
            hint: s.lang.clone(),
            go: Go::Source(s.id.clone()),
        }));
        let cmd = |k: &str| crate::ui::shortcut_label(&[crate::ui::ShortcutMod::CmdOrCtrl], k);
        let cmd_shift = |k: &str| crate::ui::shortcut_label(&[crate::ui::ShortcutMod::CmdOrCtrl, crate::ui::ShortcutMod::Shift], k);
        let pages = [
            ("Library", Go::Tab(Tab::Library), String::new()),
            ("Updates", Go::Tab(Tab::Updates), String::new()),
            ("Feed", Go::Tab(Tab::Feed), cmd("9")),
            ("Global search", Go::Tab(Tab::Search), cmd_shift("F")),
            ("Statistics", Go::Tab(Tab::Stats), cmd("8")),
            ("History", Go::Tab(Tab::History), String::new()),
            ("Downloaded", Go::Tab(Tab::Saved), String::new()),
            ("Downloads", Go::Tab(Tab::Downloads), String::new()),
            ("Extensions", Go::Tab(Tab::Extensions), String::new()),
            ("Settings", Go::Tab(Tab::Settings), cmd(",")),
            ("Keyboard shortcuts", Go::Shortcuts, cmd("/")),
            ("Toggle Incognito", Go::ToggleIncognito, if store.prefs().incognito { "ON" } else { "OFF" }.into()),
            ("Refresh library", Go::RefreshLibrary, String::new()),
            ("Random series", Go::RandomSeries, String::new()),
            ("Open data folder", Go::OpenDataFolder, String::new()),
            ("Sync now", Go::Sync, "SyncYomi".into()),
        ];
        out.extend(pages.into_iter().filter(|(l, _, _)| hit(l)).map(|(l, go, hint)| Entry { group: "GO TO", label: l.into(), hint, go }));
        if should_include_themes(&q) {
            for t in theme::THEMES {
                let label = format!("Switch theme: {}", t.name);
                if hit(&label) || hit("theme") {
                    out.push(Entry { group: "THEMES", label, hint: if store.prefs().theme == t.id { "active".into() } else { String::new() }, go: Go::Theme(t.id.into()) });
                }
            }
        }
        if !query.is_empty() {
            let name = self.browse.read(cx).source_id().and_then(|id| self.registry.read(cx).source(id)).map(|s| s.name);
            out.push(Entry { group: "SEARCH", label: format!("Search every source for “{query}”"), hint: crate::ui::shortcut_enter().into(), go: Go::SearchAll(query.clone()) });
            if let Some(name) = name {
                out.push(Entry { group: "SEARCH", label: format!("Search {name} for “{query}”"), hint: String::new(), go: Go::Search(query) });
            }
        }
        out
    }

    fn sync_palette_entries(&mut self, cx: &App) {
        let Some(p) = self.palette.as_ref() else { return };
        let query = p.input.read(cx).text.clone();
        if !p.dirty && p.entries_query.as_deref() == Some(query.as_str()) {
            return;
        }
        let entries = self.build_entries(&query, cx);
        let (rows, entry_to_row) = palette_rows(entries.iter().map(|e| e.group));
        let Some(p) = self.palette.as_mut() else { return };
        p.selected = p.selected.min(entries.len().saturating_sub(1));
        p.entries = entries;
        p.rows = rows;
        p.entry_to_row = entry_to_row;
        p.entries_query = Some(query);
        p.dirty = false;
        p.reset_list = true;
    }

    fn pick(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_palette_entries(cx);
        let go = {
            let Some(p) = self.palette.as_ref() else { return };
            let i = index.unwrap_or(p.selected).min(p.entries.len().saturating_sub(1));
            p.entries.get(i).map(|e| e.go.clone())
        };
        let Some(go) = go else { return };
        self.close_palette(window, cx);
        match go {
            Go::Series(source, url) => {
                let Some(s) = self.store.read(cx).get(&source, &url).cloned() else { return };
                self.show(Tab::Library, window, cx);
                let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                self.open_manga(&browse::OpenManga { source, manga: s.manga }, window, cx);
            }
            Go::Source(id) => {
                self.show(Tab::Browse, window, cx);
                self.browse.update(cx, |b, cx| b.select(&id, cx));
            }
            Go::Tab(tab) => self.show(tab, window, cx),
            Go::Sync => sync::run(self.store.clone(), cx),
            Go::ToggleIncognito => {
                self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.incognito = !p.incognito));
                cx.notify();
            }
            Go::RefreshLibrary => {
                self.show(Tab::Library, window, cx);
                self.library.update(cx, |l, cx| l.check_for_updates(cx));
            }
            Go::RandomSeries => {
                let list = {
                    let store = self.store.read(cx);
                    store
                        .library()
                        .into_iter()
                        .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                if let Some(idx) = pick_random_index(list.len(), store::now_ms().unsigned_abs()) {
                    let s = list[idx].clone();
                    let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                    self.show(Tab::Library, window, cx);
                    self.open_manga(&browse::OpenManga { source, manga: s.manga }, window, cx);
                }
            }
            Go::Shortcuts => self.open_shortcuts(cx),
            Go::OpenDataFolder => {
                let dir = self.store.read(cx).dir();
                crate::open_folder(&dir);
            }
            Go::Theme(id) => {
                let accent = self.store.read(cx).prefs().accent.clone();
                self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.theme = id.clone()));
                theme::apply(&id, &accent);
                crate::app_icon::apply_to_window(window);
                cx.refresh_windows();
            }
            Go::SearchAll(query) => {
                self.show(Tab::Search, window, cx);
                self.global.update(cx, |g, cx| g.search(query, cx));
            }
            Go::Search(query) => {
                self.show(Tab::Browse, window, cx);
                let search = self.browse.read(cx).search.clone();
                search.update(cx, |s, cx| {
                    s.set_text(query, cx);
                    cx.emit(InputEvent::Submit);
                });
            }
        }
    }

    fn palette_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.palette.as_ref() else { return div().into_any_element() };
        match p.rows.get(ix).copied() {
            Some(PaletteRow::Header(group)) => div()
                .id(("pick-hdr", ix))
                .w_full()
                .h(u(PALETTE_HEADER_H_LOGICAL))
                .min_w_0()
                .truncate()
                .px(u(10.))
                .pt(u(10.))
                .pb(u(4.))
                .font_family(crate::fonts::mono())
                .text_size(u(10.5))
                .text_color(rgb(theme::faint()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(group.into())).into())
                .child(group)
                .into_any_element(),
            Some(PaletteRow::Entry(i)) => {
                let Some(e) = p.entries.get(i) else { return div().into_any_element() };
                let on = i == p.selected;
                let label = e.label.clone();
                let label_tip = label.clone();
                let hint = e.hint.clone();
                let hint_tip = hint.clone();
                div()
                    .id(("pick", i))
                    .w_full()
                    .h(u(PALETTE_ROW_H_LOGICAL))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .px(u(10.))
                    .rounded(u(8.))
                    .text_color(rgb(if on { theme::text() } else { theme::body() }))
                    .when(on, |d| d.bg(rgb(theme::hover())))
                    .hover(|d| d.bg(rgb(theme::hover())))
                    .cursor_pointer()
                    .child(
                        div()
                            .id(("pick-lbl", i))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(label_tip.clone().into())).into())
                            .child(label),
                    )
                    .when(!hint.is_empty(), |d| {
                        d.child(
                            div()
                                .id(("pick-hint", i))
                                .min_w_0()
                                .max_w(u(180.))
                                .truncate()
                                .text_right()
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.))
                                .text_color(rgb(theme::faint()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(hint_tip.clone().into())).into())
                                .child(hint),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(Some(i), window, cx)))
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    pub(crate) fn palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.palette.as_ref()?;
        let vp = crate::titlebar::viewport(window);
        let zoom = crate::zoom();
        let layout = palette_layout(f32::from(vp.width), f32::from(vp.height), zoom);
        self.sync_palette_entries(cx);
        let (input, scroll_list, empty, list_h, list_pad) = {
            let p = self.palette.as_mut()?;
            p.page_step = layout.page_step;
            if p.zoom_seen != zoom {
                p.zoom_seen = zoom;
                p.list.remeasure();
            }
            if p.reset_list || p.rows.len() != p.list.item_count() {
                p.list.reset_with_uniform_height(p.rows.len(), u(PALETTE_ROW_H_LOGICAL));
                if !p.rows.is_empty() {
                    let target = scroll_target_for_entry(p.selected, &p.entry_to_row);
                    p.list.scroll_to_reveal_item(target);
                }
                p.reset_list = false;
            }
            let max_list_h = (layout.box_max_h - layout.chrome_h).max(0.);
            let list_pad = if max_list_h < PALETTE_LIST_PAD_LOGICAL * 2. * zoom { 0. } else { PALETTE_LIST_PAD_LOGICAL };
            let list_h = palette_list_height(&p.rows, layout.box_max_h, layout.chrome_h, zoom);
            (p.input.clone(), p.list.clone(), p.rows.is_empty(), list_h, list_pad)
        };
        let this = cx.entity();
        let pad_top = layout.pad_top;
        let rise_px = layout.rise_px;
        Some(
            div()
                .id("palette")
                .absolute()
                .inset_0()
                .bg(theme::scrim(0x8C))
                .flex()
                .justify_center()
                .px(px(layout.pad_x))
                .pt(px(pad_top))
                .pb(px(layout.pad_bottom))
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .capture_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, window, cx| {
                    let Some(p) = this.palette.as_ref() else { return };
                    if p.input.read(cx).is_composing() {
                        return;
                    }
                    let mods = &ev.keystroke.modifiers;
                    let is_alt_gr = cfg!(windows) && mods.control && mods.alt && !mods.platform;
                    if is_alt_gr {
                        return;
                    }
                    let plain = !mods.control && !mods.alt && !mods.platform && !mods.shift;
                    let nav = match ev.keystroke.key.as_str() {
                        "escape" if plain => {
                            this.close_palette(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "down" if plain => PaletteNav::Down,
                        "up" if plain => PaletteNav::Up,
                        "home" if plain => PaletteNav::Home,
                        "end" if plain => PaletteNav::End,
                        "pageup" if plain => PaletteNav::PageUp,
                        "pagedown" if plain => PaletteNav::PageDown,
                        _ => return,
                    };
                    this.sync_palette_entries(cx);
                    if let Some(p) = this.palette.as_mut() {
                        let next = move_selection(p.selected, p.entries.len(), p.page_step, nav);
                        p.selected = next;
                        if !p.rows.is_empty() {
                            let target = scroll_target_for_entry(next, &p.entry_to_row);
                            p.list.scroll_to_reveal_item(target);
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(
                    crate::ui::apply_overlay_rim_stateful(
                        div()
                            .id("palette-box")
                            .w(px(layout.box_w))
                            .max_w_full()
                            .max_h(px(layout.box_max_h))
                            .flex()
                            .flex_col()
                            .rounded(u(crate::design::resolved().radii.card))
                            .bg(rgb(theme::surface()))
                            .shadow_lg()
                            .overflow_hidden(),
                        &crate::design::resolved(),
                    )
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(div().flex_none().p(u(10.)).border_b_1().border_color(rgb(theme::line())).child(input))
                        .child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .h(px(list_h))
                                .w_full()
                                .p(u(list_pad))
                                .when(empty, |d| d.child(div().size_full().flex().items_center().justify_center().text_color(rgb(theme::muted())).child("Nothing matches.")))
                                .when(!empty, |d| {
                                    d.child(list(scroll_list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.palette_row(ix, cx))).size_full())
                                })
                                .child(crate::scrollbar("palette-scroll", scroll_list)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(u(12.))
                                .py(u(8.))
                                .border_t_1()
                                .border_color(rgb(theme::rule()))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(14.))
                                .text_size(u(11.5))
                                .text_color(rgb(theme::faint()))
                                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("↑↓")).child("Navigate"))
                                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("PgUp/Dn")).child("Jump"))
                                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Home/End")).child("Bounds"))
                                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Enter")).child("Open"))
                                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Esc")).child("Close")),
                        ),
                )
                // Fades in and rises a little. The state is dropped while closed, so it plays on every open.
                .with_animation("palette-in", Animation::new(std::time::Duration::from_millis(160)).with_easing(gpui::ease_out_quint()), move |d, t| {
                    d.opacity(t).pt(px(pad_top + rise_px * (1. - t)))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_layout_stays_inside_viewport_at_150_percent_zoom() {
        for (w, h, z) in [(1280., 860., 1.5), (800., 500., 1.5), (1920., 1200., 1.0), (500., 320., 1.5)] {
            let l = palette_layout(w, h, z);
            assert!(l.pad_x * 2. + l.box_w <= w + 0.01, "horizontal overflow at {w}x{h}@{z}: {l:?}");
            assert!(l.pad_top + l.rise_px + l.box_max_h + l.pad_bottom <= h + 0.01, "vertical overflow at {w}x{h}@{z}: {l:?}");
            assert!(l.page_step >= 1);
            assert!(l.pad_x > 0. && l.pad_bottom > 0.);
        }
    }

    #[test]
    fn move_selection_handles_arrows_home_end_and_paging() {
        assert_eq!(move_selection(0, 0, 8, PaletteNav::Down), 0);
        assert_eq!(move_selection(0, 0, 8, PaletteNav::End), 0);
        assert_eq!(move_selection(0, 10, 4, PaletteNav::Up), 0);
        assert_eq!(move_selection(0, 10, 4, PaletteNav::Down), 1);
        assert_eq!(move_selection(9, 10, 4, PaletteNav::Down), 9);
        assert_eq!(move_selection(3, 10, 4, PaletteNav::Home), 0);
        assert_eq!(move_selection(3, 10, 4, PaletteNav::End), 9);
        assert_eq!(move_selection(2, 10, 4, PaletteNav::PageDown), 6);
        assert_eq!(move_selection(8, 10, 4, PaletteNav::PageDown), 9);
        assert_eq!(move_selection(2, 10, 4, PaletteNav::PageUp), 0);
        assert_eq!(move_selection(8, 10, 4, PaletteNav::PageUp), 4);
    }

    #[test]
    fn themes_hidden_on_empty_query() {
        assert!(!should_include_themes(""));
        assert!(should_include_themes("theme"));
        assert!(should_include_themes("kuro"));
    }

    #[test]
    fn index_from_seed_bounds_and_empty() {
        assert_eq!(index_from_seed(0, 42), None);
        assert_eq!(index_from_seed(5, 13), Some(3));
        assert!(index_from_seed(5, u64::MAX).is_some_and(|i| i < 5));
    }

    #[test]
    fn palette_rows_maps_entry_indices_past_headers() {
        let (rows, entry_to_row) = palette_rows(["YOUR SERIES", "YOUR SERIES", "GO TO"]);
        assert_eq!(
            rows,
            vec![
                PaletteRow::Header("YOUR SERIES"),
                PaletteRow::Entry(0),
                PaletteRow::Entry(1),
                PaletteRow::Header("GO TO"),
                PaletteRow::Entry(2),
            ]
        );
        assert_eq!(entry_to_row, vec![1, 2, 4]);
        assert_eq!(scroll_target_for_entry(0, &entry_to_row), 0);
        assert_eq!(scroll_target_for_entry(1, &entry_to_row), 2);
        assert_eq!(scroll_target_for_entry(2, &entry_to_row), 4);
    }

    #[test]
    fn palette_list_height_is_nonzero_and_capped() {
        let l = palette_layout(1280., 860., 1.5);
        assert!(palette_list_height(&[], l.box_max_h, l.chrome_h, 1.5) > 0.);
        let few = vec![PaletteRow::Header("GO TO"), PaletteRow::Entry(0), PaletteRow::Entry(1)];
        let few_h = palette_list_height(&few, l.box_max_h, l.chrome_h, 1.5);
        assert!(few_h > 100. && few_h < l.box_max_h);
        let many: Vec<_> = (0..100).map(PaletteRow::Entry).collect();
        let many_h = palette_list_height(&many, l.box_max_h, l.chrome_h, 1.5);
        assert!(many_h <= l.box_max_h - l.chrome_h + 0.01);

        let narrow = palette_layout(600., 500., 1.5);
        assert!(narrow.chrome_h > l.chrome_h, "wrapped footer reserves extra chrome height");
        let tiny = palette_layout(400., 180., 1.5);
        let tiny_h = palette_list_height(&many, tiny.box_max_h, tiny.chrome_h, 1.5);
        assert!(tiny_h + tiny.chrome_h <= tiny.box_max_h + 0.01 || tiny_h == 0.);
    }
}

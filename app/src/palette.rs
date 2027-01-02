//! ⌘K / Ctrl+K: jump to a series in your library, a source, or a page, or search the current source.

use crate::input::{InputEvent, TextInput};
use crate::{Root, Tab, app::BrowseSub, browse, covers, design, store, sync, theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, Subscription,
    Window, div, list, prelude::FluentBuilder, px, rgb,
};

#[derive(Clone)]
enum Go {
    Series(String, String),
    Source(String),
    Tab(Tab),
    BrowseSub(BrowseSub),
    SettingsPage(crate::settings::SettingsPage),
    DesignStudio,
    LogoStudio,
    Search(String),
    SearchAll(String),
    Sync,
    ToggleIncognito,
    RefreshLibrary,
    RandomSeries,
    Shortcuts,
    LockApp,
    OpenDataFolder,
    Theme(String),
}

#[derive(Clone)]
struct SeriesCoverMeta {
    source_id: String,
    override_cover: Option<std::path::PathBuf>,
    ov_gen: u64,
    thumb_url: Option<String>,
    title: String,
}

struct Entry {
    group: &'static str,
    label: String,
    subtitle: Option<String>,
    hint: String,
    cover: Option<SeriesCoverMeta>,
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
const PALETTE_LIST_PAD_LOGICAL: f32 = 6.;

fn palette_grouped(variant: design::Variant) -> bool {
    matches!(variant, design::Variant::A | design::Variant::D)
}

fn palette_show_covers(variant: design::Variant) -> bool {
    matches!(variant, design::Variant::B | design::Variant::D)
}

fn palette_compact_footer(variant: design::Variant) -> bool {
    matches!(variant, design::Variant::Current | design::Variant::C)
}

fn palette_row_h_logical(variant: design::Variant) -> f32 {
    match variant {
        design::Variant::C => 34.,
        design::Variant::B | design::Variant::D => 44.,
        design::Variant::Current | design::Variant::A => 36.,
    }
}

fn palette_max_box_w_logical(variant: design::Variant) -> f32 {
    if variant == design::Variant::C { 460. } else { 620. }
}

fn palette_chrome_h_logical(box_w_logical: f32, compact_footer: bool) -> f32 {
    if compact_footer {
        if box_w_logical < 200. { 148. } else { 96. }
    } else if box_w_logical < 200. {
        240.
    } else if box_w_logical < 230. {
        204.
    } else if box_w_logical < 310. {
        166.
    } else if box_w_logical < 580. {
        138.
    } else {
        96.
    }
}

fn palette_list_height(rows: &[PaletteRow], row_h_logical: f32, box_max_h: f32, chrome_h: f32, zoom: f32) -> f32 {
    let z = zoom.max(0.01);
    let max_list_h = (box_max_h - chrome_h).max(0.);
    if rows.is_empty() {
        return (68. * z).min(max_list_h);
    }
    let content_h: f32 = rows
        .iter()
        .map(|row| match row {
            PaletteRow::Header(_) => PALETTE_HEADER_H_LOGICAL * z,
            PaletteRow::Entry(_) => row_h_logical * z,
        })
        .sum::<f32>()
        + PALETTE_LIST_PAD_LOGICAL * 2. * z;
    content_h.max(row_h_logical * z).min(max_list_h)
}

fn palette_layout(vp_w: f32, vp_h: f32, zoom: f32, variant: design::Variant) -> PaletteLayout {
    let z = zoom.max(0.01);
    let vp_w = vp_w.max(1.);
    let vp_h = vp_h.max(1.);
    let row_h_logical = palette_row_h_logical(variant);
    let pad_x = (16. * z).min(vp_w * 0.05);
    let pad_bottom = (16. * z).min(vp_h * 0.06);
    let pad_top = (vp_h * 0.12).clamp((16. * z).min(vp_h * 0.1), 110. * z);
    let rise_px = (12. * z).min((vp_h - pad_top - pad_bottom - 140. * z).max(0.) * 0.25);
    let avail_h = (vp_h - pad_top - pad_bottom - rise_px).max(1.);
    let box_max_h = avail_h.min(480. * z);
    let box_w = (vp_w - pad_x * 2.).max(1.).min(palette_max_box_w_logical(variant) * z);
    let chrome_h = palette_chrome_h_logical(box_w / z, palette_compact_footer(variant)) * z;
    let list_h = (box_max_h - chrome_h).max(row_h_logical * z);
    let page_step = (list_h / (row_h_logical * z)).floor().max(1.) as usize;
    PaletteLayout { pad_x, pad_top, pad_bottom, box_w, box_max_h, chrome_h, rise_px, page_step }
}

fn should_include_themes(query_lower: &str) -> bool {
    !query_lower.is_empty()
}

fn palette_rows(groups: impl IntoIterator<Item = &'static str>, grouped: bool) -> (Vec<PaletteRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut entry_to_row = Vec::new();
    let mut last = "";
    for (i, group) in groups.into_iter().enumerate() {
        if grouped && group != last {
            last = group;
            rows.push(PaletteRow::Header(group));
        }
        entry_to_row.push(rows.len());
        rows.push(PaletteRow::Entry(i));
    }
    (rows, entry_to_row)
}

fn latest_chapter_label(s: &store::Series) -> Option<String> {
    let best_ch = s
        .visible()
        .iter()
        .filter_map(|c| {
            let n = crate::chapter_num::chapter_number(c)?;
            (n.is_finite() && n >= 0.0).then_some(n)
        })
        .fold(None::<f64>, |acc, n| Some(acc.map_or(n, |a| a.max(n))));
    if let Some(num) = best_ch {
        return Some(if (num - num.round()).abs() < 1e-4 {
            format!("Ch. {}", num.round() as i64)
        } else {
            format!("Ch. {num}")
        });
    }
    s.progress
        .as_ref()
        .map(|p| p.chapter_name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

fn series_subtitle(latest: Option<String>, source_name: &str) -> Option<String> {
    match (latest, source_name.trim()) {
        (Some(ch), src) if !src.is_empty() => Some(format!("{ch} · {src}")),
        (None, src) if !src.is_empty() => Some(src.to_string()),
        (Some(ch), _) => Some(ch),
        (None, _) => None,
    }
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
    variant_seen: design::Variant,
    input: Entity<TextInput>,
    last_query: String,
    entries_query: Option<String>,
    entries: Vec<Entry>,
    rows: Vec<PaletteRow>,
    entry_to_row: Vec<usize>,
    dirty: bool,
    store_gen_seen: (u64, u64, u64),
    reset_list: bool,
    selected: usize,
    page_step: usize,
    _subs: Vec<Subscription>,
}

fn entry_icon(go: &Go) -> &'static str {
    match go {
        Go::Series(_, _) => "icons/book-open.svg",
        Go::Source(_) => "icons/globe.svg",
        Go::Tab(Tab::Library) => "icons/home.svg",
        Go::Tab(Tab::Updates) => "icons/refresh.svg",
        Go::Tab(Tab::History) => "icons/clock.svg",
        Go::Tab(Tab::Saved) => "icons/archive.svg",
        Go::Tab(Tab::Browse) => "icons/globe.svg",
        Go::Tab(Tab::Downloads) => "icons/download.svg",
        Go::Tab(Tab::Extensions) => "icons/layers.svg",
        Go::Tab(Tab::Stats) => "icons/grid.svg",
        Go::Tab(Tab::Feed) => "icons/zap.svg",
        Go::Tab(Tab::Search) => "icons/search.svg",
        Go::Tab(Tab::Settings) => "icons/wrench.svg",
        Go::BrowseSub(BrowseSub::Sources) => "icons/globe.svg",
        Go::BrowseSub(BrowseSub::Extensions) => "icons/layers.svg",
        Go::BrowseSub(BrowseSub::Migrate) => "icons/refresh.svg",
        Go::SettingsPage(page) => {
            use crate::settings::SettingsPage;
            match page {
                SettingsPage::Appearance => "icons/palette.svg",
                SettingsPage::Library => "icons/grid.svg",
                SettingsPage::Reader => "icons/book-open.svg",
                SettingsPage::Downloads => "icons/download.svg",
                SettingsPage::Tracking => "icons/bookmark.svg",
                SettingsPage::Connections => "icons/globe.svg",
                SettingsPage::Browse => "icons/search.svg",
                SettingsPage::DataStorage => "icons/archive.svg",
                SettingsPage::Security => "icons/lock.svg",
                SettingsPage::Advanced => "icons/wrench.svg",
                SettingsPage::About => "icons/sparkle.svg",
            }
        }
        Go::DesignStudio | Go::LogoStudio => "icons/palette.svg",
        Go::Search(_) | Go::SearchAll(_) => "icons/search.svg",
        Go::Sync | Go::RefreshLibrary => "icons/refresh.svg",
        Go::ToggleIncognito => "icons/eye-off.svg",
        Go::RandomSeries => "icons/sparkle.svg",
        Go::Shortcuts => "icons/keyboard.svg",
        Go::LockApp => "icons/lock.svg",
        Go::OpenDataFolder => "icons/icon-folder.svg",
        Go::Theme(_) => "icons/palette.svg",
    }
}

impl Root {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new("Series, sources, or something to do…", cx);
            i.icon = true;
            i.borderless = true;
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
    let store_obs = cx.observe(&self.store, |this, store, cx| {
        let s = store.read(cx);
        let cur_gen = (s.library_gen(), s.progress_gen(), s.overrides_gen());
        if let Some(p) = this.palette.as_mut()
            && p.store_gen_seen != cur_gen
        {
            p.store_gen_seen = cur_gen;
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
            variant_seen: design::resolved().families.palette,
            input,
            last_query: String::new(),
            entries_query: None,
            entries: vec![],
            rows: vec![],
            entry_to_row: vec![],
            dirty: true,
            store_gen_seen: {
                let s = self.store.read(cx);
                (s.library_gen(), s.progress_gen(), s.overrides_gen())
            },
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

    fn build_entries(&self, query: &str, variant: design::Variant, cx: &App) -> Vec<Entry> {
        let query = query.trim().to_string();
        let q = query.to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let show_sub = palette_show_covers(variant);
        let store = self.store.read(cx);
        let mut out: Vec<Entry> = store
            .library()
            .into_iter()
            .filter(|s| store.is_visible(crate::store::Area::Library, s, false))
            .filter(|s| {
                let disp = store.display_title(&s.source, s.url(), s.title());
                let ov = store.override_for(&s.source, s.url());
                let author = ov.and_then(|o| (!o.author.is_empty()).then_some(o.author.as_str())).or_else(|| s.manga["author"].as_str()).unwrap_or("");
                let artist = ov.and_then(|o| (!o.artist.is_empty()).then_some(o.artist.as_str())).or_else(|| s.manga["artist"].as_str()).unwrap_or("");
                let genre_hit = if let Some(g) = ov.and_then(|o| (!o.genre.is_empty()).then_some(o.genre.as_str())) {
                    hit(g)
                } else {
                    match &s.manga["genre"] {
                        serde_json::Value::String(g) => hit(g),
                        serde_json::Value::Array(arr) => arr.iter().filter_map(|v| v.as_str()).any(hit),
                        _ => q.is_empty(),
                    }
                };
                hit(disp) || hit(s.title()) || hit(&s.source_name) || hit(author) || hit(artist) || genre_hit
            })
            .map(|s| {
                let title = store.display_title(&s.source, s.url(), s.title()).to_string();
                let subtitle = series_subtitle(latest_chapter_label(s), &s.source_name);
                let hint = if variant == design::Variant::Current {
                    String::new()
                } else {
                    match s.unread() {
                        0 if show_sub => String::new(),
                        0 => s.source_name.clone(),
                        n => format!("{n} new"),
                    }
                };
                Entry {
                    group: "SERIES",
                    label: title.clone(),
                    subtitle,
                    hint,
                    cover: Some(SeriesCoverMeta {
                        source_id: s.source.clone(),
                        override_cover: store.override_cover(&s.source, s.url()),
                        ov_gen: store.overrides_gen(),
                        thumb_url: s.manga["thumbnailUrl"]
                            .as_str()
                            .filter(|u| !u.trim().is_empty())
                            .map(str::to_string),
                        title,
                    }),
                    go: Go::Series(s.source.clone(), s.url().into()),
                }
            })
            .collect();
        let cmd = |k: &str| crate::ui::shortcut_label(&[crate::ui::ShortcutMod::CmdOrCtrl], k);
        let cmd_shift = |k: &str| crate::ui::shortcut_label(&[crate::ui::ShortcutMod::CmdOrCtrl, crate::ui::ShortcutMod::Shift], k);
        let actions = [
            ("Sync now", Go::Sync, "SyncYomi".into()),
            ("Toggle Incognito", Go::ToggleIncognito, if store.prefs().incognito { "ON" } else { "OFF" }.into()),
            ("Refresh library", Go::RefreshLibrary, String::new()),
            ("Random series", Go::RandomSeries, String::new()),
            ("Open data folder", Go::OpenDataFolder, String::new()),
            ("Lock app", Go::LockApp, crate::ui::shortcut_label(&[crate::ui::ShortcutMod::CmdOrCtrl, crate::ui::ShortcutMod::Alt], "L")),
            ("Keyboard shortcuts", Go::Shortcuts, cmd("/")),
        ];
        out.extend(actions.into_iter().filter(|(l, _, _)| hit(l)).map(|(l, go, hint)| Entry {
            group: "ACTIONS",
            label: l.into(),
            subtitle: None,
            hint,
            cover: None,
            go,
        }));
        let pages = [
            ("Library", Go::Tab(Tab::Library), if variant == design::Variant::Current { String::new() } else { cmd("1") }),
            ("Updates", Go::Tab(Tab::Updates), if variant == design::Variant::Current { String::new() } else { cmd("2") }),
            ("History", Go::Tab(Tab::History), if variant == design::Variant::Current { String::new() } else { cmd("3") }),
            ("Offline", Go::Tab(Tab::Saved), if variant == design::Variant::Current { String::new() } else { cmd("4") }),
            ("Browse", Go::Tab(Tab::Browse), cmd("5")),
            ("Sources", Go::BrowseSub(BrowseSub::Sources), String::new()),
            ("Migrate", Go::BrowseSub(BrowseSub::Migrate), String::new()),
            ("Downloads", Go::Tab(Tab::Downloads), if variant == design::Variant::Current { String::new() } else { cmd("6") }),
            ("Extensions", Go::Tab(Tab::Extensions), if variant == design::Variant::Current { String::new() } else { cmd("7") }),
            ("Statistics", Go::Tab(Tab::Stats), cmd("8")),
            ("Feed", Go::Tab(Tab::Feed), cmd("9")),
            ("Global search", Go::Tab(Tab::Search), cmd_shift("F")),
            ("Settings", Go::Tab(Tab::Settings), cmd(",")),
            ("Design Studio", Go::DesignStudio, String::new()),
            ("Logo Studio", Go::LogoStudio, String::new()),
            ("Settings · Appearance", Go::SettingsPage(crate::settings::SettingsPage::Appearance), String::new()),
            ("Settings · Library", Go::SettingsPage(crate::settings::SettingsPage::Library), String::new()),
            ("Settings · Reader", Go::SettingsPage(crate::settings::SettingsPage::Reader), String::new()),
            ("Settings · Downloads", Go::SettingsPage(crate::settings::SettingsPage::Downloads), String::new()),
            ("Settings · Tracking", Go::SettingsPage(crate::settings::SettingsPage::Tracking), String::new()),
            ("Settings · Connections", Go::SettingsPage(crate::settings::SettingsPage::Connections), String::new()),
            ("Settings · Browse", Go::SettingsPage(crate::settings::SettingsPage::Browse), String::new()),
            ("Settings · Data & storage", Go::SettingsPage(crate::settings::SettingsPage::DataStorage), String::new()),
            ("Settings · Security & privacy", Go::SettingsPage(crate::settings::SettingsPage::Security), String::new()),
            ("Settings · Advanced", Go::SettingsPage(crate::settings::SettingsPage::Advanced), String::new()),
            ("Settings · About", Go::SettingsPage(crate::settings::SettingsPage::About), String::new()),
        ];
        out.extend(pages.into_iter().filter(|(l, go, _)| {
            hit(l) || (matches!(go, Go::Tab(Tab::Saved)) && (hit("Saved") || hit("Downloaded")))
        }).map(|(l, go, hint)| Entry {
            group: "PAGES",
            label: l.into(),
            subtitle: None,
            hint,
            cover: None,
            go,
        }));
        out.extend(self.registry.read(cx).browsable(store).into_iter().filter(|s| hit(&format!("Browse {}", s.name))).map(|s| Entry {
            group: "SOURCES",
            label: format!("Browse {}", s.name),
            subtitle: None,
            hint: if s.lang.is_empty() || s.lang.eq_ignore_ascii_case("all") {
                String::new()
            } else {
                crate::registry::lang_label(&s.lang)
            },
            cover: None,
            go: Go::Source(s.id.clone()),
        }));
        if should_include_themes(&q) {
            for t in theme::THEMES {
                let label = format!("Switch theme: {}", t.name);
                let tone_hit = (t.is_light && hit("light")) || (!t.is_light && hit("dark"));
                if hit(&label) || hit("theme") || tone_hit {
                    out.push(Entry {
                        group: "THEMES",
                        label,
                        subtitle: None,
                        hint: if store.prefs().theme == t.id { "active".into() } else { String::new() },
                        cover: None,
                        go: Go::Theme(t.id.into()),
                    });
                }
            }
        }
        if !query.is_empty() {
            let name = self.browse.read(cx).source_id().and_then(|id| self.registry.read(cx).source(id)).map(|s| s.name);
            out.push(Entry {
                group: "SEARCH",
                label: format!("Search every source for “{query}”"),
                subtitle: None,
                hint: String::new(),
                cover: None,
                go: Go::SearchAll(query.clone()),
            });
            if let Some(name) = name {
                out.push(Entry {
                    group: "SEARCH",
                    label: format!("Search {name} for “{query}”"),
                    subtitle: None,
                    hint: String::new(),
                    cover: None,
                    go: Go::Search(query),
                });
            }
        }
        out
    }

    fn sync_palette_entries(&mut self, cx: &App) {
        let variant = design::resolved().families.palette;
        let Some(p) = self.palette.as_ref() else { return };
        let query = p.input.read(cx).text.clone();
        if !p.dirty && p.variant_seen == variant && p.entries_query.as_deref() == Some(query.as_str()) {
            return;
        }
        let entries = self.build_entries(&query, variant, cx);
        let (rows, entry_to_row) = palette_rows(entries.iter().map(|e| e.group), palette_grouped(variant));
        let Some(p) = self.palette.as_mut() else { return };
        p.selected = p.selected.min(entries.len().saturating_sub(1));
        p.variant_seen = variant;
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
            Go::BrowseSub(sub) => {
                self.show(Tab::Browse, window, cx);
                self.browse_in_source = false;
                self.browse_sub = sub;
                let idx = match sub {
                    BrowseSub::Sources => 0,
                    BrowseSub::Extensions => 1,
                    BrowseSub::Migrate => 2,
                };
                self.browse_tabs.pick(idx);
                self.sources_view.update(cx, |s, cx| s.set_migrate_mode(sub == BrowseSub::Migrate, cx));
                cx.notify();
            }
            Go::SettingsPage(page) => {
                self.show(Tab::Settings, window, cx);
                if let Some(s) = self.settings.clone() {
                    s.update(cx, |s, cx| s.open_page(page, cx));
                }
            }
            Go::DesignStudio => {
                self.show(Tab::Settings, window, cx);
                if let Some(s) = self.settings.clone() {
                    s.update(cx, |s, cx| s.open_design_studio(cx));
                }
            }
            Go::LogoStudio => {
                self.show(Tab::Settings, window, cx);
                if let Some(s) = self.settings.clone() {
                    s.update(cx, |s, cx| s.open_page(crate::settings::SettingsPage::Appearance, cx));
                }
            }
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
                } else {
                    self.show_toast("Your library is empty — add a series from Browse first.".into(), false, cx);
                }
            }
            Go::Shortcuts => self.open_shortcuts(cx),
            Go::LockApp => {
                let p = self.store.read(cx).prefs();
                if crate::app::lock::can_lock_app(&p.privacy_pin_hash, p.app_lock_hello) {
                    self.lock_if_configured(cx);
                } else {
                    self.show_toast("Set up a PIN or Windows Hello in Settings › Security & privacy.".into(), false, cx);
                }
            }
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

    fn palette_row(&mut self, ix: usize, scroll_pad: f32, row_count: usize, cx: &mut Context<Self>) -> AnyElement {
        let r = design::resolved();
        let variant = r.families.palette;
        let show_covers = palette_show_covers(variant);
        let row_h = palette_row_h_logical(variant);
        let pad_top = if ix == 0 { PALETTE_LIST_PAD_LOGICAL } else { 0. };
        let pad_bot = if ix + 1 == row_count { PALETTE_LIST_PAD_LOGICAL } else { 0. };
        let (row_kind, on, label, subtitle, hint, cover_meta, icon_path) = {
            let Some(p) = self.palette.as_ref() else { return div().into_any_element() };
            match p.rows.get(ix).copied() {
                Some(PaletteRow::Header(group)) => (Some(group), false, String::new(), None, String::new(), None, ""),
                Some(PaletteRow::Entry(i)) => {
                    let Some(e) = p.entries.get(i) else { return div().into_any_element() };
                    (None, i == p.selected, e.label.clone(), e.subtitle.clone(), e.hint.clone(), e.cover.clone(), entry_icon(&e.go))
                }
                None => return div().into_any_element(),
            }
        };
        if let Some(group) = row_kind {
            return div()
                .id(("pick-hdr", ix))
                .w_full()
                .h(u(PALETTE_HEADER_H_LOGICAL + pad_top + pad_bot))
                .pl(u(16.))
                .pr(u(scroll_pad + 10.))
                .pt(u(10. + pad_top))
                .pb(u(4. + pad_bot))
                .min_w_0()
                .truncate()
                .font_family(crate::fonts::mono())
                .text_size(u(10.5))
                .text_color(rgb(theme::faint()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(group.into())).into())
                .child(group)
                .into_any_element();
        }
        let i = match self.palette.as_ref().and_then(|p| p.rows.get(ix).copied()) {
            Some(PaletteRow::Entry(i)) => i,
            _ => return div().into_any_element(),
        };
        // Uniform 22px leading icon slot across ALL groups so text edges align pixel-for-pixel (`Palette A`).
        let lead_el: AnyElement = if show_covers && let Some(cm) = cover_meta {
            let image = if let Some(path) = cm.override_cover {
                let key = format!("ovcover:{}:{}", cm.ov_gen, path.display());
                self.palette_covers.get(
                    &self.cache,
                    Some(covers::Fetch::File(path)),
                    Some(&key),
                    |root: &mut Root| &mut root.palette_covers,
                    cx,
                )
            } else {
                let src = self.registry.read(cx).source(&cm.source_id);
                self.palette_covers.get(
                    &self.cache,
                    src.map(covers::Fetch::Cover),
                    cm.thumb_url.as_deref(),
                    |root: &mut Root| &mut root.palette_covers,
                    cx,
                )
            };
            let thumb_r = r.radii.badge.min(4.);
            let initial = cm.title.chars().next().unwrap_or('?').to_uppercase().to_string();
            match image {
                Some(img) => div()
                    .flex_none()
                    .w(u(22.))
                    .h(u(30.))
                    .rounded(u(thumb_r))
                    .overflow_hidden()
                    .bg(rgb(theme::hover()))
                    .child(gpui::img(img).size_full().object_fit(gpui::ObjectFit::Cover))
                    .into_any_element(),
                None => div()
                    .flex_none()
                    .w(u(22.))
                    .h(u(30.))
                    .rounded(u(thumb_r))
                    .bg(rgb(theme::hover()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(crate::fonts::display())
                    .text_size(u(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::muted()))
                    .child(initial)
                    .into_any_element(),
            }
        } else {
            div()
                .flex_none()
                .w(u(22.))
                .h(u(22.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui::svg()
                        .path(icon_path)
                        .size(u(14.))
                        .text_color(rgb(if on { theme::accent_text() } else { theme::muted() })),
                )
                .into_any_element()
        };
        let label_tip = label.clone();
        let hint_tip = hint.clone();
        let active_bg = if variant == design::Variant::Current {
            rgb(theme::hover())
        } else {
            theme::wash_rgba(theme::accent())
        };
        let text_col = div()
            .id(("pick-lbl", i))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(label_tip.clone().into())).into())
            .child(div().min_w_0().truncate().child(label))
            .when_some(subtitle.filter(|_| show_covers), |col, sub| {
                col.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::fonts::mono())
                        .text_size(u(10.5))
                        .text_color(rgb(theme::muted()))
                        .child(sub),
                )
            });
        let enter_cap = crate::ui::shortcut_enter();
        let show_enter_cap = on && variant != design::Variant::Current && hint != enter_cap;
        div()
            .w_full()
            .pl(u(6.))
            .pr(u(scroll_pad))
            .pt(u(pad_top))
            .pb(u(pad_bot))
            .child(
                div()
                    .id(("pick", i))
                    .w_full()
                    .h(u(row_h))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .px(u(10.))
                    .rounded(u(r.radii.ctrl))
                    .text_color(rgb(if on { theme::text() } else { theme::body() }))
                    .when(on, |d| d.bg(active_bg))
                    .when(!on, |d| d.hover(|d| d.bg(rgb(theme::hover()))))
                    .cursor_pointer()
                    .child(lead_el)
                    .child(text_col)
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
                    .when(show_enter_cap, |d| d.child(crate::ui::kbd(enter_cap)))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over
                            && let Some(p) = this.palette.as_mut()
                            && p.selected != i
                        {
                            p.selected = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(Some(i), window, cx))),
            )
            .into_any_element()
    }

    pub(crate) fn palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.palette.as_ref()?;
        let r = design::resolved();
        let variant = r.families.palette;
        let grouped = palette_grouped(variant);
        let row_h = palette_row_h_logical(variant);
        let compact_footer = palette_compact_footer(variant);
        let vp = crate::titlebar::viewport(window);
        let zoom = crate::zoom();
        let layout = palette_layout(f32::from(vp.width), f32::from(vp.height), zoom, variant);
        self.sync_palette_entries(cx);
        let (input, scroll_list, empty, row_count, only_search, query_non_empty, box_h) = {
            let p = self.palette.as_mut()?;
            p.page_step = layout.page_step;
            if p.zoom_seen != zoom {
                p.zoom_seen = zoom;
                p.list.remeasure();
            }
            if p.reset_list || p.rows.len() != p.list.item_count() {
                if grouped {
                    p.list.reset(p.rows.len());
                } else {
                    p.list.reset_with_uniform_height(p.rows.len(), u(row_h));
                }
                if !p.rows.is_empty() {
                    let target = scroll_target_for_entry(p.selected, &p.entry_to_row);
                    p.list.scroll_to_reveal_item(target);
                }
                p.reset_list = false;
            }
            let only_search = !p.entries.is_empty() && p.entries.iter().all(|e| e.group == "SEARCH");
            let qne = !p.input.read(cx).text.trim().is_empty();
            let banner_h = if only_search && qne { 36. * zoom } else { 0. };
            let chrome_h = layout.chrome_h + banner_h;
            let list_h = palette_list_height(&p.rows, row_h, layout.box_max_h, chrome_h, zoom);
            let fit_h = (list_h + chrome_h).min(layout.box_max_h).min(480. * zoom);
            (p.input.clone(), p.list.clone(), p.rows.is_empty(), p.rows.len(), only_search, qne, fit_h)
        };
        let scroll_pad = 6. + crate::ui::dynamic_scroll_gutter(f32::from(scroll_list.max_offset_for_scrollbar().y));
        let this = cx.entity();
        let pad_top = layout.pad_top;
        let rise_px = layout.rise_px;
        let footer = if compact_footer {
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
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd(crate::ui::shortcut_enter())).child("Open"))
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Esc")).child("Close"))
        } else {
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
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Up/Down")).child("Navigate"))
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("PgUp/Dn")).child("Jump"))
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Home/End")).child("Bounds"))
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd(crate::ui::shortcut_enter())).child("Open"))
                .child(div().flex().items_center().gap(u(5.)).child(crate::ui::kbd("Esc")).child("Close"))
        };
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
                    let ctrl_only = mods.control && !mods.alt && !mods.platform && !mods.shift;
                    let empty_input = p.input.read(cx).text.is_empty();
                    let nav = match ev.keystroke.key.as_str() {
                        "escape" if plain => {
                            if !empty_input {
                                p.input.clone().update(cx, |i, cx| i.clear(cx));
                                cx.stop_propagation();
                                cx.notify();
                            } else {
                                this.close_palette(window, cx);
                                cx.stop_propagation();
                            }
                            return;
                        }
                        "down" if plain => PaletteNav::Down,
                        "up" if plain => PaletteNav::Up,
                        "home" if (plain && empty_input) || ctrl_only => PaletteNav::Home,
                        "end" if (plain && empty_input) || ctrl_only => PaletteNav::End,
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
                            .h(px(box_h))
                            .max_w_full()
                            .max_h(px(layout.box_max_h))
                            .flex()
                            .flex_col()
                            .rounded(u(r.radii.card))
                            .bg(rgb(theme::surface()))
                            .shadow_lg()
                            .overflow_hidden(),
                        &r,
                    )
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex_none()
                                .px(u(10.))
                                .py(u(8.))
                                .border_b_1()
                                .border_color(rgb(theme::rule()))
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .child(div().flex_1().min_w_0().child(input)),
                        )
                        .when(only_search && query_non_empty, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .px(u(16.))
                                    .py(u(8.))
                                    .border_b_1()
                                    .border_color(rgb(theme::rule()))
                                    .font_family(crate::fonts::sans())
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .child("No local matches — search online below."),
                            )
                        })
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .when(empty, |d| d.child(div().size_full().flex().items_center().justify_center().text_color(rgb(theme::muted())).child("Nothing matches.")))
                                .when(!empty, |d| {
                                    d.child(list(scroll_list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.palette_row(ix, scroll_pad, row_count, cx))).size_full())
                                })
                                .child(crate::scrollbar("palette-scroll", scroll_list)),
                        )
                        .child(footer),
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
        for variant in design::Variant::ALL {
            for (w, h, z) in [(1280., 860., 1.5), (800., 500., 1.5), (1920., 1200., 1.0), (500., 320., 1.5)] {
                let l = palette_layout(w, h, z, variant);
                assert!(l.pad_x * 2. + l.box_w <= w + 0.01, "horizontal overflow ({variant:?}) at {w}x{h}@{z}: {l:?}");
                assert!(l.pad_top + l.rise_px + l.box_max_h + l.pad_bottom <= h + 0.01, "vertical overflow ({variant:?}) at {w}x{h}@{z}: {l:?}");
                assert!(l.page_step >= 1);
                assert!(l.pad_x > 0. && l.pad_bottom > 0.);
            }
        }
        let d_lay = palette_layout(1920., 1200., 1.0, design::Variant::D);
        let c_lay = palette_layout(1920., 1200., 1.0, design::Variant::C);
        assert!(c_lay.box_w < d_lay.box_w, "compact palette strip must be narrower than default");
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
        let (rows, entry_to_row) = palette_rows(["SERIES", "SERIES", "PAGES"], true);
        assert_eq!(
            rows,
            vec![
                PaletteRow::Header("SERIES"),
                PaletteRow::Entry(0),
                PaletteRow::Entry(1),
                PaletteRow::Header("PAGES"),
                PaletteRow::Entry(2),
            ]
        );
        assert_eq!(entry_to_row, vec![1, 2, 4]);
        assert_eq!(scroll_target_for_entry(0, &entry_to_row), 0);
        assert_eq!(scroll_target_for_entry(1, &entry_to_row), 2);
        assert_eq!(scroll_target_for_entry(2, &entry_to_row), 4);

        let (flat, flat_ix) = palette_rows(["SERIES", "SERIES", "PAGES"], false);
        assert_eq!(flat, vec![PaletteRow::Entry(0), PaletteRow::Entry(1), PaletteRow::Entry(2)]);
        assert_eq!(flat_ix, vec![0, 1, 2]);
        assert_eq!(series_subtitle(Some("Ch. 142".into()), "Asura").as_deref(), Some("Ch. 142 · Asura"));
    }

    #[test]
    fn palette_list_height_is_nonzero_and_capped() {
        let row_h = palette_row_h_logical(design::Variant::D);
        let l = palette_layout(1280., 860., 1.5, design::Variant::D);
        assert!(palette_list_height(&[], row_h, l.box_max_h, l.chrome_h, 1.5) > 0.);
        let few = vec![PaletteRow::Header("PAGES"), PaletteRow::Entry(0), PaletteRow::Entry(1)];
        let few_h = palette_list_height(&few, row_h, l.box_max_h, l.chrome_h, 1.5);
        assert!(few_h > 100. && few_h < l.box_max_h);
        let many: Vec<_> = (0..100).map(PaletteRow::Entry).collect();
        let many_h = palette_list_height(&many, row_h, l.box_max_h, l.chrome_h, 1.5);
        assert!(many_h <= l.box_max_h - l.chrome_h + 0.01);

        let narrow = palette_layout(600., 500., 1.5, design::Variant::D);
        assert!(narrow.chrome_h > l.chrome_h, "wrapped footer reserves extra chrome height");
        let tiny = palette_layout(400., 180., 1.5, design::Variant::D);
        let tiny_h = palette_list_height(&many, row_h, tiny.box_max_h, tiny.chrome_h, 1.5);
        assert!(tiny_h + tiny.chrome_h <= tiny.box_max_h + 0.01 || tiny_h == 0.);
        assert!(palette_chrome_h_logical(180., true) > palette_chrome_h_logical(460., true));
    }
}

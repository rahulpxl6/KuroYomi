//! Browse hub directory: installed sources (Last used, Pinned, grouped by language) and Migrate source picker.

use crate::covers::{Covers, Fetch};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::{Registry, SourceInfo};
use crate::store::{Area, Series, Store};
use crate::{theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ListAlignment, ListState, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, Subscription, UniformListScrollHandle, Window, div, img, list,
    prelude::FluentBuilder, rgb, uniform_list,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

pub struct SelectSource {
    pub id: String,
    pub latest: bool,
}

pub struct MigrateSource(pub Vec<Series>);

pub struct OpenSourceSettings(pub String);

struct MigrateGroup {
    id: String,
    name: String,
    missing: bool,
    icon_url: Option<String>,
    lang: String,
    count: usize,
}

struct MigrateEntry {
    url: String,
    title: String,
    ch_total: usize,
    unread: usize,
    progress_note: String,
    thumb_url: Option<String>,
    ov_cov: Option<std::path::PathBuf>,
}

enum SrcItem {
    Header { title: SharedString, count: usize },
    Row { key_prefix: String, sources: Vec<SourceInfo>, pinned_flags: Vec<bool>, nsfw_flags: Vec<u8> },
}

pub struct SourcesView {
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    covers: Covers,
    search: Entity<TextInput>,
    query: String,
    filter_search: Entity<TextInput>,
    filter_query: String,
    list: ListState,
    src_items: Vec<SrcItem>,
    src_key: u64,
    mig_list: ListState,
    mig_rows: Vec<Vec<MigrateGroup>>,
    mig_key: u64,
    mig_entry_scroll: UniformListScrollHandle,
    zoom_seen: f32,
    variant_seen: crate::design::Variant,
    filter_open: bool,
    filter_scroll: ScrollHandle,
    source_cat_input: Entity<TextInput>,
    cat_rename_input: Entity<TextInput>,
    cat_note: String,
    cat_note_is_err: bool,
    confirm_del_cat: Option<(String, std::time::Instant)>,
    confirm_del_task: Option<gpui::Task<()>>,
    active_source_cat: Option<String>,
    manage_cat: Option<String>,
    pub migrate_mode: bool,
    missing_only: bool,
    sort_by_count: bool,
    migrate_source: Option<(String, String)>,
    migrate_selected: BTreeSet<String>,
    migrate_last_idx: Option<usize>,
    migrate_search: Entity<TextInput>,
    migrate_query: String,
    lib_counts: HashMap<String, usize>,
    lib_gen_seen: u64,
    prefs_sig_seen: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SelectSource> for SourcesView {}
impl EventEmitter<MigrateSource> for SourcesView {}
impl EventEmitter<OpenSourceSettings> for SourcesView {}

fn sources_prefs_sig(store: &Store) -> u64 {
    sources_prefs_sig_parts(store.library_gen(), store.prefs_gen(), store.prefs(), store.repos())
}

fn sources_prefs_sig_parts(library_gen: u64, prefs_gen: u64, p: &crate::store::Prefs, repos: &[crate::extensions::Repo]) -> u64 {
    let mut h = DefaultHasher::new();
    library_gen.hash(&mut h);
    prefs_gen.hash(&mut h);
    p.pinned.hash(&mut h);
    p.library_options.source_categories.hash(&mut h);
    p.library_options.recent_sources.hash(&mut h);
    p.incognito.hash(&mut h);
    p.hide_library_browse.hash(&mut h);
    p.source_order.hash(&mut h);
    p.nsfw.all.hash(&mut h);
    p.nsfw.sources.hash(&mut h);
    p.nsfw.mixed.hash(&mut h);
    p.nsfw_sources.hash(&mut h);
    p.mixed_sources.hash(&mut h);
    p.trusted_extensions.hash(&mut h);
    for repo in repos {
        repo.key.hash(&mut h);
    }
    h.finish()
}

type LangGroupKey = (bool, bool, u8, String);
type LangSourceItem = (String, String, String, bool);

impl SourcesView {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Filter sources…", cx));
        let filter_search = cx.new(|cx| TextInput::new("Search languages or sources…", cx));
        let source_cat_input = cx.new(|cx| {
            let mut t = TextInput::new("New source category (e.g. Manhwa)…", cx);
            t.icon = false;
            t
        });
        let cat_rename_input = cx.new(|cx| {
            let mut t = TextInput::new("Rename category…", cx);
            t.icon = false;
            t
        });
        let migrate_search = cx.new(|cx| TextInput::new("Filter series…", cx));
        let subs = vec![
            cx.observe(&search, |this, input, cx| {
                let next = input.read(cx).text.trim().to_lowercase();
                if next != this.query {
                    this.query = next;
                    cx.notify();
                }
            }),
            cx.observe(&filter_search, |this, input, cx| {
                let next = input.read(cx).text.trim().to_lowercase();
                if next != this.filter_query {
                    this.filter_query = next;
                    cx.notify();
                }
            }),
            cx.subscribe(&source_cat_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.add_source_cat(cx);
                }
            }),
            cx.subscribe(&cat_rename_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.rename_source_cat(cx);
                }
            }),
            cx.observe(&migrate_search, |this, input, cx| {
                let next = input.read(cx).text.trim().to_lowercase();
                if next != this.migrate_query {
                    this.migrate_query = next;
                    this.migrate_last_idx = None;
                    cx.notify();
                }
            }),
            cx.observe(&registry, |_, _, cx| cx.notify()),
            cx.observe(&store, |this, store, cx| {
                let (lg, sig, cat_missing) = {
                    let st = store.read(cx);
                    let missing = this
                        .active_source_cat
                        .as_ref()
                        .is_some_and(|c| !st.prefs().library_options.source_categories.contains_key(c));
                    (st.library_gen(), sources_prefs_sig(st), missing)
                };
                let mut changed = false;
                if lg != this.lib_gen_seen {
                    this.lib_gen_seen = lg;
                    let cleared = {
                        let st = store.read(cx);
                        this.lib_counts = Self::compute_lib_counts(st);
                        this.prune_migrate_selection(st)
                    };
                    if cleared {
                        this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                    }
                    changed = true;
                }
                if sig != this.prefs_sig_seen {
                    this.prefs_sig_seen = sig;
                    if cat_missing {
                        this.active_source_cat = None;
                    }
                    let cleared = {
                        let st = store.read(cx);
                        this.prune_migrate_selection(st)
                    };
                    if cleared {
                        this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                    }
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }),
        ];
        let (lib_gen_seen, prefs_sig_seen, lib_counts) = {
            let st = store.read(cx);
            (st.library_gen(), sources_prefs_sig(st), Self::compute_lib_counts(st))
        };
        SourcesView {
            registry,
            store,
            cache,
            covers: Covers::default(),
            search,
            query: String::new(),
            filter_search,
            filter_query: String::new(),
            list: ListState::new(0, ListAlignment::Top, u(600.)),
            src_items: Vec::new(),
            src_key: 0,
            mig_list: ListState::new(0, ListAlignment::Top, u(600.)),
            mig_rows: Vec::new(),
            mig_key: 0,
            mig_entry_scroll: UniformListScrollHandle::new(),
            zoom_seen: crate::zoom(),
            variant_seen: crate::design::resolved().families.extensions,
            filter_open: false,
            filter_scroll: ScrollHandle::default(),
            source_cat_input,
            cat_rename_input,
            cat_note: String::new(),
            cat_note_is_err: false,
            confirm_del_cat: None,
            confirm_del_task: None,
            active_source_cat: None,
            manage_cat: None,
            migrate_mode: false,
            missing_only: false,
            sort_by_count: true,
            migrate_source: None,
            migrate_selected: BTreeSet::new(),
            migrate_last_idx: None,
            migrate_search,
            migrate_query: String::new(),
            lib_counts,
            lib_gen_seen,
            prefs_sig_seen,
            _subs: subs,
        }
    }

    fn prune_migrate_selection(&mut self, store: &Store) -> bool {
        let Some((ref src_id, _)) = self.migrate_source else {
            return false;
        };
        let valid_urls: HashSet<String> = store
            .by_source(src_id)
            .into_iter()
            .filter(|s| s.in_library && store.is_visible(Area::Library, s, false) && !store.hides(Area::Sources, &s.source))
            .map(|s| s.url().to_string())
            .collect();
        if valid_urls.is_empty() {
            self.migrate_source = None;
            self.migrate_selected.clear();
            self.migrate_last_idx = None;
            self.migrate_query.clear();
            return true;
        }
        let before = self.migrate_selected.len();
        self.migrate_selected.retain(|u| valid_urls.contains(u));
        if self.migrate_selected.len() != before || self.migrate_last_idx.is_some_and(|idx| idx >= valid_urls.len()) {
            self.migrate_last_idx = None;
        }
        false
    }

    fn add_source_cat(&mut self, cx: &mut Context<Self>) {
        let raw = self.source_cat_input.read(cx).text.clone();
        let Some((name, truncated)) = crate::store::LibraryOptions::clean_source_cat_name_checked(&raw) else {
            self.cat_note = "Enter a valid category name.".into();
            self.cat_note_is_err = true;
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
        self.cat_rename_input.update(cx, |i, cx| i.set_text(chosen, cx));
        self.source_cat_input.update(cx, |i, cx| i.clear(cx));
        self.confirm_del_cat = None;
        self.confirm_del_task = None;
        self.cat_note_is_err = false;
        self.cat_note = if existed {
            "Category already exists.".into()
        } else if truncated {
            "Name trimmed to 64 characters.".into()
        } else {
            String::new()
        };
        cx.notify();
    }

    fn rename_source_cat(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.manage_cat.clone() else { return };
        let raw = self.cat_rename_input.read(cx).text.clone();
        let Some((next, truncated)) = crate::store::LibraryOptions::clean_source_cat_name_checked(&raw) else {
            self.cat_note = "Enter a valid category name.".into();
            self.cat_note_is_err = true;
            return cx.notify();
        };
        if old == next {
            self.cat_rename_input.update(cx, |i, cx| i.set_text(next, cx));
            self.confirm_del_cat = None;
            self.confirm_del_task = None;
            self.cat_note.clear();
            self.cat_note_is_err = false;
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
            self.cat_note_is_err = true;
            return cx.notify();
        }
        if self.active_source_cat.as_deref() == Some(old.as_str()) {
            self.active_source_cat = Some(next.clone());
        }
        self.cat_rename_input.update(cx, |i, cx| i.set_text(next.clone(), cx));
        self.manage_cat = Some(next);
        self.confirm_del_cat = None;
        self.confirm_del_task = None;
        self.cat_note_is_err = false;
        self.cat_note = if truncated { "Name trimmed to 64 characters.".into() } else { String::new() };
        cx.notify();
    }

    fn clear_cat_drawer_state(&mut self) {
        self.manage_cat = None;
        self.cat_note.clear();
        self.cat_note_is_err = false;
        self.confirm_del_cat = None;
        self.confirm_del_task = None;
    }

    fn compute_lib_counts(store: &Store) -> HashMap<String, usize> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for s in store.all_series() {
            if s.in_library && store.is_visible(Area::Library, s, false) {
                *counts.entry(s.source.clone()).or_default() += 1;
            }
        }
        counts
    }

    pub fn migrate_subtitle(&self, cx: &gpui::App) -> SharedString {
        if let Some((ref src_id, ref src_name)) = self.migrate_source {
            let store = self.store.read(cx);
            let n = store
                .by_source(src_id)
                .into_iter()
                .filter(|s| s.in_library && store.is_visible(Area::Library, s, false) && !store.hides(Area::Sources, &s.source))
                .count();
            format!("Comparing against {src_name} · {n} {}", if n == 1 { "title" } else { "titles" }).into()
        } else {
            "Select a source".into()
        }
    }

    pub fn set_migrate_mode(&mut self, migrate: bool, cx: &mut Context<Self>) {
        if self.migrate_mode != migrate {
            self.migrate_mode = migrate;
            self.filter_open = false;
            self.clear_cat_drawer_state();
            self.migrate_source = None;
            self.migrate_selected.clear();
            self.migrate_last_idx = None;
            self.migrate_query.clear();
            self.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.query.clear();
            self.search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.filter_query.clear();
            self.filter_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.list.reset(self.src_items.len());
            self.mig_list.reset(self.mig_rows.len());
            self.mig_entry_scroll = UniformListScrollHandle::new();
            cx.notify();
        }
    }

    pub(crate) fn has_open_drawer(&self) -> bool {
        self.filter_open
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.filter_open {
            self.filter_open = false;
            self.clear_cat_drawer_state();
            cx.notify();
            return true;
        }
        if self.migrate_mode && self.migrate_source.is_some() {
            self.migrate_source = None;
            self.migrate_selected.clear();
            self.migrate_last_idx = None;
            self.migrate_query.clear();
            self.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.query.clear();
            self.search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.filter_query.clear();
            self.filter_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.mig_entry_scroll = UniformListScrollHandle::new();
            cx.notify();
            return true;
        }
        false
    }

    fn source_icon(&mut self, s: &SourceInfo, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let url = self.registry.read(cx).icon_url(&s.pkg).map(str::to_string);
        let icon = self.covers.get(&self.cache, Some(Fetch::Icon), url.as_deref(), |v: &mut SourcesView| &mut v.covers, cx);
        let initial = s.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        let is_local = s.id == crate::local::SOURCE_ID;
        let r_ic = crate::design::resolved();
        div()
            .flex_none()
            .size(u(size))
            .rounded(u(r_ic.radii.ctrl))
            .overflow_hidden()
            .bg(rgb(theme::bg()))
            .when(r_ic.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(ui::control_border_color(&r_ic))
            })
            .flex()
            .items_center()
            .justify_center()
            .map(|d| {
                if is_local {
                    d.child(gpui::svg().path("icons/icon-folder.svg").size(u(size * 0.55)).text_color(rgb(theme::accent_text())))
                } else if let Some(image) = icon {
                    d.child(img(image).size_full().object_fit(gpui::ObjectFit::Cover))
                } else {
                    d.text_size(u(size * 0.42)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::muted())).child(initial)
                }
            })
            .into_any_element()
    }

    /// `nsfw_flag`: `0` = normal, `1` = `Mixed`, `2` = `18+`.
    fn source_row(&mut self, key: SharedString, s: &SourceInfo, is_pinned: bool, nsfw_flag: u8, lib_count: usize, cx: &mut Context<Self>) -> AnyElement {
        let icon = self.source_icon(s, 36., cx);
        let id = s.id.clone();
        let id_latest = s.id.clone();
        let id_settings = s.id.clone();
        let pkg = s.pkg.clone();
        let is_local = s.id == crate::local::SOURCE_ID;
        let lang = crate::registry::lang_label(&s.lang);
        let subtitle = if lib_count > 0 { format!("{lang} · {lib_count} in library") } else { lang };
        let supports_latest = s.supports_latest;
        let (health, trusted, testing) = {
            let reg = self.registry.read(cx);
            let st = self.store.read(cx);
            let h = if is_local {
                crate::registry::SourceHealth::Unknown
            } else {
                reg.source_health(&s.id, &s.pkg)
            };
            let t = !is_local && reg.pkg_is_testing(&s.pkg, Some(&crate::extensions::site_of(&s.name)));
            (h, crate::registry::is_source_trusted(reg, st, &s.pkg), t)
        };
        let id_test = s.id.clone();
        let health_tip: SharedString = if is_local {
            "Built-in local library".into()
        } else {
            ui::health_tooltip(&health).into()
        };
        let r_row = crate::design::resolved();
        let row_solid = r_row.edge_style == crate::design::EdgeStyle::SolidFill;
        let row_dense = r_row.families.extensions == crate::design::Variant::C;
        let row_hover_border = if r_row.edge_style == crate::design::EdgeStyle::PureWash {
            rgb(theme::line())
        } else {
            theme::rim_strong()
        };
        ui::extension_row_shell(false, &r_row)
            .id(key.clone())
            .overflow_hidden()
            .min_h(u(if row_dense { 44. } else { 62. }))
            .py(u(if row_dense { 5. } else { 8. }))
            .px(u(12.))
            .flex()
            .items_center()
            .gap(u(12.))
            .cursor_pointer()
            .hover(move |st| {
                let st = st.bg(rgb(theme::hover()));
                if !row_solid && !row_dense {
                    st.border_color(row_hover_border)
                } else {
                    st
                }
            })
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child({
                        let src_name_tip: SharedString = s.name.clone().into();
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .min_w_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{key}-dot")))
                                    .flex_none()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(health_tip.clone())).into())
                                    .child(ui::health_dot_state(&health)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{key}-name")))
                                    .min_w_0()
                                    .truncate()
                                    .text_size(u(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::text()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(src_name_tip.clone())).into())
                                    .child(s.name.clone()),
                            )
                            .when(!trusted && !is_local, |d| d.child(ui::status_pill("Untrusted", ui::StatusTone::Warn)))
                            .when(!is_local, |d| {
                                let hp = match &health {
                                    crate::registry::SourceHealth::Ok { ms } => Some((format!("OK {ms}ms"), ui::StatusTone::Ok)),
                                    crate::registry::SourceHealth::Warn { .. } => Some(("Warn".into(), ui::StatusTone::Warn)),
                                    crate::registry::SourceHealth::Fail { .. } => Some(("Fail".into(), ui::StatusTone::Danger)),
                                    crate::registry::SourceHealth::Unknown => None,
                                };
                                d.children(hp.map(|(lbl, tone)| div().flex_none().child(ui::status_pill(lbl, tone))))
                            })
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .text_size(u(12.))
                            .text_color(rgb(theme::faint()))
                            .child(div().min_w_0().truncate().child(subtitle))
                            .when(nsfw_flag == 2, |d| d.child(ui::status_pill("18+", ui::StatusTone::Danger)))
                            .when(nsfw_flag == 1, |d| d.child(ui::status_pill("Mixed", ui::StatusTone::Warn))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .when(supports_latest, |d| {
                        d.child(
                            ui::action_button_compact(SharedString::from(format!("{key}-latest")), "Latest", ui::ButtonTone::Secondary)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(SelectSource { id: id_latest.clone(), latest: true });
                                })),
                        )
                    })
                    .when(!is_local, |d| {
                        d.child(
                            if testing {
                                ui::action_button_compact(SharedString::from(format!("{key}-test")), "Testing…", ui::ButtonTone::Secondary)
                                    .opacity(0.6)
                                    .on_click(|_, _, cx| cx.stop_propagation())
                            } else {
                                ui::action_button_compact(SharedString::from(format!("{key}-test")), "Test", ui::ButtonTone::Secondary)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Test source filters, popular, latest, and pages".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.registry.update(cx, |r, cx| r.test_source(id_test.clone(), cx));
                                    }))
                            },
                        )
                    })
                    .when(!is_local, |d| {
                        d.child(
                            ui::action_button_compact(SharedString::from(format!("{key}-settings")), "Settings", ui::ButtonTone::Secondary)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(OpenSourceSettings(id_settings.clone()));
                                })),
                        )
                    })
                    .when(!is_local, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("{key}-pin")))
                                .size(u(ui::BTN_H))
                                .rounded(u(ui::button_radius(&r_row, ui::BTN_H)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|st| st.bg(rgb(theme::hover())))
                                .child(gpui::svg().path("icons/pin.svg").size(u(14.)).text_color(rgb(if is_pinned { theme::accent_text() } else { theme::faint() })))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(if is_pinned { "Unpin source" } else { "Pin source" }.into())).into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.store.update(cx, |st, cx| st.edit_prefs(cx, |p| p.toggle_pin(&pkg)));
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(SelectSource { id: id.clone(), latest: false });
            }))
            .into_any_element()
    }

    fn section_header(title: impl Into<SharedString>, count: usize) -> gpui::Div {
        div()
            .pt(u(20.))
            .pb(u(8.))
            .px(u(12.))
            .child(ui::section_label(title, Some(count)))
    }

    fn filter_drawer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.filter_open {
            return None;
        }
        let fq = self.filter_query.clone();
        let (mut ordered_langs, nsfw_hidden, nsfw_all) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let mut by_lang: BTreeMap<LangGroupKey, (String, Vec<LangSourceItem>)> = BTreeMap::new();
            let mut langs_cache: HashMap<String, Vec<String>> = HashMap::new();
            for s in &reg.sources {
                if store.hides(Area::Sources, &s.id) {
                    continue;
                }
                let lbl = crate::registry::lang_label(&s.lang);
                let lbl_low = lbl.to_lowercase();
                if !fq.is_empty() && !s.name.to_lowercase().contains(&fq) && !lbl_low.contains(&fq) && !s.lang.to_lowercase().contains(&fq) {
                    continue;
                }
                let enabled = store
                    .languages(&s.pkg)
                    .map(|l| l.iter().any(|x| x == &s.lang))
                    .unwrap_or_else(|| {
                        let avail = langs_cache.entry(s.pkg.clone()).or_insert_with(|| reg.languages(&s.pkg));
                        if avail.iter().any(|x| x.eq_ignore_ascii_case("en")) { s.lang.eq_ignore_ascii_case("en") } else { true }
                    });
                by_lang
                    .entry(crate::registry::lang_sort_key(&s.lang))
                    .or_insert_with(|| (lbl, Vec::new()))
                    .1
                    .push((s.pkg.clone(), s.name.clone(), s.lang.clone(), enabled));
            }
            for (_, list) in by_lang.values_mut() {
                list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.1, &b.1));
            }
            let groups: Vec<(String, Vec<LangSourceItem>)> = by_lang.into_values().collect();
            let p = store.prefs();
            (groups, p.nsfw.get(Area::Sources), p.nsfw.all)
        };
        let drawer = ui::drawer_shell("sources-filter-drawer", 400.)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(u(24.))
                    .pt(u(24.))
                    .pb(u(12.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(ui::modal_header(
                        "Manage sources",
                        "sf-close",
                        cx.listener(|this, _, _, cx| {
                            this.filter_open = false;
                            this.clear_cat_drawer_state();
                            cx.notify();
                        }),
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
                            .id("sf-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                            .track_scroll(&self.filter_scroll)
                            .pr(u(crate::ui::dynamic_scroll_gutter(f32::from(self.filter_scroll.max_offset().y))))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(u(20.))
                                    .py(u(10.))
                                    .border_b_1()
                                    .border_color(rgb(theme::rule()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(10.))
                                    .child(self.filter_search.clone())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(u(4.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(u(8.))
                                                    .child(div().min_w_0().text_size(u(13.)).text_color(rgb(theme::body())).child("Hide 18+ sources"))
                                                    .child(if nsfw_all {
                                                        ui::status_pill("On (Settings)", ui::StatusTone::Neutral).into_any_element()
                                                    } else {
                                                        ui::toggle_switch("sf-nsfw", nsfw_hidden, None)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.store.update(cx, |s, cx| {
                                                                    s.edit_prefs(cx, |p| {
                                                                        p.nsfw.sources = !p.nsfw.sources;
                                                                    });
                                                                });
                                                                cx.notify();
                                                            }))
                                                            .into_any_element()
                                                    }),
                                            )
                                            .when(nsfw_all, |d| {
                                                d.child(
                                                    div()
                                                        .text_size(u(11.5))
                                                        .text_color(rgb(theme::faint()))
                                                        .child("Controlled by Hide all NSFW in Settings > Browse."),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(u(8.))
                                            .child(div().min_w_0().text_size(u(13.)).text_color(rgb(theme::body())).child("Hide in-library entries in Browse"))
                                            .child(ui::toggle_switch("sf-hide-lib", self.store.read(cx).prefs().hide_library_browse, None).on_click(cx.listener(|this, _, _, cx| {
                                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_library_browse = !p.hide_library_browse));
                                                cx.notify();
                                            }))),
                                    )
                                    .child({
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
                                        let (all_srcs, known_ids, reg_ready): (Vec<(String, String)>, HashSet<String>, bool) = {
                                            let reg = self.registry.read(cx);
                                            let b = reg.browsable(self.store.read(cx)).into_iter().map(|s| (s.id, s.name)).collect();
                                            let mut k: HashSet<String> = reg.sources.iter().map(|s| s.id.clone()).collect();
                                            k.insert(crate::local::SOURCE_ID.to_string());
                                            (b, k, reg.ready)
                                        };
                                        let assigned: Vec<String> = managing
                                            .as_ref()
                                            .and_then(|m| self.store.read(cx).prefs().library_options.source_categories.get(m).cloned())
                                            .unwrap_or_default();
                                        let orphans: Vec<String> = if reg_ready {
                                            let mut list: Vec<String> = assigned.iter().filter(|id| !known_ids.contains(*id)).cloned().collect();
                                            list.sort();
                                            list.dedup();
                                            list
                                        } else {
                                            Vec::new()
                                        };
                                        div()
                                            .pt(u(6.))
                                            .border_t_1()
                                            .border_color(rgb(theme::rule()))
                                            .flex()
                                            .flex_col()
                                            .gap(u(8.))
                                            .child(ui::section_label("SOURCE CATEGORIES", Some(cat_names.len())))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(u(6.))
                                                    .child(div().flex_1().min_w_0().child(self.source_cat_input.clone()))
                                                    .child(ui::action_button_compact("sf-cat-add", "Add", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                                        this.add_source_cat(cx);
                                                    }))),
                                            )
                                            .when(!self.cat_note.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .text_size(u(11.5))
                                                        .text_color(rgb(if self.cat_note_is_err { theme::danger_text() } else { theme::muted() }))
                                                        .child(self.cat_note.clone()),
                                                )
                                            })
                                            .when(!cat_names.is_empty(), |d| {
                                                d.child(
                                                    div().flex().flex_wrap().gap(u(4.)).children(cat_names.iter().map(|cname| {
                                                        let on = managing.as_deref() == Some(cname.as_str());
                                                        let cname_c = cname.clone();
                                                        ui::filter_chip_compact(SharedString::from(format!("sf-cat-pick-{cname}")), cname.clone(), on).on_click(cx.listener(move |this, _, _, cx| {
                                                            if on {
                                                                this.manage_cat = None;
                                                            } else {
                                                                this.manage_cat = Some(cname_c.clone());
                                                                this.cat_rename_input.update(cx, |i, cx| i.set_text(cname_c.clone(), cx));
                                                            }
                                                            this.confirm_del_cat = None;
                                                            this.confirm_del_task = None;
                                                            this.cat_note.clear();
                                                            cx.notify();
                                                        }))
                                                    })),
                                                )
                                            })
                                            .when_some(managing, |d, mname| {
                                                let armed = self.confirm_del_cat.as_ref().is_some_and(|(k, t)| k == &mname && t.elapsed() < ui::CONFIRM_FOR);
                                                let cat_to_delete = mname.clone();
                                                let assign_label = format!("Assign sources to \"{mname}\"");
                                                let assign_tip: SharedString = assign_label.clone().into();
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(u(6.))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .items_center()
                                                                .gap(u(6.))
                                                                .child(div().flex_1().min_w(u(120.)).child(self.cat_rename_input.clone()))
                                                                .child(ui::action_button_compact("sf-cat-rename", "Rename", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                                                    this.rename_source_cat(cx);
                                                                })))
                                                                .child(
                                                                    ui::confirm_button_compact("sf-cat-del", "Delete", "Confirm?", armed)
                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                            let is_armed = this.confirm_del_cat.as_ref().is_some_and(|(k, t)| k == &cat_to_delete && t.elapsed() < ui::CONFIRM_FOR);
                                                                            if !is_armed {
                                                                                let stamp = std::time::Instant::now();
                                                                                let key = cat_to_delete.clone();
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
                                                                            this.store.update(cx, |s, cx| {
                                                                                s.edit_prefs(cx, |p| {
                                                                                    p.library_options.source_categories.remove(&cat_to_delete);
                                                                                });
                                                                            });
                                                                            if this.active_source_cat.as_deref() == Some(cat_to_delete.as_str()) {
                                                                                this.active_source_cat = None;
                                                                            }
                                                                            this.clear_cat_drawer_state();
                                                                            cx.notify();
                                                                        })),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("sf-assign-lbl")
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(u(11.5))
                                                                .text_color(rgb(theme::muted()))
                                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(assign_tip.clone())).into())
                                                                .child(assign_label),
                                                        )
                                                        .child(
                                                            div().flex().flex_wrap().gap(u(4.)).children(all_srcs.into_iter().map(|(src_id, sname)| {
                                                                let has = assigned.contains(&src_id);
                                                                let cat_key = mname.clone();
                                                                ui::filter_chip_compact(SharedString::from(format!("sf-cat-src-{src_id}")), sname, has).on_click(cx.listener(move |this, _, _, cx| {
                                                                    let cat_key = cat_key.clone();
                                                                    let src_id = src_id.clone();
                                                                    this.store.update(cx, |s, cx| {
                                                                        s.edit_prefs(cx, |p| {
                                                                            let entry = p.library_options.source_categories.entry(cat_key).or_default();
                                                                            if entry.iter().any(|x| x == &src_id) {
                                                                                entry.retain(|x| x != &src_id);
                                                                            } else {
                                                                                entry.push(src_id);
                                                                                entry.sort();
                                                                                entry.dedup();
                                                                            }
                                                                        });
                                                                    });
                                                                    cx.notify();
                                                                }))
                                                            })),
                                                        )
                                                        .when(!orphans.is_empty(), |d| {
                                                            let cat_clean = mname.clone();
                                                            d.child(
                                                                div()
                                                                    .flex()
                                                                    .flex_wrap()
                                                                    .items_center()
                                                                    .gap(u(6.))
                                                                    .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(format!("{} unavailable source ID(s) in this category", orphans.len())))
                                                                    .child(
                                                                        ui::action_button_compact("sf-cat-prune", "Remove unavailable", ui::ButtonTone::Secondary)
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let cat_clean = cat_clean.clone();
                                                                                let orphans = orphans.clone();
                                                                                this.store.update(cx, |s, cx| {
                                                                                    s.edit_prefs(cx, |p| {
                                                                                        if let Some(entry) = p.library_options.source_categories.get_mut(&cat_clean) {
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
                                            })
                                    }),
                            )
                            .child(
                                div()
                                    .pl(u(12.))
                                    .pr(u(16.))
                                    .py(u(8.))
                                    .when(ordered_langs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(u(8.))
                                                .py(u(18.))
                                                .text_size(u(12.5))
                                                .text_color(rgb(theme::faint()))
                                                .child(if fq.is_empty() { "No sources available." } else { "No sources match this filter." }),
                                        )
                                    })
                                    .children(ordered_langs.drain(..).map(|(label, items)| {
                        let all_on = items.iter().all(|(_, _, _, on)| *on);
                        let count = items.len();
                        let pkgs_lg: Vec<(String, String)> = items.iter().map(|(pkg, _, lg, _)| (pkg.clone(), lg.clone())).collect();
                        let master_id = SharedString::from(format!("sf-all-{label}"));
                        div()
                            .pb(u(12.))
                            .child(
                                div()
                                    .px(u(8.))
                                    .py(u(6.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(ui::section_label(label, Some(count)))
                                    .child(
                                        ui::action_button_compact(master_id, if all_on { "Disable all" } else { "Enable all" }, ui::ButtonTone::Secondary)
                                            .h(u(ui::COMPACT_H))
                                            .px(u(8.))
                                            .text_size(u(11.))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let targets = pkgs_lg.clone();
                                                let enable = !all_on;
                                                let avail_map: HashMap<String, Vec<String>> = {
                                                    let reg = this.registry.read(cx);
                                                    targets.iter().map(|(pkg, _)| (pkg.clone(), reg.languages(pkg))).collect()
                                                };
                                                this.store.update(cx, |s, cx| {
                                                    for (pkg, lg) in &targets {
                                                        let avail = avail_map.get(pkg).cloned().unwrap_or_default();
                                                        let mut cur = s
                                                            .languages(pkg)
                                                            .cloned()
                                                            .unwrap_or_else(|| if avail.iter().any(|l| l == "en") { vec!["en".into()] } else { avail });
                                                        if enable {
                                                            if !cur.contains(lg) {
                                                                cur.push(lg.clone());
                                                            }
                                                        } else {
                                                            cur.retain(|x| x != lg);
                                                        }
                                                        s.set_languages(pkg, cur, cx);
                                                    }
                                                });
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .children(items.into_iter().map(|(pkg, name, lg, enabled)| {
                                div()
                                    .id(SharedString::from(format!("sf-{lg}-{pkg}")))
                                    .px(u(10.))
                                    .py(u(7.))
                                    .rounded(u(crate::design::resolved().radii.btn))
                                    .flex()
                                    .items_center()
                                    .gap(u(10.))
                                    .cursor_pointer()
                                    .hover(|st| st.bg(rgb(theme::hover())))
                                    .child(ui::checkbox(enabled, ui::ControlState::Normal))
                                    .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).text_color(rgb(theme::text())).child(name))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let avail = this.registry.read(cx).languages(&pkg);
                                        this.store.update(cx, |s, cx| {
                                            let mut cur = s
                                                .languages(&pkg)
                                                .cloned()
                                                .unwrap_or_else(|| if avail.iter().any(|l| l == "en") { vec!["en".into()] } else { avail });
                                            if enabled {
                                                cur.retain(|x| x != &lg);
                                            } else if !cur.contains(&lg) {
                                                cur.push(lg.clone());
                                            }
                                            s.set_languages(&pkg, cur, cx);
                                        });
                                        cx.notify();
                                    }))
                            }))
                    })),
                    ),
                    )
                    .child(crate::scrollbar("sources-filter", self.filter_scroll.clone())),
            );
        Some(
            div()
                .id("sf-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg(theme::scrim(0x66))
                .flex()
                .justify_end()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.filter_open = false;
                    this.clear_cat_drawer_state();
                    cx.notify();
                }))
                .child(drawer.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .into_any_element(),
        )
    }

    fn render_migrate_entries(&mut self, src_id: String, src_name: String, src_cols: usize, cx: &mut Context<Self>) -> AnyElement {
        let entries: Arc<[MigrateEntry]> = {
            let store = self.store.read(cx);
            let q = &self.migrate_query;
            let mut list: Vec<MigrateEntry> = store
                .by_source(&src_id)
                .into_iter()
                .filter(|s| s.in_library && store.is_visible(Area::Library, s, false) && !store.hides(Area::Sources, &s.source))
                .filter(|s| {
                    let disp = store.display_title(&s.source, s.url(), s.title());
                    q.is_empty() || disp.to_lowercase().contains(q) || s.title().to_lowercase().contains(q)
                })
                .map(|s| MigrateEntry {
                    url: s.url().to_string(),
                    title: store.display_title(&s.source, s.url(), s.title()).to_string(),
                    ch_total: s.chapters.len(),
                    unread: s.stats().unread,
                    progress_note: s
                        .progress
                        .as_ref()
                        .map(|p| format!("Last: {} (p.{}/{})", p.chapter_name, p.page + 1, p.pages.max(1)))
                        .unwrap_or_else(|| "Not started".into()),
                    thumb_url: s.manga["thumbnailUrl"].as_str().map(str::to_string),
                    ov_cov: store.override_cover(&s.source, s.url()),
                })
                .collect();
            list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.title, &b.title));
            list.into()
        };
        let total = entries.len();
        if total == 0 && self.migrate_query.is_empty() {
            return self.render_migrate_sources(src_cols, cx);
        }
        let visible_urls: Arc<[String]> = entries.iter().map(|e| e.url.clone()).collect::<Vec<_>>().into();
        let all_selected = !visible_urls.is_empty() && visible_urls.iter().all(|u| self.migrate_selected.contains(u));
        let sel_count = self.migrate_selected.len();
        let vis_for_all = visible_urls.clone();
        let vis_for_inv = visible_urls.clone();
        let vis_for_badge = visible_urls.clone();
        let entries_for_list = entries.clone();
        let src_id_list = src_id.clone();
        let src_id_run = src_id;
        let can_migrate = sel_count > 0;
        let entry_list = uniform_list(
            "mig-entry-scroll",
            total,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .map(|idx| {
                        let e = &entries_for_list[idx];
                        let checked = this.migrate_selected.contains(&e.url);
                        let meta = format!("{} ch · {} unread · {}", e.ch_total, e.unread, e.progress_note);
                        let visible_for_click = visible_urls.clone();
                        let row_url = e.url.clone();
                        let thumb = if let Some(path) = e.ov_cov.clone() {
                            let key = format!("ovcover:{}:{}", this.store.read(cx).overrides_gen(), path.display());
                            this.covers.get(&this.cache, Some(Fetch::File(path)), Some(&key), |v: &mut SourcesView| &mut v.covers, cx)
                        } else {
                            this.covers.get(
                                &this.cache,
                                this.registry.read(cx).source(&src_id_list).map(Fetch::Cover),
                                e.thumb_url.as_deref(),
                                |v: &mut SourcesView| &mut v.covers,
                                cx,
                            )
                        };
                        let initial = e.title.chars().next().unwrap_or('?').to_uppercase().to_string();
                        let r_d = crate::design::resolved();
                        let title_tip: SharedString = e.title.clone().into();
                        let meta_tip: SharedString = meta.clone().into();
                        div()
                            .h(u(72.))
                            .px(u(ui::PAGE_PAD))
                            .pb(u(8.))
                            .child(
                                ui::apply_surface_rim(
                                    div()
                                        .id(SharedString::from(format!("mig-entry-{row_url}")))
                                        .h(u(64.))
                                        .px(u(12.))
                                        .rounded(u(r_d.radii.card))
                                        .bg(if checked { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) }),
                                    &r_d,
                                    r_d.radii.card,
                                )
                                .when(checked && r_d.allows_colored_outer_ring, |d| {
                                    d.border_1().border_color(theme::with_alpha(
                                        theme::accent(),
                                        (r_d.max_accent_border_alpha * 255.).round() as u8,
                                    ))
                                })
                                .flex()
                                .items_center()
                                .gap(u(12.))
                                .cursor_pointer()
                                .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                    d.hover(|st| st.bg(rgb(theme::hover())).border_color(theme::rim_strong()))
                                })
                                .when(r_d.edge_style == crate::design::EdgeStyle::SolidFill, |d| {
                                    d.hover(|st| st.bg(rgb(theme::hover())))
                                })
                                .child(ui::checkbox(checked, ui::ControlState::Normal))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(u(34.))
                                        .h(u(46.))
                                        .rounded(u(r_d.radii.badge))
                                        .overflow_hidden()
                                        .bg(rgb(theme::bg()))
                                        .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(ui::control_border_color(&r_d))
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .map(|d| match thumb {
                                            Some(image) => d.child(img(image).size_full().object_fit(gpui::ObjectFit::Cover)),
                                            None => d.text_size(u(12.)).text_color(rgb(theme::muted())).child(initial),
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(u(2.))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("mig-entry-title-{row_url}")))
                                                .text_size(u(13.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(theme::text()))
                                                .truncate()
                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
                                                .child(e.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("mig-entry-meta-{row_url}")))
                                                .font_family(crate::fonts::mono())
                                                .text_size(u(11.))
                                                .text_color(rgb(theme::muted()))
                                                .truncate()
                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone())).into())
                                                .child(meta),
                                        ),
                                )
                                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                    let shift = ev.modifiers().shift;
                                    if shift && let Some(anchor) = this.migrate_last_idx {
                                        let (lo, hi) = (anchor.min(idx), anchor.max(idx));
                                        for u_str in visible_for_click.iter().take(hi + 1).skip(lo) {
                                            this.migrate_selected.insert(u_str.clone());
                                        }
                                        this.migrate_last_idx = Some(idx);
                                        cx.notify();
                                        return;
                                    }
                                    if !this.migrate_selected.remove(&row_url) {
                                        this.migrate_selected.insert(row_url.clone());
                                    }
                                    this.migrate_last_idx = Some(idx);
                                    cx.notify();
                                })),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.mig_entry_scroll)
        .flex_1()
        .min_h_0();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(ui::PAGE_PAD))
                    .pt(u(14.))
                    .pb(u(8.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        ui::action_button("mig-back", "", ui::ButtonTone::Secondary)
                            .gap(u(5.))
                            .child(gpui::svg().path("icons/chevron.svg").size(u(12.)).text_color(rgb(theme::body())).with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))))
                            .child("Sources")
                            .on_click(cx.listener(|this, _, _, cx| {
                        this.migrate_source = None;
                        this.migrate_selected.clear();
                        this.migrate_last_idx = None;
                        this.migrate_query.clear();
                        this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                        this.mig_entry_scroll = UniformListScrollHandle::new();
                        cx.notify();
                    })))
                    .child({
                        let tip: SharedString = src_name.clone().into();
                        div()
                            .id("mig-src-title")
                            .min_w_0()
                            .truncate()
                            .text_size(u(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                            .child(src_name)
                    })
                    .child(div().font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::muted())).child(format!("{total} series")))
                    .when(sel_count > 0, |d| {
                        let vis_sel = vis_for_badge.iter().filter(|u| self.migrate_selected.contains(*u)).count();
                        let hidden_sel = sel_count.saturating_sub(vis_sel);
                        let lbl = if hidden_sel > 0 {
                            format!("{sel_count} selected ({hidden_sel} hidden)")
                        } else {
                            format!("{sel_count} selected")
                        };
                        d.child(ui::badge_count(lbl, true))
                    })
                    .child(div().ml_auto().flex().flex_wrap().items_center().gap(u(8.))
                        .child(div().w(u(220.)).max_w_full().child(self.migrate_search.clone()))
                        .child(ui::action_button("mig-sel-all", if all_selected { "Select none" } else { "Select all" }, ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            if all_selected {
                                for u_str in vis_for_all.iter() {
                                    this.migrate_selected.remove(u_str);
                                }
                            } else {
                                for u_str in vis_for_all.iter() {
                                    this.migrate_selected.insert(u_str.clone());
                                }
                            }
                            this.migrate_last_idx = None;
                            cx.notify();
                        })))
                        .child(ui::action_button("mig-sel-inv", "Invert", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            for u_str in vis_for_inv.iter() {
                                if !this.migrate_selected.remove(u_str) {
                                    this.migrate_selected.insert(u_str.clone());
                                }
                            }
                            this.migrate_last_idx = None;
                            cx.notify();
                        })))
                        .child(
                            ui::action_button(
                                "mig-run-sel",
                                if sel_count > 0 { format!("Migrate ({sel_count})") } else { "Migrate".into() },
                                ui::ButtonTone::Primary,
                            )
                            .when(!can_migrate, |d| d.opacity(0.45))
                            .when(can_migrate, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    let to_migrate: Vec<Series> = {
                                        let store = this.store.read(cx);
                                        this.migrate_selected
                                            .iter()
                                            .filter_map(|url| store.get(&src_id_run, url))
                                            .filter(|s| s.in_library && store.is_visible(Area::Library, s, false) && !store.hides(Area::Sources, &s.source))
                                            .cloned()
                                            .collect()
                                    };
                                    if !to_migrate.is_empty() {
                                        cx.emit(MigrateSource(to_migrate));
                                    }
                                }))
                            }),
                        )),
            )
            .child(
                div()
                    .px(u(ui::PAGE_PAD))
                    .pb(u(10.))
                    .text_size(u(12.))
                    .text_color(rgb(theme::faint()))
                    .child("Click to toggle · Shift+click to select a range · Esc returns to sources"),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(total == 0, |d| {
                        let clear_btn = ui::action_button("mig-entries-clear", "Clear filter", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                            this.migrate_query.clear();
                            this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                            cx.notify();
                        }));
                        d.child(ui::empty_state(
                            "icons/icon-folder.svg",
                            "No matching series",
                            "Try clearing your series filter.",
                            Some(clear_btn.into_any_element()),
                        ))
                    })
                    .when(total > 0, |d| {
                        d.child(entry_list)
                            .child(crate::scrollbar("sources-scroll-list", self.mig_entry_scroll.clone()))
                    }),
            )
            .into_any_element()
    }

    fn render_migrate_sources(&mut self, src_cols: usize, cx: &mut Context<Self>) -> AnyElement {
        let mut by_source: HashMap<String, (String, usize)> = HashMap::new();
        {
            let store = self.store.read(cx);
            for s in store.all_series() {
                if s.in_library && store.is_visible(Area::Library, s, false) && !store.hides(Area::Sources, &s.source) {
                    let e = by_source.entry(s.source.clone()).or_insert_with(|| (s.source_name.clone(), 0));
                    e.1 += 1;
                }
            }
        }
        let q = self.query.clone();
        let mut groups: Vec<MigrateGroup> = {
            let reg = self.registry.read(cx);
            by_source
                .into_iter()
                .filter_map(|(id, (name, count))| {
                    let missing = !reg.source_or_saved(&id, &name).installed;
                    if self.missing_only && !missing {
                        return None;
                    }
                    let info = reg.sources.iter().find(|s| s.id == id);
                    let raw_lang = if id == crate::local::SOURCE_ID {
                        "local"
                    } else {
                        info.map(|s| s.lang.as_str()).unwrap_or("")
                    };
                    let lang = if id == crate::local::SOURCE_ID {
                        "Local".into()
                    } else {
                        info.map(|s| crate::registry::lang_label(&s.lang))
                            .unwrap_or_else(|| if missing { "Uninstalled".into() } else { String::new() })
                    };
                    if !q.is_empty()
                        && !name.to_lowercase().contains(&q)
                        && !lang.to_lowercase().contains(&q)
                        && !raw_lang.to_lowercase().contains(&q)
                    {
                        return None;
                    }
                    let icon_url = info.and_then(|s| reg.icon_url(&s.pkg)).map(str::to_string);
                    Some(MigrateGroup { id, name, missing, icon_url, lang, count })
                })
                .collect()
        };
        groups.sort_by(|a, b| {
            let ca = if self.sort_by_count { a.count } else { 0 };
            let cb = if self.sort_by_count { b.count } else { 0 };
            (!a.missing)
                .cmp(&(!b.missing))
                .then_with(|| cb.cmp(&ca))
                .then_with(|| crate::chapter_num::natural_cmp(&a.name, &b.name))
        });
        let mut mig_rows: Vec<Vec<MigrateGroup>> = Vec::with_capacity(groups.len().div_ceil(src_cols.max(1)));
        let mut iter = groups.into_iter();
        loop {
            let chunk: Vec<MigrateGroup> = iter.by_ref().take(src_cols.max(1)).collect();
            if chunk.is_empty() {
                break;
            }
            mig_rows.push(chunk);
        }
        let cur_variant = crate::design::resolved().families.extensions;
        let mut kh = DefaultHasher::new();
        src_cols.hash(&mut kh);
        cur_variant.hash(&mut kh);
        mig_rows.len().hash(&mut kh);
        for row in &mig_rows {
            for g in row {
                g.id.hash(&mut kh);
            }
        }
        let next_key = kh.finish();
        if next_key != self.mig_key {
            self.mig_key = next_key;
            self.mig_list.reset(mig_rows.len());
        }
        self.mig_rows = mig_rows;
        let is_empty = self.mig_rows.is_empty();
        let row_count = self.mig_rows.len();
        let list_el = list(
            self.mig_list.clone(),
            cx.processor(move |this, ri: usize, _, cx| {
                let mut row = div().w_full().px(u(ui::PAGE_PAD)).pb(u(8.)).flex().gap(u(8.));
                let taken = this.mig_rows.get(ri).map(Vec::len).unwrap_or(0);
                for ci in 0..taken {
                    let (id, name, missing, icon_url, lang, count) = {
                        let g = &this.mig_rows[ri][ci];
                        (g.id.clone(), g.name.clone(), g.missing, g.icon_url.clone(), g.lang.clone(), g.count)
                    };
                    let icon = this.covers.get(&this.cache, Some(Fetch::Icon), icon_url.as_deref(), |v: &mut SourcesView| &mut v.covers, cx);
                    let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                    let src_name = name.clone();
                    let r_ms = crate::design::resolved();
                    let ms_solid = r_ms.edge_style == crate::design::EdgeStyle::SolidFill;
                    let ms_dense = r_ms.families.extensions == crate::design::Variant::C;
                    let ms_hover_border = if r_ms.edge_style == crate::design::EdgeStyle::PureWash {
                        rgb(theme::line())
                    } else {
                        theme::rim_strong()
                    };
                    let card = ui::extension_row_shell(false, &r_ms)
                        .id(SharedString::from(format!("mig-src-{id}")))
                        .min_h(u(if ms_dense { 44. } else { 62. }))
                        .py(u(if ms_dense { 5. } else { 8. }))
                        .px(u(12.))
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .cursor_pointer()
                        .hover(move |st| {
                            let st = st.bg(rgb(theme::hover()));
                            if !ms_solid && !ms_dense {
                                st.border_color(ms_hover_border)
                            } else {
                                st
                            }
                        })
                        .child(
                            div()
                                .flex_none()
                                .size(u(36.))
                                .rounded(u(r_ms.radii.ctrl))
                                .overflow_hidden()
                                .bg(rgb(theme::bg()))
                                .when(r_ms.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(if missing && r_ms.allows_colored_outer_ring {
                                        theme::with_alpha(theme::accent(), (r_ms.max_accent_border_alpha * 255.).round() as u8)
                                    } else if missing {
                                        theme::rim_strong()
                                    } else {
                                        ui::control_border_color(&r_ms)
                                    })
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .map(|d| {
                                    if id == crate::local::SOURCE_ID {
                                        d.child(gpui::svg().path("icons/icon-folder.svg").size(u(20.)).text_color(rgb(theme::accent_text())))
                                    } else {
                                        match icon {
                                            Some(image) => d.child(img(image).size_full().object_fit(gpui::ObjectFit::Cover)),
                                            None if missing => d.child(gpui::svg().path("icons/warning.svg").size(u(16.)).text_color(rgb(theme::warning()))),
                                            None => d.text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::muted())).child(initial),
                                        }
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .child({
                                    let tip: SharedString = name.clone().into();
                                    div()
                                        .id(SharedString::from(format!("mig-src-name-{id}")))
                                        .text_size(u(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                        .child(name)
                                })
                                .child(div().min_w_0().truncate().text_size(u(12.)).text_color(rgb(if missing { theme::accent_text() } else { theme::faint() })).child(lang)),
                        )
                        .child(ui::badge_count(count.to_string(), missing))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.migrate_source = Some((id.clone(), src_name.clone()));
                            this.migrate_selected.clear();
                            this.migrate_last_idx = None;
                            this.migrate_query.clear();
                            this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                            this.mig_entry_scroll = UniformListScrollHandle::new();
                            cx.notify();
                        }));
                    row = row.child(div().flex_1().min_w_0().child(card));
                }
                for _ in taken..src_cols {
                    row = row.child(div().flex_1().min_w_0());
                }
                row.into_any_element()
            }),
        )
        .flex_1()
        .min_h_0();
        let _ = row_count;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(ui::PAGE_PAD))
                    .pt(u(14.))
                    .pb(u(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(div().flex_1().min_w(u(160.)).max_w_full().child(self.search.clone()))
                    .child(ui::filter_chip("mig-missing", "Missing only", self.missing_only).on_click(cx.listener(|this, _, _, cx| {
                        this.missing_only = !this.missing_only;
                        cx.notify();
                    })))
                    .child(ui::action_button("mig-sort", if self.sort_by_count { "Sort: Count" } else { "Sort: A–Z" }, ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.sort_by_count = !this.sort_by_count;
                        cx.notify();
                    }))),
            )
            .child(
                div()
                    .px(u(ui::PAGE_PAD))
                    .pb(u(8.))
                    .text_size(u(12.))
                    .text_color(rgb(theme::faint()))
                    .child("Select a source to pick specific entries to migrate (multi-select & Shift+click range)."),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(is_empty, |d| {
                        let cta = if self.missing_only {
                            ui::action_button("mig-src-show-all", "Show all sources", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                this.missing_only = false;
                                cx.notify();
                            }))
                        } else if !self.query.is_empty() {
                            ui::action_button("mig-src-clear", "Clear search", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                this.search.update(cx, |t, cx| t.clear(cx));
                                cx.notify();
                            }))
                        } else {
                            ui::action_button("mig-src-browse", "Browse", ui::ButtonTone::Primary).on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::ShowBrowse), cx);
                            })
                        };
                        d.child(ui::empty_state(
                            "icons/icon-folder.svg",
                            if self.missing_only {
                                "No missing sources"
                            } else if self.query.is_empty() {
                                "No library sources yet"
                            } else {
                                "No matching sources"
                            },
                            if self.missing_only {
                                "All library sources are installed."
                            } else if self.query.is_empty() {
                                "Add series from Browse to migrate them between sources."
                            } else {
                                "Try clearing your search filter."
                            },
                            Some(cta.into_any_element()),
                        ))
                    })
                    .when(!is_empty, |d| {
                        d.child(list_el)
                            .child(crate::scrollbar("sources-scroll-migrate", self.mig_list.clone()))
                    }),
            )
            .into_any_element()
    }

    fn render_migrate(&mut self, src_cols: usize, cx: &mut Context<Self>) -> AnyElement {
        if let Some((src_id, src_name)) = self.migrate_source.clone() {
            return self.render_migrate_entries(src_id, src_name, src_cols, cx);
        }
        self.render_migrate_sources(src_cols, cx)
    }
}

impl Render for SourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let z = crate::zoom().max(0.1);
        let cur_variant = crate::design::resolved().families.extensions;
        if (self.zoom_seen - z).abs() > f32::EPSILON || self.variant_seen != cur_variant {
            self.zoom_seen = z;
            self.variant_seen = cur_variant;
            self.list.remeasure();
            self.mig_list.remeasure();
        }
        let content_w = crate::content_width(window) / z;
        let inner_w = (content_w - 80.).max(300.);
        let src_cols = (((inner_w + 8.) / 470.).floor() as usize).max(1);
        let mig_cols = (((inner_w + 8.) / 340.).floor() as usize).max(1);
        if self.migrate_mode {
            return div().relative().size_full().child(self.render_migrate(mig_cols, cx));
        }
        let (all, pinned_pkgs, nsfw_ids, mixed_ids, recent_ids, incognito, ready, status, source_cats) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let p = store.prefs();
            (
                reg.browsable(store),
                p.pinned.clone(),
                p.nsfw_sources.clone(),
                p.mixed_sources.clone(),
                p.library_options.recent_sources.clone(),
                p.incognito,
                reg.ready,
                reg.status.clone(),
                p.library_options.source_categories.clone(),
            )
        };
        let active_cat_srcs: Option<&Vec<String>> = self.active_source_cat.as_ref().and_then(|c| source_cats.get(c));
        let q = self.query.clone();
        let filtered_idx: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                q.is_empty()
                    || s.name.to_lowercase().contains(&q)
                    || s.lang.to_lowercase().contains(&q)
                    || crate::registry::lang_label(&s.lang).to_lowercase().contains(&q)
            })
            .filter(|(_, s)| active_cat_srcs.is_none_or(|ids| ids.contains(&s.id)))
            .map(|(i, _)| i)
            .collect();
        let nsfw_flag_for = |id: &str| -> u8 {
            if nsfw_ids.iter().any(|x| x == id) {
                2
            } else if mixed_ids.iter().any(|x| x == id) {
                1
            } else {
                0
            }
        };
        let push_section = |out: &mut Vec<SrcItem>, title: SharedString, key_prefix: &str, idxs: &[usize]| {
            if idxs.is_empty() {
                return;
            }
            out.push(SrcItem::Header { title, count: idxs.len() });
            for (row_i, chunk) in idxs.chunks(src_cols.max(1)).enumerate() {
                let mut sources = Vec::with_capacity(chunk.len());
                let mut pinned_flags = Vec::with_capacity(chunk.len());
                let mut nsfw_flags = Vec::with_capacity(chunk.len());
                for &si in chunk {
                    let s = &all[si];
                    sources.push(s.clone());
                    pinned_flags.push(pinned_pkgs.contains(&s.pkg));
                    nsfw_flags.push(nsfw_flag_for(&s.id));
                }
                out.push(SrcItem::Row {
                    key_prefix: format!("{key_prefix}-{row_i}"),
                    sources,
                    pinned_flags,
                    nsfw_flags,
                });
            }
        };

        let mut src_items: Vec<SrcItem> = Vec::new();
        let show_canvas_recent = !incognito && q.is_empty();
        let recent_set: HashSet<usize> = if show_canvas_recent {
            let recent: Vec<usize> = recent_ids
                .iter()
                .filter_map(|id| filtered_idx.iter().copied().find(|&i| &all[i].id == id))
                .collect();
            push_section(&mut src_items, "Last used".into(), "rec-src", &recent);
            recent.into_iter().collect()
        } else {
            HashSet::new()
        };
        let pinned: Vec<usize> = filtered_idx
            .iter()
            .copied()
            .filter(|&i| !recent_set.contains(&i) && pinned_pkgs.contains(&all[i].pkg))
            .collect();
        push_section(&mut src_items, "Pinned".into(), "pin-src", &pinned);

        let mut by_lang: BTreeMap<LangGroupKey, (String, Vec<usize>)> = BTreeMap::new();
        for &i in &filtered_idx {
            let s = &all[i];
            if !recent_set.contains(&i) && !pinned_pkgs.contains(&s.pkg) {
                by_lang
                    .entry(crate::registry::lang_sort_key(&s.lang))
                    .or_insert_with(|| (crate::registry::lang_label(&s.lang), Vec::new()))
                    .1
                    .push(i);
            }
        }
        for (label, mut idxs) in by_lang.into_values() {
            idxs.sort_by(|&a, &b| crate::chapter_num::natural_cmp(&all[a].name, &all[b].name));
            push_section(&mut src_items, label.clone().into(), &format!("lg-{label}"), &idxs);
        }

        let cur_variant = crate::design::resolved().families.extensions;
        let mut skh = DefaultHasher::new();
        src_cols.hash(&mut skh);
        cur_variant.hash(&mut skh);
        src_items.len().hash(&mut skh);
        for item in &src_items {
            match item {
                SrcItem::Header { title, count } => {
                    0u8.hash(&mut skh);
                    title.hash(&mut skh);
                    count.hash(&mut skh);
                }
                SrcItem::Row { key_prefix, sources, .. } => {
                    1u8.hash(&mut skh);
                    key_prefix.hash(&mut skh);
                    for s in sources {
                        s.id.hash(&mut skh);
                    }
                }
            }
        }
        let next_src_key = skh.finish();
        if next_src_key != self.src_key {
            self.src_key = next_src_key;
            self.list.reset(src_items.len());
        }
        self.src_items = src_items;

        let empty = filtered_idx.is_empty();
        let has_active_cat = self.active_source_cat.is_some();
        let (empty_title, empty_body) = if !ready {
            ("Loading sources…", status.to_string())
        } else if !q.is_empty() {
            ("No sources match", "Try clearing your search filter.".to_string())
        } else if has_active_cat {
            ("No sources in this category", "Add sources via Manage sources or pick another category.".to_string())
        } else {
            ("No sources installed", "Open the Extensions tab above to add a repo and install sources.".to_string())
        };
        let list_el = list(
            self.list.clone(),
            cx.processor(move |this, ri: usize, _, cx| {
                enum Extracted {
                    Header(SharedString, usize),
                    Row(String, Vec<(SourceInfo, bool, u8, usize)>),
                }
                let entry = match this.src_items.get(ri) {
                    Some(SrcItem::Header { title, count }) => Extracted::Header(title.clone(), *count),
                    Some(SrcItem::Row { key_prefix, sources, pinned_flags, nsfw_flags }) => {
                        let items = sources
                            .iter()
                            .enumerate()
                            .map(|(ci, s)| {
                                let lc = this.lib_counts.get(&s.id).copied().unwrap_or(0);
                                (s.clone(), pinned_flags[ci], nsfw_flags[ci], lc)
                            })
                            .collect();
                        Extracted::Row(key_prefix.clone(), items)
                    }
                    None => return div().into_any_element(),
                };
                match entry {
                    Extracted::Header(title, count) => Self::section_header(title, count).px(u(ui::PAGE_PAD)).into_any_element(),
                    Extracted::Row(key_prefix, items) => {
                        let taken = items.len();
                        let mut row = div().w_full().px(u(ui::PAGE_PAD)).pb(u(8.)).flex().gap(u(8.));
                        for (s, is_pinned, nsfw_flag, lc) in items {
                            let card = this.source_row(SharedString::from(format!("{key_prefix}-{}", s.id)), &s, is_pinned, nsfw_flag, lc, cx);
                            row = row.child(div().flex_1().min_w_0().child(card));
                        }
                        for _ in taken..src_cols {
                            row = row.child(div().flex_1().min_w_0());
                        }
                        row.into_any_element()
                    }
                }
            }),
        )
        .flex_1()
        .min_h_0();

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(ui::PAGE_PAD))
                    .pt(u(14.))
                    .pb(u(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(div().flex_1().min_w(u(160.)).max_w_full().child(self.search.clone()))
                    .child(ui::action_button("src-filter-btn", "Manage sources", if self.filter_open { ui::ButtonTone::AccentText } else { ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| {
                        this.filter_open = true;
                        cx.notify();
                    }))),
            )
            .when(!source_cats.is_empty(), |d| {
                d.child(
                    div()
                        .px(u(ui::PAGE_PAD))
                        .pb(u(8.))
                        .flex()
                        .flex_wrap()
                        .gap(u(4.))
                        .child(ui::scope_tab("src-cat-all", "All sources", None, self.active_source_cat.is_none()).on_click(cx.listener(|this, _, _, cx| {
                            this.active_source_cat = None;
                            cx.notify();
                        })))
                        .children({
                            let mut cats: Vec<&String> = source_cats.keys().filter(|k| !k.is_empty()).collect();
                            cats.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
                            cats.into_iter().map(|cname| {
                                let on = self.active_source_cat.as_deref() == Some(cname.as_str());
                                let cname_c = cname.clone();
                                let tab_id = SharedString::from(format!("src-cat-item-{cname}"));
                                ui::scope_tab(tab_id, cname.clone(), None, on).on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_source_cat = if on { None } else { Some(cname_c.clone()) };
                                    cx.notify();
                                }))
                            })
                        }),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(empty, |d| {
                        let cta = if !ready {
                            None
                        } else if !q.is_empty() {
                            Some(
                                ui::action_button("src-empty-clear", "Clear search", ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.search.update(cx, |t, cx| t.clear(cx));
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            )
                        } else if has_active_cat {
                            Some(
                                ui::action_button("src-empty-all-cats", "All sources", ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_source_cat = None;
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            )
                        } else {
                            Some(
                                ui::action_button("src-empty-extensions", "Browse extensions", ui::ButtonTone::Primary)
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(crate::ShowExtensions), cx);
                                    })
                                    .into_any_element(),
                            )
                        };
                        d.child(ui::empty_state(
                            "icons/search.svg",
                            empty_title,
                            empty_body,
                            cta,
                        ))
                    })
                    .when(!empty, |d| {
                        d.child(list_el)
                            .child(crate::scrollbar("sources-scroll-browse", self.list.clone()))
                    }),
            )
            .children(self.filter_drawer(cx))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lang_sort_key_merges_legacy_synonyms_in_sources() {
        assert_eq!(crate::registry::lang_sort_key("he"), crate::registry::lang_sort_key("iw"));
        assert_eq!(crate::registry::lang_sort_key("id"), crate::registry::lang_sort_key("in"));
        assert_ne!(crate::registry::lang_sort_key("es"), crate::registry::lang_sort_key("es-419"));
        assert_ne!(crate::registry::lang_sort_key("pt"), crate::registry::lang_sort_key("pt-BR"));
    }

    #[test]
    fn sources_prefs_sig_tracks_mutations_and_compute_lib_counts_filters_hidden() {
        use super::{SourcesView, sources_prefs_sig, sources_prefs_sig_parts};
        use crate::store::{Prefs, Store};
        let mut p = Prefs::default();
        let sig0 = sources_prefs_sig_parts(1, 1, &p, &[]);
        assert_eq!(sources_prefs_sig_parts(1, 1, &p, &[]), sig0);
        p.incognito = true;
        let sig1 = sources_prefs_sig_parts(1, 1, &p, &[]);
        assert_ne!(sig0, sig1);
        p.trusted_extensions.push("ext.test".into());
        assert_ne!(sig1, sources_prefs_sig_parts(1, 1, &p, &[]));

        let dir = std::env::temp_dir().join(format!(
            "kuroyomi-sources-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let json_path = dir.join("library.json");
        let mk = |src: &str, name: &str, url: &str, title: &str, in_library: bool, cats: Vec<i64>| {
            let mut s = crate::store::Series::new(src.into(), name.into(), serde_json::json!({ "url": url, "title": title }));
            s.in_library = in_library;
            s.categories = cats;
            s
        };
        let fixture = serde_json::json!({
            "hidden_categories": [10],
            "categories": [{ "id": 10, "name": "Hidden", "order": 0 }],
            "series": [
                mk("src-a", "A", "/1", "Visible", true, vec![]),
                mk("src-a", "A", "/2", "NotLib", false, vec![]),
                mk("src-a", "A", "/3", "Secret", true, vec![10]),
                mk("src-b", "B", "/4", "Other", true, vec![])
            ]
        });
        std::fs::write(&json_path, serde_json::to_vec(&fixture).unwrap()).unwrap();
        let store = Store::load(json_path);
        assert_eq!(sources_prefs_sig(&store), sources_prefs_sig(&store));
        let counts = SourcesView::compute_lib_counts(&store);
        assert_eq!(counts.get("src-a").copied(), Some(1));
        assert_eq!(counts.get("src-b").copied(), Some(1));
        assert_eq!(counts.len(), 2);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Browse hub directory: installed sources (Last used, Pinned, grouped by language) and Migrate source picker.

use crate::covers::{Covers, Fetch};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::{Registry, SourceInfo};
use crate::store::{Area, Series, Store};
use crate::{theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, div, img, prelude::FluentBuilder, rgb,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub struct SelectSource {
    pub id: String,
    pub latest: bool,
}

pub struct MigrateSource(pub Vec<Series>);

struct MigrateGroup {
    name: String,
    missing: bool,
    icon_url: Option<String>,
    lang: String,
    series: Vec<Series>,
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
    scroll: ScrollHandle,
    filter_open: bool,
    filter_scroll: ScrollHandle,
    source_cat_input: Entity<TextInput>,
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
    _subs: Vec<Subscription>,
}

impl EventEmitter<SelectSource> for SourcesView {}
impl EventEmitter<MigrateSource> for SourcesView {}

fn lang_label(code: &str) -> String {
    match code {
        "all" => "Multi".into(),
        "ab" => "Abkhaz".into(),
        "af" => "Afrikaans".into(),
        "am" => "Amharic".into(),
        "ar" => "Arabic".into(),
        "az" => "Azerbaijani".into(),
        "be" => "Belarusian".into(),
        "bg" => "Bulgarian".into(),
        "bn" => "Bengali".into(),
        "ca" => "Catalan".into(),
        "ceb" => "Cebuano".into(),
        "cs" => "Czech".into(),
        "da" => "Danish".into(),
        "de" => "German".into(),
        "el" => "Greek".into(),
        "en" => "English".into(),
        "eo" => "Esperanto".into(),
        "es" | "es-419" => "Spanish".into(),
        "et" => "Estonian".into(),
        "eu" => "Basque".into(),
        "fa" => "Persian".into(),
        "fi" => "Finnish".into(),
        "fr" => "French".into(),
        "ga" => "Irish".into(),
        "gl" => "Galician".into(),
        "gu" => "Gujarati".into(),
        "he" | "iw" => "Hebrew".into(),
        "hi" => "Hindi".into(),
        "hr" => "Croatian".into(),
        "hu" => "Hungarian".into(),
        "id" | "in" => "Indonesian".into(),
        "is" => "Icelandic".into(),
        "it" => "Italian".into(),
        "ja" => "Japanese".into(),
        "jv" => "Javanese".into(),
        "ka" => "Georgian".into(),
        "kk" => "Kazakh".into(),
        "km" => "Khmer".into(),
        "kn" => "Kannada".into(),
        "ko" => "Korean".into(),
        "ku" => "Kurdish".into(),
        "la" => "Latin".into(),
        "lt" => "Lithuanian".into(),
        "lv" => "Latvian".into(),
        "mk" => "Macedonian".into(),
        "ml" => "Malayalam".into(),
        "mn" => "Mongolian".into(),
        "mr" => "Marathi".into(),
        "ms" => "Malay".into(),
        "my" => "Burmese".into(),
        "ne" => "Nepali".into(),
        "nl" => "Dutch".into(),
        "no" | "nb" | "nn" => "Norwegian".into(),
        "pl" => "Polish".into(),
        "pt" | "pt-BR" => "Portuguese".into(),
        "ro" => "Romanian".into(),
        "ru" => "Russian".into(),
        "sh" | "sr" => "Serbian".into(),
        "si" => "Sinhala".into(),
        "sk" => "Slovak".into(),
        "sl" => "Slovenian".into(),
        "sq" => "Albanian".into(),
        "sv" => "Swedish".into(),
        "sw" => "Swahili".into(),
        "ta" => "Tamil".into(),
        "te" => "Telugu".into(),
        "th" => "Thai".into(),
        "tl" | "fil" => "Filipino".into(),
        "tr" => "Turkish".into(),
        "uk" => "Ukrainian".into(),
        "ur" => "Urdu".into(),
        "uz" => "Uzbek".into(),
        "vi" => "Vietnamese".into(),
        "zh" | "zh-Hans" => "Chinese (Simplified)".into(),
        "zh-Hant" => "Chinese (Traditional)".into(),
        "local" => "Local".into(),
        other => other.to_uppercase(),
    }
}

impl SourcesView {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Filter sources…", cx));
        let filter_search = cx.new(|cx| TextInput::new("Search languages or sources…", cx));
        let source_cat_input = cx.new(|cx| {
            let mut t = TextInput::new("New source category (e.g. Manhwa)…", cx);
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
            cx.subscribe(&source_cat_input, |this, input, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Submit) {
                    return;
                }
                let Some(name) = crate::store::LibraryOptions::clean_source_cat_name(&input.read(cx).text) else {
                    return;
                };
                let mut chosen = name.clone();
                this.store.update(cx, |s, cx| {
                    s.edit_prefs(cx, |p| {
                        let existing = p
                            .library_options
                            .source_categories
                            .keys()
                            .find(|k| k.eq_ignore_ascii_case(&name))
                            .cloned();
                        if let Some(k) = existing {
                            chosen = k;
                        } else {
                            p.library_options.source_categories.insert(name.clone(), Vec::new());
                        }
                    });
                });
                this.manage_cat = Some(chosen);
                input.update(cx, |i, cx| i.clear(cx));
                cx.notify();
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
                let lg = store.read(cx).library_gen();
                if lg != this.lib_gen_seen {
                    this.lib_gen_seen = lg;
                    this.lib_counts = Self::compute_lib_counts(store.read(cx));
                    cx.notify();
                }
            }),
        ];
        let lib_gen_seen = store.read(cx).library_gen();
        let lib_counts = Self::compute_lib_counts(store.read(cx));
        SourcesView {
            registry,
            store,
            cache,
            covers: Covers::default(),
            search,
            query: String::new(),
            filter_search,
            filter_query: String::new(),
            scroll: ScrollHandle::default(),
            filter_open: false,
            filter_scroll: ScrollHandle::default(),
            source_cat_input,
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
            _subs: subs,
        }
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

    pub fn set_migrate_mode(&mut self, migrate: bool, cx: &mut Context<Self>) {
        if self.migrate_mode != migrate {
            self.migrate_mode = migrate;
            self.filter_open = false;
            self.migrate_source = None;
            self.migrate_selected.clear();
            self.migrate_last_idx = None;
            self.migrate_query.clear();
            self.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.query.clear();
            self.search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.filter_query.clear();
            self.filter_search.update(cx, |t, cx| t.set_text(String::new(), cx));
            self.scroll.set_offset(Default::default());
            cx.notify();
        }
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.filter_open {
            self.filter_open = false;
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
            self.scroll.set_offset(Default::default());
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

    fn source_row(&mut self, key: SharedString, s: &SourceInfo, is_pinned: bool, is_nsfw: bool, lib_count: usize, cx: &mut Context<Self>) -> AnyElement {
        let icon = self.source_icon(s, 36., cx);
        let id = s.id.clone();
        let id_latest = s.id.clone();
        let pkg = s.pkg.clone();
        let is_local = s.id == crate::local::SOURCE_ID;
        let lang = lang_label(&s.lang);
        let subtitle = if lib_count > 0 { format!("{lang} · {lib_count} in library") } else { lang };
        let supports_latest = s.supports_latest;
        let r_row = crate::design::resolved();
        let row_solid = r_row.edge_style == crate::design::EdgeStyle::SolidFill;
        let row_hover_border = if r_row.edge_style == crate::design::EdgeStyle::PureWash {
            rgb(theme::line())
        } else {
            ui::control_border_color(&r_row)
        };
        ui::apply_surface_rim(
            div()
                .id(key.clone())
                .h(u(56.))
                .px(u(12.))
                .rounded(u(r_row.radii.card))
                .bg(rgb(theme::surface())),
            &r_row,
            r_row.radii.card,
        )
            .flex()
            .items_center()
            .gap(u(12.))
            .cursor_pointer()
            .hover(move |st| {
                let st = st.bg(rgb(theme::hover()));
                if !row_solid {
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
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child({
                        let src_name_tip: SharedString = s.name.clone().into();
                        div()
                            .id(SharedString::from(format!("{key}-name")))
                            .text_size(u(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::text()))
                            .truncate()
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(src_name_tip.clone())).into())
                            .child(s.name.clone())
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .text_size(u(12.))
                            .text_color(rgb(theme::faint()))
                            .child(subtitle)
                            .when(is_nsfw, |d| d.child(ui::status_pill("18+", ui::StatusTone::Danger))),
                    ),
            )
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
            })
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
        let (mut ordered_langs, nsfw_hidden) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let mut by_lang: BTreeMap<String, Vec<(String, String, String, bool)>> = BTreeMap::new();
            let mut langs_cache: HashMap<String, Vec<String>> = HashMap::new();
            for s in &reg.sources {
                if store.hides(Area::Sources, &s.id) {
                    continue;
                }
                let lbl = lang_label(&s.lang).to_lowercase();
                if !fq.is_empty() && !s.name.to_lowercase().contains(&fq) && !lbl.contains(&fq) && !s.lang.to_lowercase().contains(&fq) {
                    continue;
                }
                let enabled = store
                    .languages(&s.pkg)
                    .map(|l| l.iter().any(|x| x == &s.lang))
                    .unwrap_or_else(|| {
                        let avail = langs_cache.entry(s.pkg.clone()).or_insert_with(|| reg.languages(&s.pkg));
                        if avail.iter().any(|x| x == "en") { s.lang == "en" } else { true }
                    });
                by_lang.entry(s.lang.clone()).or_default().push((s.pkg.clone(), s.name.clone(), s.lang.clone(), enabled));
            }
            for list in by_lang.values_mut() {
                list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.1, &b.1));
            }
            type LangSourceItem = (String, String, String, bool);
            let mut groups: Vec<(String, String, Vec<LangSourceItem>)> = by_lang
                .into_iter()
                .map(|(lang, items)| {
                    let lbl = lang_label(&lang);
                    (lang, lbl, items)
                })
                .collect();
            groups.sort_by(|(la, lbla, ia), (lb, lblb, ib)| {
                let any_a = ia.iter().any(|(_, _, _, on)| *on);
                let any_b = ib.iter().any(|(_, _, _, on)| *on);
                (la != "en", la != "all", !any_a)
                    .cmp(&(lb != "en", lb != "all", !any_b))
                    .then_with(|| crate::chapter_num::natural_cmp(lbla, lblb))
            });
            let groups: Vec<(String, Vec<LangSourceItem>)> = groups.into_iter().map(|(l, _, i)| (l, i)).collect();
            (groups, store.prefs().nsfw.get(Area::Sources))
        };
        let drawer = ui::drawer_shell("sources-filter-drawer", 400.)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(u(20.))
                    .py(u(14.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(6.))
                    .child(div().min_w_0().truncate().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child("Enabled sources"))
                    .child(ui::action_button_compact("sf-close", "Close", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.filter_open = false;
                        cx.notify();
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
                            .id("sf-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.filter_scroll)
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
                                            .items_center()
                                            .justify_between()
                                            .gap(u(8.))
                                            .child(div().min_w_0().text_size(u(13.)).text_color(rgb(theme::body())).child("Hide 18+ sources"))
                                            .child(ui::toggle_switch("sf-nsfw", nsfw_hidden, None).on_click(cx.listener(|this, _, _, cx| {
                                                this.store.update(cx, |s, cx| {
                                                    s.edit_prefs(cx, |p| {
                                                        let next = !p.nsfw.get(Area::Sources);
                                                        p.nsfw.sources = next;
                                                        if !next {
                                                            p.nsfw.all = false;
                                                        }
                                                    });
                                                });
                                                cx.notify();
                                            }))),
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
                                        let mut cat_names: Vec<String> = self.store.read(cx).prefs().library_options.source_categories.keys().cloned().collect();
                                        cat_names.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
                                        let managing = self.manage_cat.clone().filter(|m| cat_names.contains(m));
                                        let all_srcs: Vec<(String, String)> = {
                                            let reg = self.registry.read(cx);
                                            reg.browsable(self.store.read(cx)).into_iter().map(|s| (s.id, s.name)).collect()
                                        };
                                        let assigned: Vec<String> = managing
                                            .as_ref()
                                            .and_then(|m| self.store.read(cx).prefs().library_options.source_categories.get(m).cloned())
                                            .unwrap_or_default();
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
                                                        let Some(name) = crate::store::LibraryOptions::clean_source_cat_name(&this.source_cat_input.read(cx).text) else {
                                                            return;
                                                        };
                                                        let mut chosen = name.clone();
                                                        this.store.update(cx, |s, cx| {
                                                            s.edit_prefs(cx, |p| {
                                                                let existing = p
                                                                    .library_options
                                                                    .source_categories
                                                                    .keys()
                                                                    .find(|k| k.eq_ignore_ascii_case(&name))
                                                                    .cloned();
                                                                if let Some(k) = existing {
                                                                    chosen = k;
                                                                } else {
                                                                    p.library_options.source_categories.insert(name.clone(), Vec::new());
                                                                }
                                                            });
                                                        });
                                                        this.manage_cat = Some(chosen);
                                                        this.source_cat_input.update(cx, |i, cx| i.clear(cx));
                                                        cx.notify();
                                                    }))),
                                            )
                                            .when(!cat_names.is_empty(), |d| {
                                                d.child(
                                                    div().flex().flex_wrap().gap(u(4.)).children(cat_names.iter().enumerate().map(|(ci, cname)| {
                                                        let on = managing.as_deref() == Some(cname.as_str());
                                                        let cname_c = cname.clone();
                                                        ui::filter_chip_compact(("sf-cat-pick", ci), cname.clone(), on).on_click(cx.listener(move |this, _, _, cx| {
                                                            this.manage_cat = if on { None } else { Some(cname_c.clone()) };
                                                            cx.notify();
                                                        }))
                                                    })),
                                                )
                                            })
                                            .when_some(managing, |d, mname| {
                                                let m_rm = mname.clone();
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
                                                                .justify_between()
                                                                .gap(u(6.))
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
                                                                .child(ui::action_button_compact("sf-cat-del", "Delete", ui::ButtonTone::Danger).h(u(22.)).on_click(cx.listener(move |this, _, _, cx| {
                                                                    let m_rm = m_rm.clone();
                                                                    this.store.update(cx, |s, cx| {
                                                                        s.edit_prefs(cx, |p| {
                                                                            p.library_options.source_categories.remove(&m_rm);
                                                                        });
                                                                    });
                                                                    if this.active_source_cat.as_deref() == Some(m_rm.as_str()) {
                                                                        this.active_source_cat = None;
                                                                    }
                                                                    this.manage_cat = None;
                                                                    cx.notify();
                                                                }))),
                                                        )
                                                        .child(
                                                            div().flex().flex_wrap().gap(u(4.)).children(all_srcs.into_iter().enumerate().map(|(si, (sid, sname))| {
                                                                let has = assigned.contains(&sid);
                                                                let m_tg = mname.clone();
                                                                ui::filter_chip_compact(("sf-cat-src", si), sname, has).on_click(cx.listener(move |this, _, _, cx| {
                                                                    let (m_tg, sid) = (m_tg.clone(), sid.clone());
                                                                    this.store.update(cx, |s, cx| {
                                                                        s.edit_prefs(cx, |p| {
                                                                            let entry = p.library_options.source_categories.entry(m_tg).or_default();
                                                                            if entry.iter().any(|x| x == &sid) {
                                                                                entry.retain(|x| x != &sid);
                                                                            } else {
                                                                                entry.push(sid);
                                                                                entry.sort();
                                                                            }
                                                                        });
                                                                    });
                                                                    cx.notify();
                                                                }))
                                                            })),
                                                        ),
                                                )
                                            })
                                    }),
                            )
                            .child(
                                div()
                                    .pl(u(12.))
                                    .pr(u(16.))
                                    .py(u(8.))
                                    .children(ordered_langs.drain(..).map(|(lang, items)| {
                        let all_on = items.iter().all(|(_, _, _, on)| *on);
                        let count = items.len();
                        let pkgs_lg: Vec<(String, String)> = items.iter().map(|(pkg, _, lg, _)| (pkg.clone(), lg.clone())).collect();
                        let master_id = SharedString::from(format!("sf-all-{lang}"));
                        div()
                            .pb(u(12.))
                            .child(
                                div()
                                    .px(u(8.))
                                    .py(u(6.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(ui::section_label(lang_label(&lang), Some(count)))
                                    .child(
                                        ui::action_button_compact(master_id, if all_on { "Disable all" } else { "Enable all" }, ui::ButtonTone::Secondary)
                                            .h(u(22.))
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
                            .children(items.into_iter().enumerate().map(|(idx, (pkg, name, lg, enabled))| {
                                div()
                                    .id(SharedString::from(format!("sf-{lg}-{idx}-{pkg}")))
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
                .bg(theme::scrim(0x70))
                .flex()
                .justify_end()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filter_open = false;
                    cx.notify();
                }))
                .child(drawer)
                .into_any_element(),
        )
    }

    fn grid_rows(cols: usize, mut cards: Vec<AnyElement>) -> gpui::Div {
        let mut wrap = div().w_full().flex().flex_col().gap(u(8.)).px(u(12.));
        while !cards.is_empty() {
            let take = cols.min(cards.len());
            let items: Vec<AnyElement> = cards.drain(..take).collect();
            let mut row = div().w_full().flex().gap(u(8.));
            for el in items {
                row = row.child(div().flex_1().min_w_0().child(el));
            }
            for _ in take..cols {
                row = row.child(div().flex_1().min_w_0());
            }
            wrap = wrap.child(row);
        }
        wrap
    }

    fn render_migrate_entries(&mut self, src_id: String, src_name: String, cx: &mut Context<Self>) -> AnyElement {
        let mut entries: Vec<(Series, String, Option<std::path::PathBuf>)> = {
            let store = self.store.read(cx);
            let q = &self.migrate_query;
            store
                .by_source(&src_id)
                .into_iter()
                .filter(|s| s.in_library && store.is_visible(Area::Library, s, false))
                .filter(|s| {
                    let disp = store.display_title(&s.source, s.url(), s.title());
                    q.is_empty() || disp.to_lowercase().contains(q) || s.title().to_lowercase().contains(q)
                })
                .map(|s| {
                    let disp = store.display_title(&s.source, s.url(), s.title()).to_string();
                    let ov_cov = store.override_cover(&s.source, s.url());
                    ((*s).clone(), disp, ov_cov)
                })
                .collect()
        };
        entries.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.1, &b.1));
        let visible_urls: Vec<String> = entries.iter().map(|(s, _, _)| s.url().to_string()).collect();
        let all_selected = !visible_urls.is_empty() && visible_urls.iter().all(|u| self.migrate_selected.contains(u));
        let sel_count = self.migrate_selected.len();
        let total = entries.len();
        let to_migrate: Vec<Series> = {
            let store = self.store.read(cx);
            self.migrate_selected
                .iter()
                .filter_map(|url| store.get(&src_id, url))
                .filter(|s| s.in_library && store.is_visible(Area::Library, s, false))
                .cloned()
                .collect()
        };
        let rows: Vec<AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(idx, (s, disp_title, ov_cov))| {
                let url = s.url().to_string();
                let checked = self.migrate_selected.contains(&url);
                let title = disp_title.clone();
                let ch_total = s.chapters.len();
                let unread = s.stats().unread;
                let progress_note = s
                    .progress
                    .as_ref()
                    .map(|p| format!("Last: {} (p.{}/{})", p.chapter_name, p.page + 1, p.pages.max(1)))
                    .unwrap_or_else(|| "Not started".into());
                let meta = format!("{ch_total} ch · {unread} unread · {progress_note}");
                let visible_for_click = visible_urls.clone();
                let row_url = url.clone();
                let thumb = if let Some(path) = ov_cov.clone() {
                    let key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
                    self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |v: &mut SourcesView| &mut v.covers, cx)
                } else {
                    let img_src = s.manga["thumbnailUrl"].as_str().map(str::to_string);
                    self.covers.get(
                        &self.cache,
                        self.registry.read(cx).source(&src_id).map(Fetch::Cover),
                        img_src.as_deref(),
                        |v: &mut SourcesView| &mut v.covers,
                        cx,
                    )
                };
                let initial = title.chars().next().unwrap_or('?').to_uppercase().to_string();
                let r_d = crate::design::resolved();
                let title_tip: SharedString = title.clone().into();
                let meta_tip: SharedString = meta.clone().into();
                ui::apply_surface_rim(
                    div()
                        .id(SharedString::from(format!("mig-entry-{idx}")))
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
                                    .id(SharedString::from(format!("mig-entry-title-{idx}")))
                                    .text_size(u(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::text()))
                                    .truncate()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("mig-entry-meta-{idx}")))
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
                    }))
                    .into_any_element()
            })
            .collect();

        let vis_for_all = visible_urls.clone();
        let vis_for_inv = visible_urls;
        let can_migrate = !to_migrate.is_empty();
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
                    .child(ui::action_button("mig-back", "← Sources", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.migrate_source = None;
                        this.migrate_selected.clear();
                        this.migrate_last_idx = None;
                        this.migrate_query.clear();
                        this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                        this.scroll.set_offset(Default::default());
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
                    .when(sel_count > 0, |d| d.child(ui::badge_count(format!("{sel_count} selected"), true)))
                    .child(div().ml_auto().flex().flex_wrap().items_center().gap(u(8.))
                        .child(div().w(u(220.)).max_w_full().child(self.migrate_search.clone()))
                        .child(ui::action_button("mig-sel-all", if all_selected { "Select none" } else { "Select all" }, ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            if all_selected {
                                for u_str in &vis_for_all {
                                    this.migrate_selected.remove(u_str);
                                }
                            } else {
                                for u_str in &vis_for_all {
                                    this.migrate_selected.insert(u_str.clone());
                                }
                            }
                            cx.notify();
                        })))
                        .child(ui::action_button("mig-sel-inv", "Invert", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            for u_str in &vis_for_inv {
                                if !this.migrate_selected.remove(u_str) {
                                    this.migrate_selected.insert(u_str.clone());
                                }
                            }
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
                                d.on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(MigrateSource(to_migrate.clone()));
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
                    .id("mig-entry-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(u(ui::PAGE_PAD))
                    .pb(u(32.))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .when(rows.is_empty(), |d| {
                        d.child(ui::empty_state(
                            "icons/icon-folder.svg",
                            "No matching series",
                            "Try clearing your series filter.",
                            None,
                        ))
                    })
                    .children(rows),
            )
            .child(crate::scrollbar("sources-scroll-list", self.scroll.clone()))
            .into_any_element()
    }

    fn render_migrate(&mut self, src_cols: usize, cx: &mut Context<Self>) -> AnyElement {
        if let Some((src_id, src_name)) = self.migrate_source.clone() {
            return self.render_migrate_entries(src_id, src_name, cx);
        }
        let mut by_source: HashMap<String, Vec<Series>> = HashMap::new();
        {
            let store = self.store.read(cx);
            for s in store.library() {
                if store.is_visible(Area::Library, s, false) {
                    by_source.entry(s.source.clone()).or_default().push(s.clone());
                }
            }
        }
        let q = self.query.clone();
        let mut groups: Vec<MigrateGroup> = {
            let reg = self.registry.read(cx);
            by_source
                .into_iter()
                .filter_map(|(id, series)| {
                    let name = series[0].source_name.clone();
                    let missing = !reg.source_or_saved(&id, &name).installed;
                    if self.missing_only && !missing {
                        return None;
                    }
                    if !q.is_empty() && !name.to_lowercase().contains(&q) {
                        return None;
                    }
                    let info = reg.sources.iter().find(|s| s.id == id);
                    let icon_url = info.and_then(|s| reg.icon_url(&s.pkg)).map(str::to_string);
                    let lang = info.map(|s| lang_label(&s.lang)).unwrap_or_else(|| if missing { "Uninstalled".into() } else { String::new() });
                    Some(MigrateGroup { name, missing, icon_url, lang, series })
                })
                .collect()
        };
        groups.sort_by(|a, b| {
            let ca = if self.sort_by_count { a.series.len() } else { 0 };
            let cb = if self.sort_by_count { b.series.len() } else { 0 };
            (!a.missing)
                .cmp(&(!b.missing))
                .then_with(|| cb.cmp(&ca))
                .then_with(|| crate::chapter_num::natural_cmp(&a.name, &b.name))
        });
        let rows: Vec<AnyElement> = groups
            .into_iter()
            .enumerate()
            .map(|(idx, g)| {
                let count = g.series.len();
                let icon = self.covers.get(&self.cache, Some(Fetch::Icon), g.icon_url.as_deref(), |v: &mut SourcesView| &mut v.covers, cx);
                let initial = g.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                let src_id = g.series[0].source.clone();
                let src_name = g.name.clone();
                let r_ms = crate::design::resolved();
                let ms_solid = r_ms.edge_style == crate::design::EdgeStyle::SolidFill;
                let ms_hover_border = if r_ms.edge_style == crate::design::EdgeStyle::PureWash {
                    rgb(theme::line())
                } else {
                    ui::control_border_color(&r_ms)
                };
                ui::apply_surface_rim(
                    div()
                        .id(SharedString::from(format!("mig-src-{idx}")))
                        .h(u(56.))
                        .px(u(12.))
                        .rounded(u(r_ms.radii.card))
                        .bg(rgb(theme::surface())),
                    &r_ms,
                    r_ms.radii.card,
                )
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .cursor_pointer()
                    .hover(move |st| {
                        let st = st.bg(rgb(theme::hover()));
                        if !ms_solid {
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
                                d.border_1().border_color(if g.missing && r_ms.allows_colored_outer_ring {
                                    theme::with_alpha(theme::accent(), (r_ms.max_accent_border_alpha * 255.).round() as u8)
                                } else if g.missing {
                                    theme::rim_strong()
                                } else {
                                    ui::control_border_color(&r_ms)
                                })
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| match icon {
                                Some(image) => d.child(img(image).size_full().object_fit(gpui::ObjectFit::Cover)),
                                None => d.text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(if g.missing { theme::accent_text() } else { theme::muted() })).child(if g.missing { "!".into() } else { initial }),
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
                                let tip: SharedString = g.name.clone().into();
                                div()
                                    .id(("mig-src-name", idx))
                                    .text_size(u(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                    .child(g.name)
                            })
                            .child(div().text_size(u(12.)).text_color(rgb(if g.missing { theme::accent_text() } else { theme::faint() })).child(g.lang)),
                    )
                    .child(ui::badge_count(count.to_string(), g.missing))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.migrate_source = Some((src_id.clone(), src_name.clone()));
                        this.migrate_selected.clear();
                        this.migrate_last_idx = None;
                        this.migrate_query.clear();
                        this.migrate_search.update(cx, |t, cx| t.set_text(String::new(), cx));
                        this.scroll.set_offset(Default::default());
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let is_empty = rows.is_empty();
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
                    .id("mig-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(u(ui::PAGE_PAD - 12.))
                    .pb(u(32.))
                    .when(is_empty, |d| {
                        d.child(ui::empty_state(
                            "icons/icon-folder.svg",
                            if self.missing_only { "No missing sources" } else { "No matching sources" },
                            if self.missing_only { "All library sources are installed." } else { "Try clearing your search filter." },
                            None,
                        ))
                    })
                    .when(!is_empty, |d| d.child(Self::grid_rows(src_cols, rows))),
            )
            .child(crate::scrollbar("sources-scroll-migrate", self.scroll.clone()))
            .into_any_element()
    }
}

impl Render for SourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content_w = crate::content_width(window) / crate::zoom();
        let src_cols = if content_w >= 1120. { 3usize } else if content_w >= 720. { 2usize } else { 1usize };
        if self.migrate_mode {
            return div().relative().size_full().child(self.render_migrate(src_cols, cx));
        }
        let (all, pinned_pkgs, nsfw_ids, recent_ids, incognito, ready, status) = {
            let reg = self.registry.read(cx);
            let store = self.store.read(cx);
            let p = store.prefs();
            (
                reg.browsable(store),
                p.pinned.clone(),
                p.nsfw_sources.clone(),
                p.library_options.recent_sources.clone(),
                p.incognito,
                reg.ready,
                reg.status.clone(),
            )
        };
        let source_cats = self.store.read(cx).prefs().library_options.source_categories.clone();
        if let Some(c) = &self.active_source_cat
            && !source_cats.contains_key(c)
        {
            self.active_source_cat = None;
        }
        let active_cat_srcs: Option<Vec<String>> = self.active_source_cat.as_ref().and_then(|c| source_cats.get(c).cloned());
        let lib_counts = self.lib_counts.clone();
        let q = self.query.clone();
        let filtered: Vec<SourceInfo> = all
            .into_iter()
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q) || s.lang.to_lowercase().contains(&q))
            .filter(|s| active_cat_srcs.as_ref().is_none_or(|ids| ids.contains(&s.id)))
            .collect();
        let recent: Vec<SourceInfo> = if incognito || !q.is_empty() {
            vec![]
        } else {
            recent_ids.iter().filter_map(|id| filtered.iter().find(|s| &s.id == id).cloned()).collect()
        };
        let pinned: Vec<SourceInfo> = filtered.iter().filter(|s| pinned_pkgs.contains(&s.pkg)).cloned().collect();
        let mut by_lang: BTreeMap<String, Vec<SourceInfo>> = BTreeMap::new();
        for s in &filtered {
            if !pinned_pkgs.contains(&s.pkg) {
                by_lang.entry(s.lang.clone()).or_default().push(s.clone());
            }
        }
        for list in by_lang.values_mut() {
            list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
        }

        let mut body = div().w_full().flex().flex_col().gap(u(2.));
        if !recent.is_empty() {
            body = body.child(Self::section_header("Last used", recent.len()));
            let mut cards = Vec::with_capacity(recent.len());
            for (i, s) in recent.iter().enumerate() {
                let lc = lib_counts.get(&s.id).copied().unwrap_or(0);
                cards.push(self.source_row(format!("rec-src-{i}").into(), s, pinned_pkgs.contains(&s.pkg), nsfw_ids.contains(&s.id), lc, cx));
            }
            body = body.child(Self::grid_rows(src_cols, cards));
        }
        if !pinned.is_empty() {
            body = body.child(Self::section_header("Pinned", pinned.len()));
            let mut cards = Vec::with_capacity(pinned.len());
            for (i, s) in pinned.iter().enumerate() {
                let lc = lib_counts.get(&s.id).copied().unwrap_or(0);
                cards.push(self.source_row(format!("pin-src-{i}").into(), s, true, nsfw_ids.contains(&s.id), lc, cx));
            }
            body = body.child(Self::grid_rows(src_cols, cards));
        }
        let mut lang_order: Vec<(String, String)> = by_lang
            .keys()
            .cloned()
            .map(|l| {
                let lbl = lang_label(&l);
                (l, lbl)
            })
            .collect();
        lang_order.sort_by(|(a, la), (b, lb)| {
            (a != "all", a != "en", a == "local")
                .cmp(&(b != "all", b != "en", b == "local"))
                .then_with(|| crate::chapter_num::natural_cmp(la, lb))
        });
        for (lg, _) in lang_order {
            if let Some(list) = by_lang.remove(&lg) {
                body = body.child(Self::section_header(lang_label(&lg), list.len()));
                let mut cards = Vec::with_capacity(list.len());
                for (i, s) in list.iter().enumerate() {
                    let lc = lib_counts.get(&s.id).copied().unwrap_or(0);
                    cards.push(self.source_row(format!("lg-{lg}-{i}").into(), s, false, nsfw_ids.contains(&s.id), lc, cx));
                }
                body = body.child(Self::grid_rows(src_cols, cards));
            }
        }

        let empty = filtered.is_empty();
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
                    .child(ui::action_button("src-filter-btn", "Sources filter", if self.filter_open { ui::ButtonTone::AccentText } else { ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| {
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
                            let mut cats: Vec<&String> = source_cats.keys().collect();
                            cats.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
                            cats.into_iter().enumerate().map(|(ci, cname)| {
                                let on = self.active_source_cat.as_deref() == Some(cname.as_str());
                                let cname_c = cname.clone();
                                ui::scope_tab(("src-cat", ci), cname.clone(), None, on).on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_source_cat = if on { None } else { Some(cname_c.clone()) };
                                    cx.notify();
                                }))
                            })
                        }),
                )
            })
            .child(
                div()
                    .id("sources-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(u(ui::PAGE_PAD - 12.))
                    .pb(u(32.))
                    .when(empty, |d| {
                        d.child(ui::empty_state(
                            "icons/search.svg",
                            if !ready { "Loading sources…" } else if !q.is_empty() { "No sources match" } else { "No sources installed" },
                            if !ready {
                                status.to_string()
                            } else if !q.is_empty() {
                                "Try clearing your search filter.".to_string()
                            } else {
                                "Open the Extensions tab above to add a repo and install sources.".to_string()
                            },
                            None,
                        ))
                    })
                    .when(!empty, |d| d.child(body)),
            )
            .child(crate::scrollbar("sources-scroll-browse", self.scroll.clone()))
            .children(self.filter_drawer(cx))
    }
}

//! The Extensions screen: your repos, what's installed, then what the repos offer, filterable by name and language.

use crate::covers::{Covers, Fetch, grid};
use crate::design::Variant;
use crate::extensions::{self, Ext};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::registry::{Registry, SourceHealth};
use crate::segmented::Segmented;
use crate::store::Store;
use crate::{theme, u};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ListAlignment, ListState, ObjectFit, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, StyledImage, Subscription, Window, div, img, list, prelude::FluentBuilder, rgb,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const PAD: f32 = crate::ui::PAGE_PAD;
const GAP: f32 = 16.;
const CARD_MIN: f32 = 270.;
const LANG_COLLAPSED_COUNT: usize = 10;

/// Emitted when the user clicks `Browse` on an installed extension row.
pub struct BrowseSource(pub String);

#[derive(Clone, Copy)]
enum Section {
    Updates,
    Installed,
    Available,
}

#[derive(Clone)]
enum Item {
    Label(Section),
    InstalledRow(usize, usize),
    UpdateRow(Vec<usize>),
    Row(usize),
    Empty,
}

pub struct Catalog {
    registry: Entity<Registry>,
    store: Entity<Store>,
    cache: Entity<ImageCache>,
    search: Entity<TextInput>,
    search_query: String,
    repo_input: Entity<TextInput>,
    adding: bool,
    tabs: Segmented,
    repo_error: Option<String>,
    local: Vec<extensions::Local>,
    icon_input: Entity<TextInput>,
    icons: Covers,
    list: ListState,
    /// Cached layout key so height re-measurement and scroll resets only run when needed.
    zoom_seen: f32,
    variant_seen: Variant,
    cols_seen: usize,
    filter_key_seen: Option<(String, Option<String>, bool)>,
    items: Vec<Item>,
    installed: Vec<Ext>,
    available: Vec<Ext>,
    updates_open: bool,
    installed_open: bool,
    available_open: bool,
    langs_expanded: bool,
    cols: usize,
    card_w: f32,
    lang: Option<String>,
    /// An extension's settings drawer, while open.
    settings: Option<(Entity<crate::ext_settings::ExtSettings>, Subscription)>,
    data_gen: u64,
    registry_struct_gen: u64,
    store_sig: u64,
    index_key: Option<(usize, usize)>,
    index_len: usize,
    expanded: Vec<Ext>,
    known_pkgs: HashSet<String>,
    top_langs: Vec<String>,
    built_list: Option<(u64, String, Option<String>, bool)>,
    local_scroll: gpui::ScrollHandle,
    repos_scroll: gpui::ScrollHandle,
    confirm_rm: Option<String>,
    confirm_task: Option<gpui::Task<()>>,
    lang_menu_open: bool,
    lang_search: Entity<TextInput>,
    lang_menu_scroll: gpui::ScrollHandle,
    lang_menu_idx: usize,
    row_menu: Option<String>,
    copied_repo: Option<(String, u64)>,
    copied_seq: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<BrowseSource> for Catalog {}

fn repo_owner_avatar(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://raw.githubusercontent.com/")
        .or_else(|| trimmed.strip_prefix("http://raw.githubusercontent.com/"))
        .or_else(|| trimmed.strip_prefix("https://github.com/"))
        .or_else(|| trimmed.strip_prefix("http://github.com/"))?;
    let owner = rest.split('/').next()?.trim();
    if owner.is_empty() || owner.contains('.') || !owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some(format!("https://github.com/{owner}.png?size=64"))
}

fn repo_tag(repos: &[extensions::Repo], repo_url: &str, key: &str) -> Option<String> {
    let r = if !repo_url.is_empty() {
        repos
            .iter()
            .find(|r| extensions::same_repo_url(&r.url, repo_url))
            .or_else(|| (!key.is_empty()).then(|| repos.iter().find(|r| r.key.eq_ignore_ascii_case(key))).flatten())?
    } else if !key.is_empty() {
        repos.iter().find(|r| r.key.eq_ignore_ascii_case(key))?
    } else {
        return None;
    };
    let raw = r.name.trim();
    let slug = if !raw.is_empty() {
        let first = raw.split_whitespace().next().unwrap_or(raw).to_lowercase();
        let colliding = repos
            .iter()
            .filter(|o| {
                !extensions::same_repo_url(&o.url, &r.url)
                    && o.name.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(&first))
            })
            .count()
            > 0;
        if colliding {
            raw.to_lowercase().replace(' ', "-")
        } else {
            first
        }
    } else {
        r.url
            .split("://")
            .nth(1)
            .unwrap_or(&r.url)
            .split('/')
            .next()
            .unwrap_or("")
            .to_lowercase()
    };
    (!slug.is_empty()).then(|| format!("@{slug}"))
}

fn ext_row_height_estimate(variant: Variant) -> f32 {
    match variant {
        Variant::C => 52.,
        Variant::D => 64.,
        Variant::A => 96.,
        Variant::B => 128.,
        Variant::Current => 118.,
    }
}

fn ext_row_gap(variant: Variant) -> f32 {
    match variant {
        Variant::C => 0.,
        Variant::D => 4.,
        Variant::A => 10.,
        Variant::B | Variant::Current => GAP,
    }
}

fn ext_grid_layout(variant: Variant, content_width: f32) -> (usize, f32) {
    let logical_w = content_width / crate::zoom().max(0.1);
    let inner = (logical_w - PAD * 2.).max(220.);
    match variant {
        Variant::C | Variant::D => {
            if inner >= 1320. {
                (3, ((inner - GAP * 2.) / 3.).max(320.))
            } else if inner >= 860. {
                (2, ((inner - GAP) / 2.).max(320.))
            } else {
                (1, inner)
            }
        }
        Variant::B => {
            if inner >= 1260. {
                (3, ((inner - GAP * 2.) / 3.).max(280.))
            } else if inner >= 560. {
                (2, ((inner - GAP) / 2.).max(240.))
            } else {
                (1, inner)
            }
        }
        Variant::Current | Variant::A => grid(content_width, PAD, GAP, CARD_MIN),
    }
}

fn format_langs(langs: &[String]) -> String {
    if langs.is_empty() {
        return String::new();
    }
    langs
        .iter()
        .map(|l| crate::registry::lang_label(l))
        .collect::<Vec<_>>()
        .join(", ")
}

fn pkg_nsfw_flags(reg: &Registry, store: &Store, e: &Ext) -> (bool, bool) {
    let prefs = store.prefs();
    let mut nsfw = e.nsfw;
    let mut mixed = e.mixed;
    for s in reg.sources.iter().filter(|s| s.pkg == e.pkg && e.site.as_deref().is_none_or(|n| extensions::site_of(&s.name) == n)) {
        if prefs.nsfw_sources.iter().any(|id| id == &s.id) {
            nsfw = true;
        }
        if prefs.mixed_sources.iter().any(|id| id == &s.id) {
            mixed = true;
        }
    }
    (nsfw, mixed)
}

fn primary_source_for_ext(reg: &Registry, store: &Store, e: &Ext, preferred_lang: Option<&str>) -> Option<String> {
    let enabled = reg.enabled_languages(&e.pkg, store);
    let matches_site = |s: &crate::registry::SourceInfo| {
        s.pkg == e.pkg
            && e.site.as_deref().is_none_or(|n| extensions::site_of(&s.name) == n)
            && !store.hides(crate::store::Area::Sources, &s.id)
    };
    let mut cands: Vec<&crate::registry::SourceInfo> = reg.sources.iter().filter(|s| matches_site(s)).collect();
    cands.sort_by(|a, b| {
        let a_pref = preferred_lang.is_some_and(|l| a.lang.eq_ignore_ascii_case(l));
        let b_pref = preferred_lang.is_some_and(|l| b.lang.eq_ignore_ascii_case(l));
        let a_en = enabled.iter().any(|l| l == &a.lang);
        let b_en = enabled.iter().any(|l| l == &b.lang);
        b_pref
            .cmp(&a_pref)
            .then_with(|| b_en.cmp(&a_en))
            .then_with(|| crate::registry::lang_sort_key(&a.lang).cmp(&crate::registry::lang_sort_key(&b.lang)))
    });
    cands.first().map(|s| s.id.clone())
}

fn prune_source_prefs(prefs: &mut crate::store::Prefs, removed_ids: &[String]) {
    if removed_ids.is_empty() {
        return;
    }
    let is_removed = |id: &String| removed_ids.iter().any(|r| r == id);
    prefs.source_order.retain(|id| !is_removed(id));
    prefs.paused_sources.retain(|id| !is_removed(id));
    prefs.library_options.recent_sources.retain(|id| !is_removed(id));
    for ids in prefs.library_options.source_categories.values_mut() {
        ids.retain(|id| !is_removed(id));
    }
}

fn row_key(e: &Ext) -> String {
    format!("{}-{}", e.pkg, e.site.as_deref().unwrap_or(""))
}

fn avail_key(e: &Ext) -> String {
    format!("{}-{:08x}", row_key(e), crate::fnv(&e.repo_url) as u32)
}

fn update_count_unique(reg: &Registry, list: &[Ext]) -> usize {
    let mut seen = HashSet::new();
    list.iter()
        .filter(|e| reg.is_update_for(e) && seen.insert(e.pkg.as_str()))
        .count()
}

fn health_pill_for_state(health: &SourceHealth) -> Option<(String, crate::ui::StatusTone)> {
    match health {
        SourceHealth::Unknown => None,
        SourceHealth::Ok { ms } => Some((format!("OK {ms}ms"), crate::ui::StatusTone::Ok)),
        SourceHealth::Warn { kind, .. } => Some((kind.pill_label().to_string(), crate::ui::StatusTone::Warn)),
        SourceHealth::Fail { kind, .. } => Some((kind.pill_label().to_string(), crate::ui::StatusTone::Danger)),
    }
}

impl Catalog {
    pub fn new(registry: Entity<Registry>, store: Entity<Store>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let (repos, store_sig) = {
            let s = store.read(cx);
            (s.repos().to_vec(), s.catalog_sig())
        };
        registry.update(cx, |r, cx| r.refresh_index(repos, cx));
        let search = cx.new(|cx| TextInput::new("Search extensions…", cx));
        let repo_input = cx.new(|cx| {
            let mut i = TextInput::new("Paste a repo address, like …/index.min.json", cx);
            i.icon = false;
            i
        });
        let icon_input = cx.new(|cx| {
            let mut i = TextInput::new("Icon URL (https://…, optional)", cx);
            i.icon = false;
            i
        });
        let lang_search = cx.new(|cx| {
            let mut i = TextInput::new("Filter languages…", cx);
            i.compact = true;
            i
        });
        let registry_struct_gen = registry.read(cx).struct_gen();
        let subs = vec![
            cx.observe(&lang_search, |this, _, cx| {
                this.lang_menu_idx = 0;
                cx.notify();
            }),
            cx.observe(&registry, |this, reg, cx| {
                let sgen = reg.read(cx).struct_gen();
                if sgen != this.registry_struct_gen {
                    this.registry_struct_gen = sgen;
                    this.data_gen += 1;
                }
                cx.notify();
            }),
            cx.observe(&store, |this, store, cx| {
                let sig = store.read(cx).catalog_sig();
                if sig != this.store_sig {
                    this.store_sig = sig;
                    this.data_gen += 1;
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&search, |this, search, cx| {
                let q = search.read(cx).text.trim().to_lowercase();
                if q != this.search_query {
                    this.search_query = q;
                    this.clear_confirm();
                    cx.notify();
                }
            }),
            cx.subscribe(&repo_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.add_repo(cx);
                }
            }),
        ];
        let variant = crate::design::resolved().families.extensions;
        Catalog {
            local_scroll: Default::default(),
            repos_scroll: Default::default(),
            confirm_rm: None,
            confirm_task: None,
            lang_menu_open: false,
            lang_search,
            lang_menu_scroll: Default::default(),
            lang_menu_idx: 0,
            row_menu: None,
            copied_repo: None,
            copied_seq: 0,
            registry,
            store,
            cache,
            search,
            search_query: String::new(),
            repo_input,
            adding: false,
            tabs: Segmented::new(&["Extensions", "Repos"], 0),
            repo_error: None,
            local: vec![],
            icon_input,
            icons: Covers::default(),
            zoom_seen: 0.,
            variant_seen: variant,
            cols_seen: 1,
            filter_key_seen: None,
            list: ListState::new(0, ListAlignment::Top, u(600.)),
            items: vec![],
            installed: vec![],
            available: vec![],
            updates_open: true,
            installed_open: true,
            available_open: true,
            langs_expanded: false,
            cols: 1,
            card_w: CARD_MIN,
            lang: None,
            settings: None,
            data_gen: 0,
            registry_struct_gen,
            store_sig,
            index_key: None,
            index_len: 0,
            expanded: vec![],
            known_pkgs: HashSet::new(),
            top_langs: vec![],
            built_list: None,
            _subs: subs,
        }
    }

    fn add_repo(&mut self, cx: &mut Context<Self>) {
        let input = self.repo_input.read(cx).text.trim().to_string();
        if input.is_empty() || self.adding {
            return;
        }
        let lower = input.to_ascii_lowercase();
        let valid_url = lower.starts_with("https://")
            && input.len() > 10
            && !input.chars().any(char::is_whitespace)
            && input["https://".len()..].split('/').next().is_some_and(|authority| {
                let host = if let Some(rest) = authority.strip_prefix('[') {
                    rest.split_once(']').map(|(ipv6, _)| ipv6).unwrap_or("")
                } else {
                    authority.split(':').next().unwrap_or("")
                };
                host.eq_ignore_ascii_case("localhost")
                    || host.contains(':')
                    || (host.contains('.') && !host.starts_with('.') && !host.ends_with('.'))
            });
        if !valid_url {
            self.repo_error = Some("Enter a valid https:// repository URL (e.g. https://example.com/index.min.json).".into());
            cx.notify();
            return;
        }
        self.adding = true;
        self.repo_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { extensions::add_repo(&input) }).await;
            let _ = this.update(cx, |this, cx| {
                this.adding = false;
                match result {
                    Ok(repo) => {
                        this.store.update(cx, |s, cx| s.add_repo(repo, cx));
                        this.repo_input.update(cx, |i, cx| i.clear(cx));
                        this.refresh(cx);
                    }
                    Err(e) => this.repo_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_jar(&mut self, cx: &mut Context<Self>) {
        self.clear_confirm();
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Ok(tasks) = this.update(cx, |this, cx| {
                this.repo_error = None;
                paths
                    .into_iter()
                    .map(|p| {
                        let name = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let task = this.registry.update(cx, |r, cx| r.inspect(p, cx));
                        (name, task)
                    })
                    .collect::<Vec<_>>()
            }) else {
                return;
            };
            let (names, tasks): (Vec<_>, Vec<_>) = tasks.into_iter().unzip();
            let results = futures::future::join_all(tasks).await;
            let _ = this.update(cx, |this, cx| {
                let mut errors = vec![];
                let mut picked: Vec<extensions::Local> = vec![];
                for (name, result) in names.into_iter().zip(results) {
                    match result {
                        // The same package twice installs the later jar
                        Ok(local) => {
                            picked.retain(|l| l.pkg != local.pkg);
                            picked.push(local);
                        }
                        Err(e) => errors.push(format!("{name}: {e}")),
                    }
                }
                this.repo_error = (!errors.is_empty()).then(|| format!("Couldn't read {}", errors.join(" · ")));
                if !picked.is_empty() {
                    this.local = picked;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_local(&mut self, cx: &mut Context<Self>) {
        let jars = std::mem::take(&mut self.local);
        let icon_raw = self.icon_input.update(cx, |i, cx| {
            let t = i.text.trim().to_string();
            i.clear(cx);
            t
        });
        // Keep `Fetch::Icon` strictly HTTP(S); reject local paths silently to avoid shadows/LFI.
        let icon = if jars.len() == 1 && extensions::is_http_url(&icon_raw) {
            icon_raw
        } else {
            String::new()
        };
        let store = self.store.clone();
        for local in jars {
            self.registry
                .update(cx, |r, cx| r.install_local(local, icon.clone(), store.clone(), cx));
        }
        cx.notify();
    }

    /// Asks before installing jars that didn't come from a repo, in the same drawer as an extension's settings.
    fn local_drawer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.local.is_empty() {
            return None;
        }
        let one = self.local.len() == 1;
        let rows: Vec<AnyElement> = self
            .local
            .iter()
            .map(|l| {
                let mono = |t: String| {
                    div()
                        .font_family(crate::fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::faint()))
                        .child(t)
                };
                div()
                    .py(u(14.))
                    .flex()
                    .gap_4()
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(
                        div()
                            .size(u(44.))
                            .flex_none()
                            .rounded(u(crate::design::resolved().radii.ctrl))
                            .bg(rgb(theme::bg()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::muted()))
                            .child(l.name.chars().next().unwrap_or('?').to_uppercase().to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(l.name.clone()))
                            .child(mono(format!("{} · v{}", l.pkg, l.version)))
                            .child(mono("signed by".into()))
                            .child(mono(l.key.chars().take(32).collect::<String>()))
                            .child(mono(l.key.chars().skip(32).collect::<String>())),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("local-drawer-scrim")
                .occlude()
                .absolute()
                .inset_0()
                .bg(theme::scrim(0x66))
                .flex()
                .justify_end()
                .on_click(cx.listener(|this, _, _, cx| this.close_local_drawer(cx)))
                .child(
                    crate::ui::drawer_shell("local-drawer", 460.)
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(u(24.))
                        .pt(u(24.))
                        .pb(u(12.))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .child(crate::ui::modal_header(
                            if one {
                                "Install from file".to_string()
                            } else {
                                format!("Install {} extensions", self.local.len())
                            },
                            "local-close",
                            cx.listener(|this, _, _, cx| this.close_local_drawer(cx)),
                        )),
                )
                .child(
                    div()
                        .id("local-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .track_scroll(&self.local_scroll)
                        .pl(u(24.))
                        .pr(u(24. + crate::ui::dynamic_scroll_gutter(f32::from(self.local_scroll.max_offset().y))))
                        .pb(u(24.))
                        .children(rows)
                        .when(one, |d| d.child(div().py(u(14.)).child(self.icon_input.clone()))),
                )
                .child(crate::scrollbar("catalog-local", self.local_scroll.clone()))
                .child(
                    div()
                        .px(u(24.))
                        .pb(u(24.))
                        .flex()
                        .flex_col()
                        .gap(u(12.))
                        .child(div().text_size(u(13.)).text_color(rgb(theme::warning())).child(if one {
                            "This jar didn't come from a repo you added. Only install it if you built it or trust whoever did, since it runs with full access to your computer."
                        } else {
                            "These jars didn't come from a repo you added. Only install them if you built them or trust whoever did, since they run with full access to your computer."
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .child(
                                    crate::ui::action_button_compact(
                                        "local-install",
                                        "Install at your own risk",
                                        crate::ui::ButtonTone::DangerSolid,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.install_local(cx))),
                                )
                                .child(
                                    crate::ui::action_button_compact(
                                        "local-cancel",
                                        "Cancel",
                                        crate::ui::ButtonTone::Secondary,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.close_local_drawer(cx))),
                                ),
                        ),
                ),
                )
                .into_any_element(),
        )
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let repos = self.store.read(cx).repos().to_vec();
        self.registry.update(cx, |r, cx| r.refresh_index(repos, cx));
    }

    fn repos(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let repos = self.store.read(cx).repos().to_vec();
        let errors = self.registry.read(cx).index_errors.clone();
        let mut repo_counts: HashMap<String, usize> = HashMap::new();
        for e in &self.expanded {
            if !e.repo_url.is_empty() {
                *repo_counts.entry(e.repo_url.clone()).or_default() += 1;
            }
        }
        let has_repos = !repos.is_empty();
        let rows: Vec<AnyElement> = repos
            .into_iter()
            .map(|repo| {
                let url = repo.url.clone();
                let copy_url = repo.url.clone();
                let copy_key = repo.url.clone();
                let is_copied = self.copied_repo.as_ref().is_some_and(|(u, _)| u == &url);
                let ext_count: usize = repo_counts
                    .iter()
                    .filter(|(k, _)| extensions::same_repo_url(k, &repo.url))
                    .map(|(_, c)| *c)
                    .sum();
                let error = errors.get(&repo.url).cloned();
                let avatar_url = repo_owner_avatar(&repo.url);
                let avatar_img = avatar_url.as_deref().and_then(|u| {
                    self.icons.get(&self.cache, Some(Fetch::Icon), Some(u), |c: &mut Catalog| &mut c.icons, cx)
                });
                let avatar = div()
                    .size(u(32.))
                    .flex_none()
                    .rounded(u(crate::design::resolved().radii.pill))
                    .overflow_hidden()
                    .bg(rgb(theme::surface()))
                    .when(crate::design::resolved().edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(crate::ui::control_border_color(&crate::design::resolved()))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(u(12.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::muted()))
                    .map(|d| match avatar_img {
                        Some(im) => d.child(img(im).size_full().object_fit(ObjectFit::Cover)),
                        None => d.child(repo.name.chars().next().unwrap_or('?').to_uppercase().to_string()),
                    });
                let repo_url_text = repo
                    .url
                    .strip_suffix("/index.min.json")
                    .or_else(|| repo.url.strip_suffix("/index.json"))
                    .unwrap_or(&repo.url)
                    .to_string();
                let repo_url_tip: SharedString = repo.url.clone().into();
                let repo_name_tip: SharedString = repo.name.clone().into();
                let err_tip: Option<SharedString> = error.as_ref().map(|e| e.clone().into());
                let meta_line = if ext_count > 0 {
                    format!("{} ext · signed by {}…", ext_count, repo.key.chars().take(16).collect::<String>())
                } else {
                    format!("signed by {}…", repo.key.chars().take(16).collect::<String>())
                };
                div()
                    .py(u(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(avatar)
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(160.))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap_3()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("repo-name-{url}")))
                                            .min_w_0()
                                            .max_w_full()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(repo_name_tip.clone())).into())
                                            .child(repo.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("repo-url-{url}")))
                                            .min_w_0()
                                            .max_w_full()
                                            .truncate()
                                            .font_family(crate::fonts::mono())
                                            .text_size(u(12.))
                                            .text_color(rgb(theme::faint()))
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(repo_url_tip.clone())).into())
                                            .child(repo_url_text),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::faint()))
                                    .child(meta_line),
                            )
                            .children(error.map(|e| {
                                let tip = err_tip.unwrap_or_default();
                                div()
                                    .id(SharedString::from(format!("repo-err-{url}")))
                                    .text_size(u(13.))
                                    .text_color(rgb(theme::danger_text()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                    .child(e)
                            })),
                    )
                    .child(
                        crate::ui::action_button_compact(
                            SharedString::from(format!("cp-repo-{url}")),
                            if is_copied { "Copied!" } else { "Copy URL" },
                            if is_copied { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_clipboard(
                                gpui::ClipboardKind::Standard,
                                gpui::ClipboardItem::new_string(copy_url.clone()),
                            );
                            this.copied_seq = this.copied_seq.wrapping_add(1);
                            let seq = this.copied_seq;
                            let key = copy_key.clone();
                            this.copied_repo = Some((key.clone(), seq));
                            cx.notify();
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                                let _ = this.update(cx, |this, cx| {
                                    if this.copied_repo.as_ref().is_some_and(|(_, s)| *s == seq) {
                                        this.copied_repo = None;
                                        cx.notify();
                                    }
                                });
                            })
                            .detach();
                        })),
                    )
                    .child({
                        let armed = self.confirm_rm.as_deref() == Some(&format!("repo:{url}"));
                        crate::ui::confirm_button_compact(
                            SharedString::from(format!("rm-repo-{url}")),
                            "Remove",
                            "Confirm?",
                            armed,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let key = format!("repo:{url}");
                            if this.confirm_rm.as_deref() != Some(key.as_str()) {
                                this.arm_confirm(key, cx);
                                return;
                            }
                            this.clear_confirm();
                            let url = url.clone();
                            this.store.update(cx, |s, cx| s.remove_repo(&url, cx));
                            this.refresh(cx);
                        }))
                    })
                    .into_any_element()
            })
            .collect();
        let trusted: Vec<String> = self.store.read(cx).prefs().trusted_extensions.clone();
        let installed_set = self.registry.read(cx).installed.clone();
        let trusted_rows: Vec<AnyElement> = trusted
            .into_iter()
            .map(|pkg| {
                let is_inst = installed_set.contains(&pkg);
                let pkg_rev = pkg.clone();
                let pkg_un = pkg.clone();
                let rev_key = format!("trust:{pkg}");
                let rev_armed = self.confirm_rm.as_deref() == Some(rev_key.as_str());
                let un_key = format!("trust-un:{pkg}");
                let un_armed = self.confirm_rm.as_deref() == Some(un_key.as_str());
                let pkg_tip: SharedString = pkg.clone().into();
                div()
                    .py(u(8.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(160.))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("trust-pkg-{pkg}")))
                                    .truncate()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::text()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(pkg_tip.clone())).into())
                                    .child(pkg.clone()),
                            )
                            .child(
                                div()
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::faint()))
                                    .child(if is_inst {
                                        "Installed from file"
                                    } else {
                                        "Not currently installed"
                                    }),
                            ),
                    )
                    .child(
                        crate::ui::confirm_button_compact(
                            SharedString::from(format!("rev-trust-{pkg}")),
                            "Revoke",
                            "Confirm?",
                            rev_armed,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let key = format!("trust:{pkg_rev}");
                            if this.confirm_rm.as_deref() != Some(key.as_str()) {
                                this.arm_confirm(key, cx);
                                return;
                            }
                            this.clear_confirm();
                            let target = pkg_rev.clone();
                            this.store
                                .update(cx, |s, cx| s.edit_prefs(cx, |p| p.trusted_extensions.retain(|x| x != &target)));
                            cx.notify();
                        })),
                    )
                    .when(is_inst, |d| {
                        d.child(
                            crate::ui::confirm_button_compact(
                                SharedString::from(format!("rev-un-{pkg}")),
                                "Revoke & uninstall",
                                "Confirm?",
                                un_armed,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let key = format!("trust-un:{pkg_un}");
                                if this.confirm_rm.as_deref() != Some(key.as_str()) {
                                    this.arm_confirm(key, cx);
                                    return;
                                }
                                this.clear_confirm();
                                let target = pkg_un.clone();
                                let removed_ids: Vec<String> = this
                                    .registry
                                    .read(cx)
                                    .sources
                                    .iter()
                                    .filter(|s| s.pkg == target)
                                    .map(|s| s.id.clone())
                                    .collect();
                                this.store.update(cx, |s, cx| {
                                    s.edit_prefs(cx, |p| {
                                        p.trusted_extensions.retain(|x| x != &target);
                                        p.pinned.retain(|x| x != &target);
                                        prune_source_prefs(p, &removed_ids);
                                    })
                                });
                                this.registry.update(cx, |r, cx| r.uninstall(&target, cx));
                                cx.notify();
                            })),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(24.))
            .pb(u(32.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().min_w(u(200.)).max_w_full().child(self.repo_input.clone()))
                    .child(if self.adding {
                        crate::ui::action_button("add-repo", "Adding…", crate::ui::ButtonTone::Secondary).opacity(0.6)
                    } else {
                        crate::ui::action_button("add-repo", "Add repo", crate::ui::ButtonTone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.add_repo(cx)))
                    })
                    .child(
                        crate::ui::action_button("pick-jar", "Install from file…", crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.pick_jar(cx))),
                    ),
            )
            .child(
                div()
                    .pt(u(8.))
                    .text_size(u(13.))
                    .text_color(rgb(
                        if self.repo_error.is_some()
                            || crate::net::is_insecure_remote_http(&self.repo_input.read(cx).text)
                        {
                            theme::danger_text()
                        } else {
                            theme::faint()
                        },
                    ))
                    .child(self.repo_error.clone().unwrap_or_else(|| {
                        if crate::net::is_insecure_remote_http(&self.repo_input.read(cx).text) {
                            "Extension repositories require https:// (plain http:// is blocked for security).".into()
                        } else {
                            format!(
                                "The same repo addresses Mihon uses. {} only installs extensions signed with the key a repo had when you added it.",
                                crate::ui::APP_NAME
                            )
                        }
                    })),
            )
            .when(!has_repos, |d| {
                d.child(crate::ui::empty_state(
                    "icons/archive.svg",
                    "No extension repos added",
                    format!("Paste an index.min.json URL above or install a signed extension jar from file. {} verifies repo signing keys automatically.", crate::ui::APP_NAME),
                    None,
                ))
            })
            .when(has_repos, |d| {
                d.child(
                    div()
                        .mt(u(20.))
                        .flex()
                        .flex_col()
                        .border_t_1()
                        .border_color(rgb(theme::rule()))
                        .children(rows),
                )
            })
            .when(!trusted_rows.is_empty(), |d| {
                let t_count = trusted_rows.len();
                d.child(
                    div()
                        .mt(u(28.))
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(crate::ui::section_label("TRUSTED UNKNOWN EXTENSIONS", Some(t_count)))
                        .child(
                            div()
                                .text_size(u(12.5))
                                .text_color(rgb(theme::muted()))
                                .child("Sideloaded extension jars installed outside an added repo. Revoking removes trust from future audits."),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .border_t_1()
                                .border_color(rgb(theme::rule()))
                                .children(trusted_rows),
                        ),
                )
            })
            .into_any_element()
    }

    fn arm_confirm(&mut self, key: String, cx: &mut Context<Self>) {
        self.confirm_rm = Some(key.clone());
        self.confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.confirm_rm.as_deref() == Some(key.as_str()) {
                    this.confirm_rm = None;
                    this.confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn close_local_drawer(&mut self, cx: &mut Context<Self>) {
        self.local.clear();
        self.icon_input.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    pub(crate) fn has_open_drawer(&self) -> bool {
        !self.local.is_empty() || self.settings.is_some()
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.lang_menu_open {
            self.lang_menu_open = false;
            cx.notify();
            return true;
        }
        if self.row_menu.take().is_some() {
            cx.notify();
            return true;
        }
        if !self.local.is_empty() {
            self.close_local_drawer(cx);
            return true;
        }
        if let Some((view, _)) = &self.settings {
            view.update(cx, |v, cx| v.close_with_flush(cx));
            return true;
        }
        false
    }

    fn clear_confirm(&mut self) {
        self.confirm_rm = None;
        self.confirm_task = None;
    }

    /// Every language the extension offers has its own settings, enabled ones first.
    fn open_settings(&mut self, pkg: &str, site: Option<&str>, cx: &mut Context<Self>) {
        self.clear_confirm();
        let Some(view) = crate::ext_settings::ExtSettings::open(&self.registry, &self.store, pkg, site, None, cx) else {
            return;
        };
        if let Some((prev, _)) = self.settings.take() {
            prev.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        let sub = cx.subscribe(&view, |this, _, _: &crate::ext_settings::Close, cx| {
            this.settings = None;
            cx.notify();
        });
        self.settings = Some((view, sub));
        cx.notify();
    }

    fn add(&mut self, e: &Ext, cx: &mut Context<Self>) {
        let installed = self.registry.read(cx).installed.contains(&e.pkg);
        if let Some(site) = &e.site {
            let mut on = if installed {
                self.store.read(cx).sites(&e.pkg).cloned().unwrap_or_else(|| e.sites.clone())
            } else {
                vec![]
            };
            if !on.contains(site) {
                on.push(site.clone());
            }
            self.store.update(cx, |s, cx| s.set_sites(&e.pkg, on, cx));
        }
        if !installed {
            let (lang, store) = (self.lang.clone(), self.store.clone());
            self.registry.update(cx, |r, cx| r.install_in(e.clone(), lang, store, cx));
        }
    }

    fn remove(&mut self, e: &Ext, cx: &mut Context<Self>) {
        if let Some(site) = &e.site {
            let mut on = self.store.read(cx).sites(&e.pkg).cloned().unwrap_or_else(|| e.sites.clone());
            on.retain(|s| s != site);
            if !on.is_empty() {
                let removed_ids: Vec<String> = self
                    .registry
                    .read(cx)
                    .sources
                    .iter()
                    .filter(|s| s.pkg == e.pkg && extensions::site_of(&s.name) == *site)
                    .map(|s| s.id.clone())
                    .collect();
                self.store.update(cx, |s, cx| {
                    s.set_sites(&e.pkg, on, cx);
                    s.edit_prefs(cx, |p| prune_source_prefs(p, &removed_ids));
                });
                return;
            }
        }
        let pkg = e.pkg.clone();
        let removed_ids: Vec<String> = self
            .registry
            .read(cx)
            .sources
            .iter()
            .filter(|s| s.pkg == pkg)
            .map(|s| s.id.clone())
            .collect();
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.pinned.retain(|x| x != &pkg);
                p.trusted_extensions.retain(|x| x != &pkg);
                prune_source_prefs(p, &removed_ids);
            });
        });
        self.registry.update(cx, |r, cx| r.uninstall(&pkg, cx));
    }

    fn icon(&mut self, e: &Ext, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let resolved = self
            .registry
            .read(cx)
            .icon_url(&e.pkg)
            .filter(|u| extensions::is_http_url(u))
            .map(str::to_string)
            .or_else(|| (!e.icon_url.is_empty() && extensions::is_http_url(&e.icon_url)).then(|| e.icon_url.clone()));
        let image = self
            .icons
            .get(&self.cache, Some(Fetch::Icon), resolved.as_deref(), |c: &mut Catalog| &mut c.icons, cx);
        let r_ic = crate::design::resolved();
        div()
            .size(u(size))
            .flex_none()
            .rounded(u(r_ic.radii.ctrl))
            .overflow_hidden()
            .bg(rgb(theme::bg()))
            .when(r_ic.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_ic))
            })
            .flex()
            .items_center()
            .justify_center()
            .text_size(u((size * 0.44).max(10.)))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(theme::muted()))
            .map(|d| match image {
                Some(image) => d.child(img(image).size_full().object_fit(ObjectFit::Cover)),
                None => d.child(e.name.chars().next().unwrap_or('?').to_uppercase().to_string()),
            })
            .into_any_element()
    }

    fn updates(&self, cx: &Context<Self>) -> (Vec<Ext>, usize) {
        let registry = self.registry.read(cx);
        let mut seen = HashSet::new();
        let (mut todo, mut running) = (vec![], 0);
        for e in &self.installed {
            if !registry.is_update_for(e) || !seen.insert(e.pkg.as_str()) {
                continue;
            }
            if registry.busy.contains(&e.pkg) {
                running += 1;
            } else {
                todo.push(e.clone());
            }
        }
        (todo, running)
    }

    fn update_all_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (todo, running) = self.updates(cx);
        if !todo.is_empty() {
            Some(
                crate::ui::action_button_compact(
                    "update-all",
                    if running > 0 {
                        format!("Update remaining ({}) · {running} running", todo.len())
                    } else {
                        format!("Update all ({})", todo.len())
                    },
                    crate::ui::ButtonTone::Primary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let (todo, _) = this.updates(cx);
                    this.registry.update(cx, |r, cx| {
                        for e in todo {
                            if r.is_update_for(&e) {
                                r.install(e, cx);
                            }
                        }
                    });
                }))
                .into_any_element(),
            )
        } else if running > 0 {
            Some(
                crate::ui::action_button_compact("update-all", "Updating…", crate::ui::ButtonTone::Secondary)
                    .opacity(0.6)
                    .into_any_element(),
            )
        } else {
            None
        }
    }

    fn installed_card(&mut self, i: usize, sec: &'static str, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let r = crate::design::resolved();
        let variant = r.families.extensions;
        let e = self.installed[i].clone();
        let icon_sz = match variant {
            Variant::C => 20.,
            Variant::D => 26.,
            Variant::A => 32.,
            Variant::B | Variant::Current => 40.,
        };
        let icon = self.icon(&e, icon_sz, cx);
        let rk = row_key(&e);
        let id_prefix = format!("{sec}-{rk}");
        let (
            multi,
            error,
            health,
            testing,
            has_update,
            have,
            busy,
            trusted,
            has_sources,
            primary_source,
            nsfw_flag,
            mixed_flag,
        ) = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            let langs = registry.languages(&e.pkg);
            let multi = langs.len() > 1;
            let error = registry
                .errors
                .get(&e.pkg)
                .map(|err| format!("Couldn't load: {}", err.lines().next().unwrap_or(err)));
            let health = registry.pkg_health(&e.pkg, e.site.as_deref());
            let testing = registry.pkg_is_testing(&e.pkg, e.site.as_deref());
            let has_update = registry.is_update_for(&e);
            let have = registry.versions.get(&e.pkg).cloned().unwrap_or_else(|| e.version.clone());
            let busy = registry.busy.contains(&e.pkg);
            let trusted = crate::registry::is_source_trusted(registry, store, &e.pkg);
            let has_sources = registry.sources.iter().any(|s| s.pkg == e.pkg);
            let primary_source = primary_source_for_ext(registry, store, &e, self.lang.as_deref());
            let (nsfw_flag, mixed_flag) = pkg_nsfw_flags(registry, store, &e);
            (
                multi,
                error,
                health,
                testing,
                has_update,
                have,
                busy,
                trusted,
                has_sources,
                primary_source,
                nsfw_flag,
                mixed_flag,
            )
        };
        let health_tip: SharedString = crate::ui::health_tooltip(&health).into();
        let health_pill = health_pill_for_state(&health);
        let store_tag = repo_tag(self.store.read(cx).repos(), &e.repo_url, &e.key);
        let ver_text = if have.is_empty() {
            if has_update {
                format!("Update to {}", e.version)
            } else {
                "unknown version".to_string()
            }
        } else if has_update {
            format!("v{have} → {}", e.version)
        } else {
            format!("v{have}")
        };
        let lang_display = if multi {
            "Multi".to_string()
        } else {
            format_langs(&e.langs)
        };
        let first_lang_filter = (!multi && e.langs.len() == 1 && e.langs[0] != "all")
            .then(|| e.langs[0].clone());
        let meta_tail = match &store_tag {
            Some(t) => format!("{ver_text} {t}"),
            None => ver_text.clone(),
        };
        let meta = if lang_display.is_empty() {
            meta_tail.clone()
        } else {
            format!("{lang_display} · {meta_tail}")
        };

        let update = has_update.then(|| {
            let id = SharedString::from(format!("{id_prefix}-up"));
            if busy {
                crate::ui::action_button_compact(id, "Updating…", crate::ui::ButtonTone::Secondary).opacity(0.6)
            } else {
                let ext = e.clone();
                let tone = if variant == Variant::Current {
                    crate::ui::ButtonTone::Secondary
                } else {
                    crate::ui::ButtonTone::Primary
                };
                crate::ui::action_button_compact(id, "Update", tone)
                    .on_click(cx.listener(move |this, _, _, cx| this.registry.update(cx, |r, cx| r.install(ext.clone(), cx))))
            }
        });
        let browse_btn = primary_source.clone().map(|sid| {
            let id = SharedString::from(format!("{id_prefix}-browse"));
            crate::ui::action_button_compact(id, "Browse", crate::ui::ButtonTone::Secondary)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(BrowseSource(sid.clone()))))
        });
        let test_btn = primary_source.clone().map(|sid| {
            let id = SharedString::from(format!("{id_prefix}-test"));
            if testing {
                crate::ui::action_button_compact(id, "Testing…", crate::ui::ButtonTone::Secondary).opacity(0.6)
            } else {
                crate::ui::action_button_compact(id, "Test", crate::ui::ButtonTone::Secondary)
                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Test source filters, popular, latest, and pages".into())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.registry.update(cx, |r, cx| r.test_source(sid.clone(), cx));
                    }))
            }
        });
        let (pkg_settings, site_settings) = (e.pkg.clone(), e.site.clone());
        let settings = has_sources.then(|| {
            let label = "Settings";
            crate::ui::action_button_compact(
                SharedString::from(format!("{id_prefix}-set")),
                label,
                crate::ui::ButtonTone::Secondary,
            )
            .tooltip(|_, cx| cx.new(|_| crate::Tip("Extension settings".into())).into())
            .on_click(cx.listener(move |this, _, _, cx| this.open_settings(&pkg_settings, site_settings.as_deref(), cx)))
        });
        let pinned = self.store.read(cx).prefs().pinned.contains(&e.pkg);
        let pkg_pin = e.pkg.clone();
        let pin = div()
            .id(SharedString::from(format!("{id_prefix}-pin")))
            .flex_none()
            .size(u(24.))
            .rounded(u(crate::ui::button_radius(&r, 24.)))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(
                gpui::svg()
                    .path("icons/pin.svg")
                    .size(u(13.))
                    .text_color(rgb(if pinned { theme::accent_text() } else { theme::faint() })),
            )
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(if pinned { "Unpin" } else { "Pin to top" }.into())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.toggle_pin(&pkg_pin)))
            }));
        let row = e.clone();
        let arm_key = format!("ext:{id_prefix}");
        let arm_key_rm = arm_key.clone();
        let armed = self.confirm_rm.as_deref() == Some(arm_key.as_str());
        let remove = crate::ui::confirm_button_compact(
            SharedString::from(format!("{id_prefix}-rm")),
            "Remove",
            "Confirm?",
            armed,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.confirm_rm.as_deref() != Some(arm_key_rm.as_str()) {
                this.arm_confirm(arm_key_rm.clone(), cx);
                return;
            }
            this.clear_confirm();
            this.remove(&row, cx);
        }));

        let name_tip: SharedString = e.name.clone().into();
        let dot_el = div()
            .id(SharedString::from(format!("{id_prefix}-dot")))
            .flex_none()
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(health_tip.clone())).into())
            .child(crate::ui::health_dot_state(&health));
        let health_pill_el = health_pill.map(|(txt, tone)| {
            let tip: SharedString = crate::ui::health_tooltip(&health).into();
            div()
                .id(SharedString::from(format!("{id_prefix}-hp")))
                .flex_none()
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                .child(crate::ui::status_pill(txt, tone))
        });

        let row_hover_border = if r.edge_style == crate::design::EdgeStyle::PureWash {
            rgb(theme::line())
        } else {
            theme::rim_strong()
        };
        let row_solid = r.edge_style == crate::design::EdgeStyle::SolidFill;
        let show_pills = variant != Variant::C;
        let menu_key = format!("{id_prefix}-more");
        let menu_open = self.row_menu.as_deref() == Some(menu_key.as_str());
        let more_btn = Some({
            let mk = menu_key.clone();
            let mk_close = menu_key.clone();
            let ext_rm = e.clone();
            let arm_rm = arm_key.clone();
            let armed_m = self.confirm_rm.as_deref() == Some(arm_rm.as_str());
            let sid_test = primary_source.clone();
            let (pkg_s, site_s) = (e.pkg.clone(), e.site.clone());
            let pkg_p = e.pkg.clone();
            let is_pinned = pinned;
            let show_secondary_browse = has_update && primary_source.is_some();
            let sid_browse = primary_source.clone();
            div()
                .relative()
                .child(
                    crate::ui::icon_button_compact(
                        SharedString::from(format!("{id_prefix}-more-btn")),
                        "icons/more.svg",
                        crate::ui::ButtonTone::Secondary,
                        crate::ui::ControlState::Normal,
                    )
                    .tooltip(|_, cx| cx.new(|_| crate::Tip("More actions".into())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.row_menu = if this.row_menu.as_deref() == Some(mk.as_str()) {
                            None
                        } else {
                            Some(mk.clone())
                        };
                        cx.notify();
                    })),
                )
                .when(menu_open, |d| {
                    let is_cd = matches!(variant, Variant::C | Variant::D);
                    let menu = crate::ui::context_menu_shell(SharedString::from(format!("{id_prefix}-menu")))
                        .w(u(180.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when_some(sid_browse.filter(|_| show_secondary_browse), |m, sid| {
                            m.child(
                                crate::ui::context_menu_item(
                                    SharedString::from(format!("{id_prefix}-m-browse")),
                                    Some("icons/browse.svg"),
                                    "Browse",
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row_menu = None;
                                    cx.emit(BrowseSource(sid.clone()));
                                })),
                            )
                        })
                        .when_some(sid_test, |m, sid| {
                            m.child(
                                crate::ui::context_menu_item(
                                    SharedString::from(format!("{id_prefix}-m-test")),
                                    Some("icons/refresh.svg"),
                                    if testing { "Testing…" } else { "Test" },
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row_menu = None;
                                    if !testing {
                                        this.registry.update(cx, |r, cx| r.test_source(sid.clone(), cx));
                                    }
                                })),
                            )
                        })
                        .when(has_sources, |m| {
                            m.child(
                                crate::ui::context_menu_item(
                                    SharedString::from(format!("{id_prefix}-m-set")),
                                    Some("icons/settings.svg"),
                                    "Settings",
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row_menu = None;
                                    this.open_settings(&pkg_s, site_s.as_deref(), cx);
                                })),
                            )
                        })
                        .when(is_cd, |m| {
                            m.child(
                                crate::ui::context_menu_item(
                                    SharedString::from(format!("{id_prefix}-m-pin")),
                                    Some("icons/pin.svg"),
                                    if is_pinned { "Unpin" } else { "Pin to top" },
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.row_menu = None;
                                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.toggle_pin(&pkg_p)));
                                })),
                            )
                        })
                        .child(if armed_m {
                            crate::ui::context_menu_item_armed(
                                SharedString::from(format!("{id_prefix}-m-rm")),
                                Some("icons/trash.svg"),
                                "Confirm remove?",
                            )
                        } else {
                            crate::ui::context_menu_item(
                                SharedString::from(format!("{id_prefix}-m-rm")),
                                Some("icons/trash.svg"),
                                "Remove",
                                None,
                                true,
                            )
                        }
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_rm.as_deref() != Some(arm_rm.as_str()) {
                                this.arm_confirm(arm_rm.clone(), cx);
                                return;
                            }
                            if this.row_menu.as_deref() == Some(mk_close.as_str()) {
                                this.row_menu = None;
                            }
                            this.clear_confirm();
                            this.remove(&ext_rm, cx);
                        })));
                    d.child(
                        div()
                            .absolute()
                            .top(u(34.))
                            .right_0()
                            .child(
                                gpui::deferred(
                                    gpui::anchored()
                                        .anchor(gpui::Anchor::TopRight)
                                        .snap_to_window_with_margin(u(8.))
                                        .child(menu),
                                )
                                .with_priority(4),
                            ),
                    )
                })
        });

        match variant {
            // Compact scannable row list (`15+` visible) matching PDF p.11 `#20 D` and `#20 C`.
            Variant::C | Variant::D => {
                let name_el = div()
                    .id(SharedString::from(format!("{id_prefix}-name")))
                    .min_w_0()
                    .truncate()
                    .text_size(u(if variant == Variant::C { 12.5 } else { 13.5 }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme::text()))
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                    .child(e.name.clone());
                let meta_el = {
                    let meta_tip: SharedString = meta.clone().into();
                    let lang_tip = first_lang_filter
                        .as_ref()
                        .map(|lc| SharedString::from(format!("Filter by {}", crate::registry::lang_label(lc))));
                    let l_click = first_lang_filter.clone();
                    div()
                        .id(SharedString::from(format!("{id_prefix}-meta")))
                        .flex_shrink(1.)
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .font_family(crate::fonts::mono())
                        .text_size(u(11.))
                        .text_color(rgb(if has_update { theme::body() } else { theme::faint() }))
                        .when_some(l_click, |d, lc| {
                            let tip = lang_tip.unwrap_or_else(|| meta_tip.clone());
                            d.child(
                                div()
                                    .id(SharedString::from(format!("{id_prefix}-lang")))
                                    .flex_none()
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(rgb(theme::accent_text())))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.clear_confirm();
                                        this.lang = if this.lang.as_deref() == Some(lc.as_str()) {
                                            None
                                        } else {
                                            Some(lc.clone())
                                        };
                                        cx.notify();
                                    }))
                                    .child(lang_display.clone()),
                            )
                        })
                        .when(first_lang_filter.is_some() && (variant != Variant::C || has_update), |d| {
                            d.child(div().flex_none().child("·")).child(
                                div()
                                    .id(SharedString::from(format!("{id_prefix}-meta-tail")))
                                    .min_w_0()
                                    .truncate()
                                    .tooltip({
                                        let tip = meta_tip.clone();
                                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                    })
                                    .child(meta_tail.clone()),
                            )
                        })
                        .when(first_lang_filter.is_none(), |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("{id_prefix}-meta-all")))
                                    .min_w_0()
                                    .truncate()
                                    .tooltip({
                                        let tip = meta_tip.clone();
                                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                    })
                                    .child(if variant == Variant::C && !has_update && !lang_display.is_empty() { lang_display.clone() } else { meta.clone() }),
                            )
                        })
                };
                crate::ui::extension_row_shell(has_update, &r)
                    .w(u(self.card_w))
                    .max_w_full()
                    .min_h(u(if variant == Variant::C { 44. } else { 54. }))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .hover(move |s| {
                        let s = s.bg(rgb(theme::hover()));
                        if !row_solid && variant != Variant::C {
                            s.border_color(row_hover_border)
                        } else {
                            s
                        }
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(u(10.))
                                    .child(icon)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(u(2.))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .flex()
                                                    .items_center()
                                                    .gap(u(6.))
                                                    .child(dot_el)
                                                    .child(name_el)
                                                    .when(show_pills && !trusted, |d| {
                                                        d.child(div().flex_none().child(crate::ui::status_pill("Untrusted", crate::ui::StatusTone::Warn)))
                                                    })
                                                    .when(show_pills && nsfw_flag, |d| {
                                                        d.child(div().flex_none().child(crate::ui::status_pill("18+", crate::ui::StatusTone::Danger)))
                                                    })
                                                    .when(show_pills && !nsfw_flag && mixed_flag, |d| {
                                                        d.child(div().flex_none().child(crate::ui::status_pill("Mixed", crate::ui::StatusTone::Warn)))
                                                    })
                                                    .when(show_pills, |d| d.children(health_pill_el)),
                                            )
                                            .when(!meta_display_empty(&meta), |d| d.child(meta_el)),
                                    ),
                            )
                            .child({
                                let _ = (narrow, pin, test_btn, settings, remove);
                                let primary = update.or(browse_btn);
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(u(4.))
                                    .children(primary)
                                    .children(more_btn)
                            }),
                    )
                    .children(error.map(|err| {
                        let err_tip: SharedString = err.clone().into();
                        div()
                            .id(SharedString::from(format!("{id_prefix}-err")))
                            .truncate()
                            .text_size(u(11.))
                            .text_color(rgb(theme::danger_text()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(err_tip.clone())).into())
                            .child(err)
                    }))
                    .into_any_element()
            }
            // Wider card layouts (`Current`, `A`, `B` 2-col grid).
            Variant::Current | Variant::A | Variant::B => {
                let meta_tip: SharedString = meta.clone().into();
                let l_click = first_lang_filter.clone();
                crate::ui::extension_row_shell(has_update, &r)
                    .w(u(self.card_w))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .when(!row_solid, |d| d.hover(move |s| s.border_color(row_hover_border)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(10.))
                            .child(icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(u(2.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(u(6.))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("{id_prefix}-name")))
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                                                    .child(e.name.clone()),
                                            )
                                            .child(dot_el)
                                            .when(variant != Variant::Current && !trusted, |d| {
                                                d.child(div().flex_none().child(crate::ui::status_pill("Untrusted", crate::ui::StatusTone::Warn)))
                                            })
                                            .when(variant != Variant::Current && nsfw_flag, |d| {
                                                d.child(div().flex_none().child(crate::ui::status_pill("18+", crate::ui::StatusTone::Danger)))
                                            })
                                            .when(variant != Variant::Current && !nsfw_flag && mixed_flag, |d| {
                                                d.child(div().flex_none().child(crate::ui::status_pill("Mixed", crate::ui::StatusTone::Warn)))
                                            })
                                            .children(health_pill_el),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("{id_prefix}-meta")))
                                            .truncate()
                                            .font_family(crate::fonts::mono())
                                            .text_size(u(11.5))
                                            .text_color(rgb(if has_update { theme::body() } else { theme::faint() }))
                                            .when(l_click.is_some(), |d| d.cursor_pointer().hover(|s| s.text_color(rgb(theme::accent_text()))))
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone())).into())
                                            .when_some(l_click, |d, lc| {
                                                d.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.lang = if this.lang.as_deref() == Some(lc.as_str()) {
                                                        None
                                                    } else {
                                                        Some(lc.clone())
                                                    };
                                                    cx.notify();
                                                }))
                                            })
                                            .child(meta),
                                    ),
                            )
                            .child(pin),
                    )
                    .children(error.map(|err| {
                        let err_tip: SharedString = err.clone().into();
                        div()
                            .id(SharedString::from(format!("{id_prefix}-err")))
                            .truncate()
                            .text_size(u(11.5))
                            .text_color(rgb(theme::danger_text()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(err_tip.clone())).into())
                            .child(err)
                    }))
                    .child({
                        let _ = (narrow, test_btn, settings, remove);
                        let primary = update.or(browse_btn);
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(u(4.))
                            .children(primary)
                            .children(more_btn)
                    })
                    .into_any_element()
            }
        }
    }

    fn card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let r = crate::design::resolved();
        let variant = r.families.extensions;
        let e = self.available[i].clone();
        let icon_sz = match variant {
            Variant::C => 20.,
            Variant::D => 26.,
            Variant::A => 32.,
            Variant::B | Variant::Current => 40.,
        };
        let icon = self.icon(&e, icon_sz, cx);
        let busy = self.registry.read(cx).busy.contains(&e.pkg);
        // Uninstalled rows check repo signing keys only (sideload trust applies to installed copies).
        let trusted = !e.key.is_empty()
            && self
                .store
                .read(cx)
                .repos()
                .iter()
                .any(|repo| !repo.key.is_empty() && repo.key.eq_ignore_ascii_case(&e.key));
        let ak = avail_key(&e);
        let id = SharedString::from(format!("add-{ak}"));
        let button = if busy {
            crate::ui::action_button_compact(id, "Installing…", crate::ui::ButtonTone::Secondary).opacity(0.6)
        } else {
            let ext = e.clone();
            let tone = if variant == Variant::Current {
                crate::ui::ButtonTone::Secondary
            } else {
                crate::ui::ButtonTone::AccentText
            };
            crate::ui::action_button_compact(id, "Install", tone)
                .on_click(cx.listener(move |this, _, _, cx| this.add(&ext, cx)))
        };
        let lang_display = format_langs(&e.langs);
        let first_lang_filter = (e.langs.len() == 1 && e.langs[0] != "all").then(|| e.langs[0].clone());
        let label_tail = match repo_tag(self.store.read(cx).repos(), &e.repo_url, &e.key) {
            Some(t) => format!("v{} · {t}", e.version),
            None => format!("v{}", e.version),
        };
        let label = if lang_display.is_empty() {
            label_tail.clone()
        } else {
            format!("{lang_display} · {label_tail}")
        };
        let name_tip: SharedString = e.name.clone().into();
        let label_tip: SharedString = label.clone().into();
        let row_solid = r.edge_style == crate::design::EdgeStyle::SolidFill;
        let row_hover_border = if r.edge_style == crate::design::EdgeStyle::PureWash {
            rgb(theme::line())
        } else {
            theme::rim_strong()
        };

        if matches!(variant, Variant::B | Variant::D) {
            return crate::ui::extension_row_shell(false, &r)
                .w(u(self.card_w))
                .max_w_full()
                .flex()
                .flex_col()
                .gap(u(10.))
                .hover(move |s| {
                    let s = s.bg(rgb(theme::hover()));
                    if !row_solid {
                        s.border_color(row_hover_border)
                    } else {
                        s
                    }
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(icon)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("avail-name-{ak}")))
                                                .min_w_0()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                                                .child(e.name.clone()),
                                        )
                                        .when(!trusted, |d| d.child(crate::ui::status_pill("Untrusted", crate::ui::StatusTone::Warn)))
                                        .when(e.nsfw, |d| d.child(crate::ui::status_pill("18+", crate::ui::StatusTone::Danger)))
                                        .when(!e.nsfw && e.mixed, |d| d.child(crate::ui::status_pill("Mixed", crate::ui::StatusTone::Warn))),
                                )
                                .child({
                                    let l_click = first_lang_filter.clone();
                                    let lang_tip = l_click.as_ref().map(|lc| SharedString::from(format!("Filter by {}", crate::registry::lang_label(lc))));
                                    div()
                                        .id(SharedString::from(format!("avail-meta-{ak}")))
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .gap(u(4.))
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(11.))
                                        .text_color(rgb(theme::faint()))
                                        .when_some(l_click, |d, lc| {
                                            let tip = lang_tip.unwrap_or_else(|| label_tip.clone());
                                            d.child(
                                                div()
                                                    .id(SharedString::from(format!("avail-lang-{ak}")))
                                                    .flex_none()
                                                    .cursor_pointer()
                                                    .hover(|s| s.text_color(rgb(theme::accent_text())))
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.clear_confirm();
                                                        this.lang = if this.lang.as_deref() == Some(lc.as_str()) {
                                                            None
                                                        } else {
                                                            Some(lc.clone())
                                                        };
                                                        cx.notify();
                                                    }))
                                                    .child(lang_display.clone()),
                                            )
                                            .child(div().flex_none().child("·"))
                                            .child(div().min_w_0().truncate().child(label_tail.clone()))
                                        })
                                        .when(first_lang_filter.is_none(), |d| {
                                            d.child(
                                                div()
                                                    .id(SharedString::from(format!("avail-meta-all-{ak}")))
                                                    .min_w_0()
                                                    .truncate()
                                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(label_tip.clone())).into())
                                                    .child(label.clone()),
                                            )
                                        })
                                }),
                        ),
                )
                .child(div().flex().justify_end().child(button))
                .into_any_element();
        }

        crate::ui::extension_row_shell(false, &r)
            .w(u(self.card_w))
            .max_w_full()
            .min_h(u(match variant {
                Variant::C => 44.,
                Variant::D => 54.,
                _ => 58.,
            }))
            .flex()
            .items_center()
            .gap(u(10.))
            .hover(move |s| {
                let s = s.bg(rgb(theme::hover()));
                if !row_solid && variant != Variant::C {
                    s.border_color(row_hover_border)
                } else {
                    s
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
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .min_w_0()
                            .overflow_hidden()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("avail-name-{ak}")))
                                    .min_w_0()
                                    .truncate()
                                    .text_size(u(if variant == Variant::C { 12.5 } else { 13.5 }))
                                    .font_weight(if variant == Variant::C { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD })
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                                    .child(e.name.clone()),
                            )
                            .when(!trusted || (variant != Variant::C && variant != Variant::Current && (e.nsfw || e.mixed)), |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap(u(4.))
                                        .when(!trusted, |d| d.child(crate::ui::status_pill("Untrusted", crate::ui::StatusTone::Warn)))
                                        .when(variant != Variant::C && variant != Variant::Current && e.nsfw, |d| d.child(crate::ui::status_pill("18+", crate::ui::StatusTone::Danger)))
                                        .when(variant != Variant::C && variant != Variant::Current && !e.nsfw && e.mixed, |d| d.child(crate::ui::status_pill("Mixed", crate::ui::StatusTone::Warn))),
                                )
                            }),
                    )
                    .child({
                        let l_click = first_lang_filter.clone();
                        let lang_tip = l_click.as_ref().map(|lc| SharedString::from(format!("Filter by {}", crate::registry::lang_label(lc))));
                        div()
                            .id(SharedString::from(format!("avail-meta-{ak}")))
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .font_family(crate::fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::faint()))
                            .when_some(l_click, |d, lc| {
                                let tip = lang_tip.unwrap_or_else(|| label_tip.clone());
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("avail-lang-{ak}")))
                                        .flex_none()
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(rgb(theme::accent_text())))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.clear_confirm();
                                            this.lang = if this.lang.as_deref() == Some(lc.as_str()) {
                                                None
                                            } else {
                                                Some(lc.clone())
                                            };
                                            cx.notify();
                                        }))
                                        .child(lang_display.clone()),
                                )
                            })
                            .when(first_lang_filter.is_some() && variant != Variant::C, |d| {
                                d.child(div().flex_none().child("·")).child(
                                    div()
                                        .id(SharedString::from(format!("avail-meta-tail-{ak}")))
                                        .min_w_0()
                                        .truncate()
                                        .tooltip({
                                            let tip = label_tip.clone();
                                            move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                        })
                                        .child(label_tail.clone()),
                                )
                            })
                            .when(first_lang_filter.is_none(), |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("avail-meta-all-{ak}")))
                                        .min_w_0()
                                        .truncate()
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(label_tip.clone())).into())
                                        .child(if variant == Variant::C { lang_display } else { label }),
                                )
                            })
                    }),
            )
            .child(button)
            .into_any_element()
    }

    fn item(&mut self, ix: usize, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let variant = crate::design::resolved().families.extensions;
        let row_gap = ext_row_gap(variant);
        match self.items.get(ix).cloned() {
            Some(Item::Label(section)) => {
                let (name, count, open) = match section {
                    Section::Updates => {
                        let reg = self.registry.read(cx);
                        ("UPDATES", update_count_unique(reg, &self.installed), self.updates_open)
                    }
                    Section::Installed => ("INSTALLED", self.installed.len(), self.installed_open),
                    Section::Available => ("AVAILABLE", self.available.len(), self.available_open),
                };
                let button = matches!(section, Section::Updates)
                    .then(|| self.update_all_button(cx))
                    .flatten();
                div()
                    .w_full()
                    .px(u(PAD))
                    .pt(u(if matches!(variant, Variant::C | Variant::D) { 10. } else { 20. }))
                    .pb(u(if matches!(variant, Variant::C | Variant::D) { 4. } else { 8. }))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .id(name)
                            .h(u(28.))
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .cursor_pointer()
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .flex_none()
                                    .size(u(14.))
                                    .text_color(rgb(theme::faint()))
                                    .when(!open, |d| {
                                        d.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                            -std::f32::consts::FRAC_PI_2,
                                        )))
                                    }),
                            )
                            .child(crate::ui::section_label(name, Some(count)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                match section {
                                    Section::Updates => this.updates_open = !this.updates_open,
                                    Section::Installed => this.installed_open = !this.installed_open,
                                    Section::Available => this.available_open = !this.available_open,
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .children(button)
                    .into_any_element()
            }
            Some(Item::UpdateRow(idxs)) => {
                let cards: Vec<AnyElement> = idxs.into_iter().map(|i| self.installed_card(i, "up", narrow, cx)).collect();
                div().flex().gap(u(GAP)).px(u(PAD)).pb(u(row_gap)).children(cards).into_any_element()
            }
            Some(Item::InstalledRow(start, end)) => {
                let cards: Vec<AnyElement> = (start..end).map(|i| self.installed_card(i, "inst", narrow, cx)).collect();
                div().flex().gap(u(GAP)).px(u(PAD)).pb(u(row_gap)).children(cards).into_any_element()
            }
            Some(Item::Row(r)) => {
                let cards: Vec<AnyElement> = (r * self.cols..((r + 1) * self.cols).min(self.available.len()))
                    .map(|i| self.card(i, cx))
                    .collect();
                div().flex().gap(u(GAP)).px(u(PAD)).pb(u(row_gap)).children(cards).into_any_element()
            }
            Some(Item::Empty) => {
                if self.store.read(cx).repos().is_empty() {
                    let body = format!(
                        "Add an extension repo in the Repos tab to browse and install sources. {} doesn't bundle any by default.",
                        crate::ui::APP_NAME
                    );
                    let cta = crate::ui::action_button_compact("ext-open-repos", "Open Repos", crate::ui::ButtonTone::Primary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_confirm();
                            this.tabs.pick(1);
                            cx.notify();
                        }))
                        .into_any_element();
                    div()
                        .px(u(PAD))
                        .child(crate::ui::empty_state("icons/archive.svg", "No extension repos added", body, Some(cta)))
                        .into_any_element()
                } else {
                    div()
                        .px(u(PAD))
                        .child(crate::ui::empty_state(
                            "icons/search.svg",
                            "No matching extensions",
                            "Try adjusting your search or language filters.",
                            Some(
                                crate::ui::action_button_compact("ext-clear-filters", "Clear filters", crate::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_confirm();
                                        this.lang = None;
                                        this.search_query.clear();
                                        this.search.update(cx, |i, cx| {
                                            i.clear_on_escape = false;
                                            i.set_text(String::new(), cx);
                                            i.focus(window, cx);
                                        });
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            ),
                        ))
                        .into_any_element()
                }
            }
            None => div().into_any_element(),
        }
    }
}

pub fn chip(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> gpui::Stateful<gpui::Div> {
    crate::ui::filter_chip(id, label, on)
}

impl Render for Catalog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let variant = crate::design::resolved().families.extensions;
        let query = self.search.read(cx).text.trim().to_lowercase();
        let index_opt = self.registry.read(cx).index.clone();
        let next_key = index_opt.as_ref().map(|idx| (Arc::as_ptr(idx) as usize, idx.len()));
        if self.index_key != next_key {
            self.index_key = next_key;
            self.data_gen += 1;
            if let Some(index) = index_opt.as_deref() {
                self.index_len = index.len();
                self.expanded = index.iter().flat_map(Ext::rows).collect();
                self.known_pkgs = index.iter().map(|e| e.pkg.clone()).collect();
                let mut counts: HashMap<String, usize> = HashMap::new();
                for l in index.iter().flat_map(|e| e.langs.iter()) {
                    *counts.entry(l.to_ascii_lowercase()).or_default() += 1;
                }
                let mut langs: Vec<(String, usize)> = counts.into_iter().collect();
                langs.sort_by(|(a, na), (b, nb)| {
                    crate::registry::lang_sort_key(a)
                        .cmp(&crate::registry::lang_sort_key(b))
                        .then_with(|| nb.cmp(na))
                });
                self.top_langs = langs.into_iter().map(|(l, _)| l).collect();
                if let Some(sel) = &self.lang
                    && !self.top_langs.is_empty()
                    && !self.top_langs.iter().any(|l| l == sel)
                {
                    self.lang = None;
                }
            } else {
                self.index_len = 0;
                self.expanded.clear();
                self.known_pkgs.clear();
                self.top_langs.clear();
            }
        }
        let (nsfw_pref, nsfw_locked) = {
            let store = self.store.read(cx);
            let flags = store.prefs().nsfw;
            (store.prefs().catalog_show_nsfw, flags.get(crate::store::Area::Extensions))
        };
        let nsfw = if nsfw_locked { false } else { nsfw_pref };
        let list_key = (self.data_gen, query.clone(), self.lang.clone(), nsfw);
        if self.built_list.as_ref() != Some(&list_key) {
            let query = &list_key.1;
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            let flags = store.prefs().nsfw;
            let (hide, mixed) = (flags.get(crate::store::Area::Extensions), flags.mixed);
            let is_flagged = |e: &Ext| {
                let (e_nsfw, e_mixed) = pkg_nsfw_flags(registry, store, e);
                hide && (e_nsfw || (mixed && e_mixed))
            };
            let is_on = |r: &Ext| {
                registry.installed.contains(&r.pkg)
                    && r.site.as_ref().is_none_or(|s| store.sites(&r.pkg).is_none_or(|on| on.contains(s)))
            };
            let matches = |e: &Ext| {
                let (e_nsfw, e_mixed) = pkg_nsfw_flags(registry, store, e);
                let lang_ok = list_key
                    .2
                    .as_ref()
                    .is_none_or(|l| e.langs.iter().any(|x| x.eq_ignore_ascii_case(l) || x.eq_ignore_ascii_case("all")));
                let nsfw_ok = if hide {
                    !(e_nsfw || (mixed && e_mixed))
                } else {
                    list_key.3 || !e_nsfw
                };
                (query.is_empty() || e.name.to_lowercase().contains(query)) && lang_ok && nsfw_ok
            };
            let mut installed_slot: HashMap<(String, Option<String>), usize> = HashMap::new();
            let mut seen_avail_rows: HashSet<(String, Option<String>, String)> = HashSet::new();
            let mut matched_installed_pkgs: HashSet<String> = HashSet::new();
            let mut known_origin_pkgs: HashSet<String> = HashSet::new();
            self.installed.clear();
            self.available.clear();
            for r in &self.expanded {
                if registry.installed.contains(&r.pkg) {
                    let origin = registry.origins.get(&r.pkg).map(String::as_str);
                    // Strict store-locking: hide entries from non-originating repos once a pkg is installed.
                    if origin.is_some_and(|o| !extensions::same_repo_url(o, &r.repo_url)) {
                        continue;
                    }
                    known_origin_pkgs.insert(r.pkg.clone());
                    if is_on(r) {
                        let key = (r.pkg.clone(), r.site.clone());
                        if let Some(&idx) = installed_slot.get(&key) {
                            // Legacy `origin == None` across mirrors: keep the highest eligible update entry.
                            let cur_is_up = registry.is_update_for(&self.installed[idx]);
                            let new_is_up = registry.is_update_for(r);
                            if (new_is_up && !cur_is_up)
                                || (new_is_up && cur_is_up && extensions::is_newer_version(&r.version, &self.installed[idx].version))
                            {
                                self.installed[idx] = r.clone();
                            }
                        } else {
                            matched_installed_pkgs.insert(r.pkg.clone());
                            // Always keep extensions with load errors visible so the user can inspect/remove them.
                            if !is_flagged(r) || registry.errors.contains_key(&r.pkg) {
                                installed_slot.insert(key, self.installed.len());
                                self.installed.push(r.clone());
                            }
                        }
                    } else if matches(r) && !registry.errors.contains_key(&r.pkg) && seen_avail_rows.insert((r.pkg.clone(), r.site.clone(), r.repo_url.clone())) {
                        self.available.push(r.clone());
                    }
                } else if matches(r) && !registry.errors.contains_key(&r.pkg) && seen_avail_rows.insert((r.pkg.clone(), r.site.clone(), r.repo_url.clone())) {
                    self.available.push(r.clone());
                }
            }
            // Include installed orphans AND startup-failed packages so users can see errors and uninstall them.
            let mut orphans: Vec<String> = registry
                .installed
                .iter()
                .filter(|p| {
                    !matched_installed_pkgs.contains(*p)
                        && !known_origin_pkgs.contains(*p)
                        && (!self.known_pkgs.contains(*p) || registry.origins.contains_key(*p))
                })
                .cloned()
                .collect();
            for err_pkg in registry.errors.keys() {
                if !matched_installed_pkgs.contains(err_pkg) && !orphans.contains(err_pkg) {
                    orphans.push(err_pkg.clone());
                }
            }
            orphans.sort();
            for pkg in orphans {
                let idx_match = self.expanded.iter().find(|e| e.pkg == pkg);
                let name = registry
                    .sources
                    .iter()
                    .find(|s| s.pkg == pkg)
                    .map(|s| s.name.clone())
                    .or_else(|| idx_match.map(|e| e.name.clone()))
                    .unwrap_or_else(|| pkg.rsplit('.').next().unwrap_or(&pkg).to_string());
                let langs = {
                    let l = registry.languages(&pkg);
                    if l.is_empty() {
                        idx_match.map(|e| e.langs.clone()).unwrap_or_default()
                    } else {
                        l
                    }
                };
                let icon_url = registry
                    .icons
                    .get(&pkg)
                    .cloned()
                    .or_else(|| idx_match.map(|e| e.icon_url.clone()))
                    .unwrap_or_default();
                let mut ext = Ext::orphan(
                    &pkg,
                    &name,
                    registry.versions.get(&pkg).map_or("", |v| v.as_str()),
                    langs,
                    icon_url,
                );
                if let Some(m) = idx_match {
                    ext.nsfw = m.nsfw;
                    ext.mixed = m.mixed;
                }
                let (e_nsfw, e_mixed) = pkg_nsfw_flags(registry, store, &ext);
                ext.nsfw = e_nsfw;
                ext.mixed = e_mixed;
                if !is_flagged(&ext) || registry.errors.contains_key(&pkg) {
                    self.installed.push(ext);
                }
            }
            // Same order as the sidebar, and extensions it doesn't list go last
            let pins = &store.prefs().pinned;
            let order: Vec<String> = registry.browsable(store).into_iter().map(|s| s.pkg).collect();
            self.installed
                .sort_by_key(|e| (!pins.contains(&e.pkg), order.iter().position(|p| *p == e.pkg).unwrap_or(usize::MAX)));
            self.built_list = Some(list_key);
        }

        (self.cols, self.card_w) = ext_grid_layout(variant, crate::content_width(window));
        let filter_key = (query.clone(), self.lang.clone(), nsfw);
        let filter_changed = self.filter_key_seen.as_ref() != Some(&filter_key);
        let layout_changed = self.zoom_seen != crate::zoom()
            || self.variant_seen != variant
            || self.cols_seen != self.cols;

        let mut items = vec![];
        let update_idxs: Vec<usize> = {
            let reg = self.registry.read(cx);
            let mut seen = HashSet::new();
            self.installed
                .iter()
                .enumerate()
                .filter(|(_, e)| reg.is_update_for(e) && seen.insert(e.pkg.as_str()))
                .map(|(i, _)| i)
                .collect()
        };
        if !update_idxs.is_empty() {
            items.push(Item::Label(Section::Updates));
            if self.updates_open {
                for chunk in update_idxs.chunks(self.cols) {
                    items.push(Item::UpdateRow(chunk.to_vec()));
                }
            }
        }
        if !self.installed.is_empty() {
            items.push(Item::Label(Section::Installed));
            if self.installed_open {
                let total = self.installed.len();
                for start in (0..total).step_by(self.cols) {
                    items.push(Item::InstalledRow(start, (start + self.cols).min(total)));
                }
            }
        }
        items.push(Item::Label(Section::Available));
        if self.available_open {
            if self.available.is_empty() {
                items.push(Item::Empty);
            }
            items.extend((0..self.available.len().div_ceil(self.cols)).map(Item::Row));
        }

        let est_h = u(ext_row_height_estimate(variant));
        if filter_changed {
            self.list.reset_with_uniform_height(items.len(), est_h);
            self.filter_key_seen = Some(filter_key);
            self.zoom_seen = crate::zoom();
            self.variant_seen = variant;
            self.cols_seen = self.cols;
        } else if layout_changed {
            self.list.reset_with_uniform_height(items.len(), est_h);
            self.zoom_seen = crate::zoom();
            self.variant_seen = variant;
            self.cols_seen = self.cols;
        } else {
            let old_len = self.list.item_count();
            let new_len = items.len();
            if new_len > old_len {
                self.list.splice(old_len..old_len, new_len - old_len);
                self.list.remeasure();
            } else if new_len < old_len {
                self.list.splice(new_len..old_len, 0);
                self.list.remeasure();
            }
        }
        self.items = items;

        let logical_w = crate::content_width(window) / crate::zoom().max(0.1);
        let narrow = logical_w < 900.;
        let lang = self.lang.clone();
        let top = &self.top_langs;
        let lang_q = self.lang_search.read(cx).text.trim().to_lowercase();
        let filtered_dropdown_langs: Vec<(Option<String>, String)> = std::iter::once((None, "All languages".to_string()))
            .chain(top.iter().map(|l| (Some(l.clone()), crate::registry::lang_label(l))))
            .filter(|(code, lbl)| lang_q.is_empty() || lbl.to_lowercase().contains(&lang_q) || code.as_deref().is_some_and(|c| c.to_lowercase().contains(&lang_q)))
            .collect();
        let lang_menu_active = self.lang_menu_idx.min(filtered_dropdown_langs.len().saturating_sub(1));
        let lang_dd_kbd = filtered_dropdown_langs.clone();
        let visible_langs: Vec<String> = if self.langs_expanded || top.len() <= LANG_COLLAPSED_COUNT {
            top.clone()
        } else {
            let mut v: Vec<String> = top.iter().take(LANG_COLLAPSED_COUNT).cloned().collect();
            if let Some(sel) = &lang
                && !v.iter().any(|x| x == sel)
            {
                v.push(sel.clone());
            }
            v
        };
        let hidden_lang_count = if self.langs_expanded {
            0
        } else {
            top.len().saturating_sub(LANG_COLLAPSED_COUNT)
        };

        let repos = self.store.read(cx).repos().len();
        let filtered_avail = !query.is_empty() || self.lang.is_some() || !nsfw;
        let note = match repos {
            0 => "no repos yet".into(),
            1 if filtered_avail => format!(
                "{} of {} available in 1 repo",
                crate::stats::fmt_num(self.available.len() as u64),
                crate::stats::fmt_num(self.index_len as u64),
            ),
            1 => format!("{} available in 1 repo", crate::stats::fmt_num(self.index_len as u64)),
            n if filtered_avail => format!(
                "{} of {} available in {n} repos",
                crate::stats::fmt_num(self.available.len() as u64),
                crate::stats::fmt_num(self.index_len as u64),
            ),
            n => format!("{} available in {n} repos", crate::stats::fmt_num(self.index_len as u64)),
        };
        let this = cx.entity();
        let on_repos = self.tabs.selected == 1;

        let status_msg = {
            let s = self.registry.read(cx).status.clone();
            (!s.is_empty()).then_some(s)
        };
        let body = if on_repos {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("repos-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.repos_scroll)
                        .child(self.repos(cx)),
                )
                .child(crate::scrollbar("catalog-repos", self.repos_scroll.clone()))
                .into_any_element()
        } else {
            let lang_bar: AnyElement = if narrow {
                let r_dd = crate::design::resolved();
                let cur_label = lang
                    .as_deref()
                    .map(crate::registry::lang_label)
                    .unwrap_or_else(|| "All languages".into());
                div()
                    .relative()
                    .child(
                        crate::ui::filter_chip("lang-dropdown-btn", format!("Languages: {cur_label}"), lang.is_some())
                            .gap(u(6.))
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .flex_none()
                                    .size(u(11.))
                                    .text_color(rgb(if lang.is_some() { theme::accent_text() } else { theme::muted() })),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.lang_menu_open = !this.lang_menu_open;
                                this.lang_menu_idx = 0;
                                if this.lang_menu_open {
                                    this.lang_search.update(cx, |i, cx| {
                                        i.clear(cx);
                                        i.focus(window, cx);
                                    });
                                }
                                cx.notify();
                            })),
                    )
                    .when(self.lang_menu_open, |d| {
                        let opts = div()
                            .id("lang-dd-list")
                            .max_h(u(252.))
                            .overflow_y_scroll()
                            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                            .restrict_scroll_to_axis()
                            .track_scroll(&self.lang_menu_scroll)
                            .p(u(4.))
                            .pr(u(4. + crate::ui::dynamic_scroll_gutter(f32::from(self.lang_menu_scroll.max_offset().y))))
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .children(filtered_dropdown_langs.into_iter().enumerate().map(|(oi, (code, label))| {
                                let on = lang == code;
                                let kbd_hi = oi == lang_menu_active;
                                let oid = SharedString::from(format!("lang-dd-{}", code.as_deref().unwrap_or("all")));
                                div()
                                    .id(oid)
                                    .h(u(28.))
                                    .flex()
                                    .items_center()
                                    .px(u(10.))
                                    .rounded(u(r_dd.radii.btn))
                                    .text_size(u(12.5))
                                    .cursor_pointer()
                                    .text_color(rgb(if on { theme::accent_text() } else { theme::body() }))
                                    .when(on || kbd_hi, |el| el.bg(rgb(theme::hover())))
                                    .hover(|s| s.bg(rgb(theme::hover())))
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.clear_confirm();
                                        this.lang = code.clone();
                                        this.lang_menu_open = false;
                                        cx.notify();
                                    }))
                            }));
                        let menu = crate::ui::apply_overlay_rim_stateful(
                            div()
                                .id("lang-dd-menu")
                                .w(u(240.))
                                .rounded(u(r_dd.radii.ctrl))
                                .bg(rgb(theme::surface()))
                                .shadow_lg()
                                .overflow_hidden()
                                .occlude(),
                            &r_dd,
                        )
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_col()
                        .child(div().p(u(6.)).border_b_1().border_color(rgb(theme::rule())).child(self.lang_search.clone()))
                        .child(div().relative().child(opts).child(crate::scrollbar("lang-dd-scroll", self.lang_menu_scroll.clone())));
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(u(36.))
                                .child(
                                    gpui::deferred(
                                        gpui::anchored()
                                            .anchor(gpui::Anchor::TopLeft)
                                            .snap_to_window_with_margin(u(8.))
                                            .child(menu),
                                    )
                                    .with_priority(4),
                                ),
                        )
                    })
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(4.))
                    .child(
                        crate::ui::scope_tab("lang-any", "All languages", None, lang.is_none()).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.clear_confirm();
                                this.lang = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .children(visible_langs.into_iter().map(|l| {
                        let on = lang.as_deref() == Some(l.as_str());
                        let l_click = l.clone();
                        let label = crate::registry::lang_label(&l);
                        crate::ui::scope_tab(SharedString::from(format!("filter-{l}")), label, None, on).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.clear_confirm();
                                this.lang = if on { None } else { Some(l_click.clone()) };
                                cx.notify();
                            }),
                        )
                    }))
                    .when(hidden_lang_count > 0 || self.langs_expanded, |d| {
                        let lbl = if self.langs_expanded {
                            "Fewer".to_string()
                        } else {
                            format!("+{hidden_lang_count} more")
                        };
                        d.child(
                            crate::ui::filter_chip_compact("lang-more", lbl, self.langs_expanded).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.langs_expanded = !this.langs_expanded;
                                    cx.notify();
                                }),
                            ),
                        )
                    })
                    .into_any_element()
            };
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(u(PAD))
                        .pt(u(8.))
                        .pb(u(4.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(lang_bar)
                        .child(if nsfw_locked {
                            crate::ui::status_pill("18+ hidden (Settings)", crate::ui::StatusTone::Neutral)
                                .opacity(0.75)
                                .into_any_element()
                        } else {
                            crate::ui::filter_chip("nsfw", "Show 18+", nsfw_pref)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_confirm();
                                    this.store
                                        .update(cx, |s, cx| s.edit_prefs(cx, |p| p.catalog_show_nsfw = !p.catalog_show_nsfw));
                                }))
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .id("catalog-list-wrap")
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .on_scroll(cx.listener(|this, _, _, cx| {
                            if this.row_menu.take().is_some() || this.lang_menu_open {
                                this.lang_menu_open = false;
                                cx.notify();
                            }
                        }))
                        .child(
                            list(self.list.clone(), move |ix, _, cx| this.update(cx, |this, cx| this.item(ix, narrow, cx)))
                                .size_full(),
                        )
                        .child(crate::scrollbar("catalog-list", self.list.clone())),
                )
                .into_any_element()
        };

        div()
            .size_full()
            .relative()
            .capture_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                if !this.lang_menu_open || lang_dd_kbd.is_empty() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "down" => {
                        let z = crate::zoom().max(0.1);
                        this.lang_menu_idx = (this.lang_menu_idx.min(lang_dd_kbd.len() - 1) + 1).min(lang_dd_kbd.len() - 1);
                        let row_y = this.lang_menu_idx as f32 * 30.;
                        let cur_y = (-f32::from(this.lang_menu_scroll.offset().y) / z).max(0.);
                        if row_y + 30. > cur_y + 244. {
                            this.lang_menu_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-(row_y + 30. - 244.) * z)));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        let z = crate::zoom().max(0.1);
                        this.lang_menu_idx = this.lang_menu_idx.min(lang_dd_kbd.len() - 1).saturating_sub(1);
                        let row_y = this.lang_menu_idx as f32 * 30.;
                        let cur_y = (-f32::from(this.lang_menu_scroll.offset().y) / z).max(0.);
                        if row_y < cur_y {
                            this.lang_menu_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-row_y * z)));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" => {
                        if let Some((code, _)) = lang_dd_kbd.get(this.lang_menu_idx) {
                            this.clear_confirm();
                            this.lang = code.clone();
                            this.lang_menu_open = false;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    _ => {}
                }
            }))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(PAD))
                    .pt(u(8.))
                    .pb(u(4.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(120.))
                            .font_family(crate::fonts::mono())
                            .text_size(u(12.))
                            .text_color(rgb(theme::faint()))
                            .child(note),
                    )
                    .child(
                        crate::ui::action_button("ext-refresh", "Refresh", crate::ui::ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .when(!on_repos, |d| d.child(div().w(u(320.)).max_w_full().child(self.search.clone())))
                    .child(self.tabs.render(
                        "catalog-tabs",
                        cx.listener(|this, i: &usize, _, cx| {
                            this.clear_confirm();
                            this.tabs.pick(*i);
                            cx.notify();
                        }),
                    )),
            )
            .when_some(status_msg, |d, msg| {
                let r_st = crate::design::resolved();
                let is_loading = msg == "Loading extensions…";
                let bg = if is_loading { theme::wash() } else { theme::danger_wash() };
                let fg = if is_loading { theme::accent_text() } else { theme::danger_text() };
                d.child(
                    div()
                        .mx(u(PAD))
                        .mt(u(6.))
                        .px(u(12.))
                        .py(u(6.))
                        .rounded(u(r_st.radii.ctrl))
                        .bg(rgb(bg))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(
                            div()
                                .id("ext-status-msg")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(u(12.))
                                .text_color(rgb(fg))
                                .tooltip({
                                    let tip = msg.clone();
                                    move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                })
                                .child(msg),
                        )
                        .when(!is_loading, |row| {
                            row.child(
                                crate::ui::action_button_compact("ext-status-dismiss", "Dismiss", crate::ui::ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.registry.update(cx, |r, cx| r.clear_status(cx));
                                    })),
                            )
                        }),
                )
            })
            .child(body)
            .when(self.lang_menu_open || self.row_menu.is_some(), |d| {
                d.child(
                    div()
                        .id("catalog-menu-backdrop")
                        .absolute()
                        .inset_0()
                        .block_mouse_except_scroll()
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            this.lang_menu_open = false;
                            this.row_menu = None;
                            cx.notify();
                        }))
                        .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                            this.lang_menu_open = false;
                            this.row_menu = None;
                            cx.notify();
                        })),
                )
            })
            .children(self.settings.as_ref().map(|(v, _)| v.clone()))
            .children(self.local_drawer(cx))
    }
}

fn meta_display_empty(meta: &str) -> bool {
    meta.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_owner_avatars() {
        assert_eq!(
            repo_owner_avatar("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json").as_deref(),
            Some("https://github.com/keiyoushi.png?size=64")
        );
        assert_eq!(
            repo_owner_avatar("https://github.com/Some-Org/repo/releases/latest").as_deref(),
            Some("https://github.com/Some-Org.png?size=64")
        );
        assert_eq!(repo_owner_avatar("https://example.com/index.min.json"), None);
    }

    #[test]
    fn formats_repo_store_tags_by_url_before_key() {
        let repos = vec![
            extensions::Repo {
                url: "https://mirror.example/index.json".into(),
                name: "Mirror Repo".into(),
                key: "abc".into(),
            },
            extensions::Repo {
                url: "https://example.com/keiyoushi/index.min.json".into(),
                name: "Keiyoushi Repo".into(),
                key: "abc".into(),
            },
        ];
        assert_eq!(
            repo_tag(&repos, "https://example.com/keiyoushi/index.min.json", "abc").as_deref(),
            Some("@keiyoushi")
        );
        assert_eq!(repo_tag(&repos, "", "abc").as_deref(), Some("@mirror"));
        assert_eq!(repo_tag(&repos, "", ""), None);
    }

    #[test]
    fn extension_grid_layout_uses_compact_rows_and_two_col_grid() {
        assert_eq!(ext_grid_layout(Variant::D, 760.).0, 1);
        assert_eq!(ext_grid_layout(Variant::D, 1200.).0, 2);
        assert_eq!(ext_grid_layout(Variant::C, 1200.).0, 2);
        assert_eq!(ext_grid_layout(Variant::D, 1500.).0, 3);
        assert_eq!(ext_grid_layout(Variant::B, 900.).0, 2);
        assert_eq!(ext_grid_layout(Variant::B, 420.).0, 1);
        assert!(ext_row_height_estimate(Variant::C) < ext_row_height_estimate(Variant::D));
        assert!(ext_row_height_estimate(Variant::D) < ext_row_height_estimate(Variant::Current));
    }

    #[test]
    fn formats_extension_language_labels() {
        assert_eq!(format_langs(&["en".into(), "pt-br".into()]), "English, Portuguese (Brazil)");
        assert_eq!(format_langs(&["all".into()]), "Multi");
    }
}

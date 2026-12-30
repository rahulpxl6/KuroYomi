//! Everything downloaded, as covers: only series with chapters on disk, backed by the `cache.db` download index,
//! with search, sort, disk usage, and full `#10 D` card parity.

use crate::covers::{CARD_H, CARD_W, Covers, Fetch, Folder, cover, earliest_chapter, grid, local_key};
use crate::downloads::{format_bytes, is_archive};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::migrate::chapter_number;
use crate::registry::Registry;
use crate::segmented::Segmented;
use crate::store::Store;
use crate::{Source, theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window, div, prelude::FluentBuilder, rgb, uniform_list,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

const PAD: f32 = crate::ui::PAGE_PAD;
const GAP: f32 = 24.;
const RESCAN_DEBOUNCE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Title,
    Chapters,
    Size,
}

struct Row {
    source: Source,
    manga: Value,
    chapters: Vec<Value>,
    folder: Folder,
    bytes: u64,
    has_archive: bool,
}

pub struct Saved {
    grid: UniformListScrollHandle,
    store: Entity<Store>,
    registry: Entity<Registry>,
    cache: Entity<ImageCache>,
    covers: Covers,
    search: Entity<TextInput>,
    query: String,
    sort: SortBy,
    sort_switch: Segmented,
    rows: Vec<Row>,
    shown: Vec<usize>,
    scanned: bool,
    cols: usize,
    card_w: f32,
    confirm_all: Option<std::time::Instant>,
    confirm_task: Option<gpui::Task<()>>,
    confirm_read: Option<std::time::Instant>,
    confirm_read_task: Option<gpui::Task<()>>,
    notice: Option<String>,
    store_gen_seen: (u64, u64, u64),
    dl_gen_seen: u64,
    rescan_gen: u64,
    rescan_task: Option<gpui::Task<()>>,
    _subs: Vec<Subscription>,
}

/// Opens a series from its downloads: only these chapters, no network.
pub struct OpenSaved {
    pub source: Source,
    pub manga: Value,
    pub chapters: Vec<Value>,
}

impl EventEmitter<OpenSaved> for Saved {}

impl Saved {
    pub fn new(store: Entity<Store>, registry: Entity<Registry>, cache: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        let downloads = crate::downloads::get(cx);
        let search = cx.new(|cx| TextInput::new("Search offline…", cx));
        let subs = vec![
            cx.observe(&downloads, |this, _, cx| this.schedule_rescan(cx)),
            cx.observe(&store, |this, store, cx| {
                let s = store.read(cx);
                let g = (s.library_gen(), s.overrides_gen(), s.progress_gen());
                let dg = s.downloads_gen();
                if dg != this.dl_gen_seen {
                    this.dl_gen_seen = dg;
                    this.schedule_rescan(cx);
                } else if g != this.store_gen_seen {
                    this.store_gen_seen = g;
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&search, |this, input, cx| {
                let q = input.read(cx).text.trim().to_lowercase();
                if q != this.query {
                    this.query = q;
                    // Never carry an armed delete confirmation across filter changes.
                    this.confirm_all = None;
                    this.confirm_task = None;
                    this.confirm_read = None;
                    this.confirm_read_task = None;
                    cx.notify();
                }
            }),
        ];
        let (store_gen_seen, dl_gen_seen) = {
            let s = store.read(cx);
            ((s.library_gen(), s.overrides_gen(), s.progress_gen()), s.downloads_gen())
        };
        let mut this = Saved {
            grid: UniformListScrollHandle::new(),
            store,
            registry,
            cache,
            covers: Covers::default(),
            search,
            query: String::new(),
            sort: SortBy::Title,
            sort_switch: Segmented::new(&["Title", "Chapters", "Size"], 0),
            rows: vec![],
            shown: vec![],
            scanned: false,
            cols: 1,
            card_w: CARD_W,
            confirm_all: None,
            confirm_task: None,
            confirm_read: None,
            confirm_read_task: None,
            notice: None,
            store_gen_seen,
            dl_gen_seen,
            rescan_gen: 0,
            rescan_task: None,
            _subs: subs,
        };
        this.rescan(cx);
        this
    }

    fn clear_confirm(&mut self) {
        self.confirm_all = None;
        self.confirm_task = None;
        self.confirm_read = None;
        self.confirm_read_task = None;
    }

    /// Debounces rapid download completions/deletes into a single `cache.db` index refresh.
    pub fn schedule_rescan(&mut self, cx: &mut Context<Self>) {
        self.rescan_gen = self.rescan_gen.wrapping_add(1);
        let gen_id = self.rescan_gen;
        self.rescan_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESCAN_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.rescan_gen == gen_id {
                    this.rescan_task = None;
                    this.rescan(cx);
                }
            });
        }));
    }

    /// Loads downloaded series from `cache.db`'s index plus local library archives off the main thread.
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        self.rescan_gen = self.rescan_gen.wrapping_add(1);
        let gen_id = self.rescan_gen;
        let local_dir = self.store.read(cx).local_dir();
        cx.spawn(async move |this, cx| {
            let (found, local_found, needs_reconcile) = cx
                .background_executor()
                .spawn(async move {
                    let (items, reconcile) = crate::downloads::scan_cached();
                    let mapped: Vec<(String, u64, bool, crate::downloads::Found)> = items
                        .into_iter()
                        .map(|f| {
                            let has_arc = folder_has_archive(&f.dir);
                            (local_key(&f.dir), f.bytes, has_arc, f)
                        })
                        .collect();
                    let locals = scan_local_series(&local_dir);
                    (mapped, locals, reconcile)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.rescan_gen != gen_id {
                    return;
                }
                let mut rows: Vec<Row> = found
                    .into_iter()
                    .map(|(key, bytes, has_arc, f)| this.resolve(f, key, bytes, has_arc, cx))
                    .collect();
                rows.extend(local_found.into_iter().filter_map(|lf| this.resolve_local(lf, cx)));
                this.rows = rows;
                this.scanned = true;
                cx.notify();
                if needs_reconcile {
                    this.reconcile_disk(gen_id, cx);
                }
            });
        })
        .detach();
    }

    fn reconcile_disk(&mut self, gen_id: u64, cx: &mut Context<Self>) {
        let local_dir = self.store.read(cx).local_dir();
        cx.spawn(async move |this, cx| {
            let (mapped, local_found) = cx
                .background_executor()
                .spawn(async move {
                    let mapped = crate::downloads::refresh_index_all()
                        .into_iter()
                        .map(|f| {
                            let has_arc = folder_has_archive(&f.dir);
                            (local_key(&f.dir), f.bytes, has_arc, f)
                        })
                        .collect::<Vec<_>>();
                    let locals = scan_local_series(&local_dir);
                    (mapped, locals)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.rescan_gen != gen_id {
                    return;
                }
                let mut rows: Vec<Row> = mapped
                    .into_iter()
                    .map(|(key, bytes, has_arc, f)| this.resolve(f, key, bytes, has_arc, cx))
                    .collect();
                rows.extend(local_found.into_iter().filter_map(|lf| this.resolve_local(lf, cx)));
                this.rows = rows;
                cx.notify();
            });
        })
        .detach();
    }

    fn row_visible(store: &Store, source_id: &str, url: &str) -> bool {
        let saved = store.get(source_id, url);
        !store.hides(crate::store::Area::Downloaded, source_id)
            && saved.is_none_or(|s| store.is_visible(crate::store::Area::Downloaded, s, false))
    }

    fn row_matches_query(store: &Store, row: &Row, q: &str) -> bool {
        if q.is_empty() {
            return true;
        }
        let s_url = row.manga["url"].as_str().unwrap_or_default();
        let raw_title = row.manga["title"].as_str().unwrap_or_default();
        let disp_title = store.display_title(&row.source.id, s_url, raw_title);
        disp_title.to_lowercase().contains(q)
            || raw_title.to_lowercase().contains(q)
            || row.source.name.to_lowercase().contains(q)
    }

    fn delete_read(&mut self, cx: &mut Context<Self>) {
        self.clear_confirm();
        let dl = crate::downloads::get(cx).read(cx);
        let q = self.query.clone();
        let (to_del, skipped_active): (Vec<(std::path::PathBuf, Value)>, usize) = {
            let store = self.store.read(cx);
            let reg = self.registry.read(cx);
            let mut to_del = Vec::new();
            let mut skipped = 0usize;
            for row in &self.rows {
                let s_url = row.manga["url"].as_str().unwrap_or_default();
                if !Self::row_visible(store, &row.source.id, s_url) || !Self::row_matches_query(store, row, &q) {
                    continue;
                }
                let Some(s) = store.get(&row.source.id, s_url) else { continue };
                let flags = s.read_flags(&row.chapters);
                for (ch, read) in row.chapters.iter().zip(flags) {
                    if !read || row.source.id == crate::local::SOURCE_ID {
                        continue;
                    }
                    let Some(cu) = ch["url"].as_str() else { continue };
                    let p = store.prefs();
                    if p.auto_delete_keep_bookmarked && s.is_chapter_bookmarked(ch) {
                        continue;
                    }
                    if !p.auto_delete_excluded_cats.is_empty()
                        && s.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
                    {
                        continue;
                    }
                    if let Some(sec_src) = ch["_sourceId"].as_str().filter(|id| !id.is_empty()) {
                        if sec_src == crate::local::SOURCE_ID {
                            continue;
                        }
                        if let Some(sec_url) = ch["_mangaUrl"].as_str()
                            && let Some(sec) = store.get(sec_src, sec_url)
                        {
                            if p.auto_delete_keep_bookmarked {
                                let sec_bm = sec
                                    .chapters
                                    .iter()
                                    .find(|c| {
                                        c["url"].as_str() == Some(cu)
                                            && crate::store::effective_chapter_source(&sec.source, c) == sec_src
                                    })
                                    .map_or_else(|| sec.bookmarks.contains(cu), |c| sec.is_chapter_bookmarked(c));
                                if sec_bm {
                                    continue;
                                }
                            }
                            if !p.auto_delete_excluded_cats.is_empty()
                                && sec.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
                            {
                                continue;
                            }
                        }
                    }
                    let ch_src = reg.source_for_chapter(&row.source, ch);
                    if dl.has_job(&ch_src.id, cu) {
                        skipped += 1;
                        continue;
                    }
                    to_del.push((row.folder.dir.clone(), ch.clone()));
                }
            }
            (to_del, skipped)
        };
        if to_del.is_empty() {
            self.notice = Some(if skipped_active > 0 {
                format!("No read chapters deleted ({skipped_active} skipped with active downloads).")
            } else if !q.is_empty() {
                "No read chapters match the current filter.".into()
            } else {
                "No read chapters to delete.".into()
            });
            cx.notify();
            return;
        }
        let count = to_del.len();
        self.notice = Some(if skipped_active > 0 {
            format!("Deleting {count} read {} ({skipped_active} skipped with active downloads)…", if count == 1 { "chapter" } else { "chapters" })
        } else {
            format!("Deleting {count} read {}…", if count == 1 { "chapter" } else { "chapters" })
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (tx, rx) = futures::channel::oneshot::channel();
            crate::store::spawn_bg("dl-delete", move || {
                let mut ok = 0usize;
                let mut failed = 0usize;
                for (dir, ch) in to_del {
                    if crate::downloads::delete_chapter_in_dir(&dir, &ch) {
                        ok += 1;
                    } else {
                        failed += 1;
                    }
                }
                let _ = tx.send((ok, failed));
            });
            let (ok, failed) = rx.await.unwrap_or((0, count));
            let _ = this.update(cx, |this, cx| {
                let word = |n: usize| if n == 1 { "chapter" } else { "chapters" };
                this.notice = Some(match (failed, skipped_active) {
                    (0, 0) => format!("Deleted {ok} read {}.", word(ok)),
                    (0, s) => format!("Deleted {ok} read {} ({s} skipped with active downloads).", word(ok)),
                    (f, 0) => format!("Deleted {ok} of {count} read {} ({f} failed — files may be in use).", word(count)),
                    (f, s) => format!("Deleted {ok} of {count} read {} ({f} failed, {s} skipped with active downloads).", word(count)),
                });
                crate::downloads::bump_disk_gen();
                this.rescan(cx);
            });
        })
        .detach();
    }

    fn delete_all(&mut self, cx: &mut Context<Self>) {
        let dl = crate::downloads::get(cx).read(cx);
        let q = self.query.clone();
        let (dirs, skipped_active, skipped_local): (Vec<std::path::PathBuf>, usize, usize) = {
            let store = self.store.read(cx);
            let mut dirs = Vec::new();
            let mut skipped = 0usize;
            let mut skipped_local = 0usize;
            for r in &self.rows {
                let s_url = r.manga["url"].as_str().unwrap_or_default();
                if !Self::row_visible(store, &r.source.id, s_url) || !Self::row_matches_query(store, r, &q) {
                    continue;
                }
                if r.source.id == crate::local::SOURCE_ID {
                    skipped_local += 1;
                    continue;
                }
                let raw_title = r.manga["title"].as_str().unwrap_or_default();
                if dl.touches_series(&r.source.id, raw_title) {
                    skipped += 1;
                    continue;
                }
                dirs.push(r.folder.dir.clone());
            }
            (dirs, skipped, skipped_local)
        };
        let mut parts: Vec<String> = Vec::new();
        if skipped_active > 0 {
            parts.push(if skipped_active == 1 {
                "1 series with an active download".into()
            } else {
                format!("{skipped_active} series with active downloads")
            });
        }
        if skipped_local > 0 {
            parts.push(if skipped_local == 1 {
                "1 local library series (kept in local/)".into()
            } else {
                format!("{skipped_local} local library series (kept in local/)")
            });
        }
        self.notice = (!parts.is_empty()).then(|| format!("Skipped {}.", parts.join(" and ")));
        if dirs.is_empty() {
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let (tx, rx) = futures::channel::oneshot::channel();
            crate::store::spawn_bg("dl-delete-all", move || {
                for dir in dirs {
                    crate::downloads::release_archives_in_dir(&dir);
                    let lp = crate::fs_util::long_path(&dir);
                    if std::fs::remove_dir_all(&lp).is_ok() {
                        let _ = crate::cache_db::dl_index_remove(&crate::downloads::index_key(&dir));
                        if let Some(parent) = lp.parent() {
                            let _ = std::fs::remove_dir(parent);
                        }
                    }
                }
                let _ = tx.send(());
            });
            let _ = rx.await;
            let _ = this.update(cx, |this, cx| {
                crate::downloads::bump_disk_gen();
                this.rescan(cx);
            });
        })
        .detach();
    }

    fn resolve_local(&self, found: LocalFound, cx: &Context<Self>) -> Option<Row> {
        let source = self.registry.read(cx).source(crate::local::SOURCE_ID)?;
        let folder = Folder {
            chapter: earliest_chapter(&found.chapters),
            key: local_key(&found.dir),
            dir: found.dir,
        };
        Some(Row {
            source,
            manga: found.manga,
            chapters: found.chapters,
            folder,
            bytes: found.bytes,
            has_archive: found.has_archive,
        })
    }

    /// Pairs a folder on disk with its source and series details using sidecar `source_id`, registry lookup, or exact base-name matching.
    fn resolve(&self, found: crate::downloads::Found, local_key: String, bytes: u64, has_archive: bool, cx: &Context<Self>) -> Row {
        let registry = self.registry.read(cx);
        let store = self.store.read(cx);
        let title = found.title.as_str();
        let src_dir_path = found.dir.parent();
        let series_budget = src_dir_path.map_or(240, crate::downloads::series_name_budget);
        let ch_budget = crate::downloads::chapter_byte_budget(&found.dir);
        let title_matches = |s_title: &str| {
            let b = crate::downloads::valid_name(s_title, series_budget);
            let l = crate::downloads::valid_name(s_title, 240);
            let tb = crate::downloads::valid_name(title, series_budget);
            let tl = crate::downloads::valid_name(title, 240);
            b.eq_ignore_ascii_case(&tb) || l.eq_ignore_ascii_case(&tl)
        };
        let sidecar_src_id = found.saved["source_id"].as_str().filter(|id| !id.is_empty());
        let reg_src = sidecar_src_id
            .and_then(|id| registry.source(id))
            .or_else(|| registry.by_folder(&found.source_dir));
        let from_library = if let Some(ref rs) = reg_src {
            store.all_series().iter().find(|s| s.source == rs.id && title_matches(s.title()))
        } else {
            store
                .all_series()
                .iter()
                .find(|s| crate::downloads::folder_matches_source_name(&found.source_dir, &s.source_name) && title_matches(s.title()))
        };
        let source = reg_src.unwrap_or_else(|| match from_library {
            Some(s) => registry.source_or_saved(&s.source, &s.source_name),
            None => {
                let label = found.source_dir.rsplit_once(" (").map_or(found.source_dir.as_str(), |(n, _)| n);
                let id = sidecar_src_id.unwrap_or(label);
                registry.source_or_saved(id, label)
            }
        });
        let manga = match (&found.saved["manga"], from_library) {
            (m, _) if m.is_object() => m.clone(),
            (_, Some(s)) => s.manga.clone(),
            _ => json!({ "title": title, "url": format!("local:{}/{}", found.source_dir, title) }),
        };
        let listed = from_library.map(|s| (*store.chapters_of(s)).clone()).unwrap_or_default();
        let known = found
            .saved["chapters"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .chain(listed.iter().cloned());
        let mut have = HashSet::new();
        let mut chapters: Vec<Value> = known
            .filter(|c| {
                let Some(matched) = crate::downloads::matched_chapter_name(&found.names, ch_budget, c) else {
                    return false;
                };
                have.insert(matched.to_lowercase())
            })
            .collect();
        let mut rest: Vec<&String> = found
            .names
            .iter()
            .filter(|n| !have.contains(&n.to_lowercase()))
            .collect();
        rest.sort_by(|a, b| crate::chapter_num::natural_cmp(a, b));
        chapters.extend(rest.into_iter().map(|n| {
            json!({ "name": n, "url": format!("local:{}/{}/{}", found.source_dir, title, n), "scanlator": "" })
        }));
        newest_first(&mut chapters, &listed);
        let folder = Folder { chapter: earliest_chapter(&chapters), dir: found.dir, key: local_key };
        Row { source, manga, chapters, folder, bytes, has_archive }
    }

    fn card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[i];
        let s_url = row.manga["url"].as_str().unwrap_or_default().to_string();
        let raw_title = row.manga["title"].as_str().unwrap_or_default();
        let (title, custom_cover, ov_gen, tracked_stats, hide_unread) = {
            let store = self.store.read(cx);
            let tracked = store.get(&row.source.id, &s_url).map(|s| {
                let flags = s.read_flags(&row.chapters);
                let total = row.chapters.len();
                let read = flags.iter().filter(|r| **r).count();
                let unread = total.saturating_sub(read);
                let frac = if total > 0 { (read as f32 / total as f32).clamp(0., 1.) } else { 0. };
                (unread, frac)
            });
            (
                store.display_title(&row.source.id, &s_url, raw_title).to_string(),
                store.override_cover(&row.source.id, &s_url),
                store.overrides_gen(),
                tracked,
                store.prefs().hide_unread_badge,
            )
        };
        let count = row.chapters.len();
        let size = format_bytes(row.bytes);
        let meta_left = format!("{count} {} · {size}", if count == 1 { "ch" } else { "chs" });
        let source_name = row.source.name.clone();
        let badge_tag = if row.has_archive {
            Some("CBZ")
        } else if row.source.id == crate::local::SOURCE_ID {
            Some("LOCAL")
        } else {
            None
        };
        let field: fn(&mut Saved) -> &mut Covers = |s| &mut s.covers;
        let image = if let Some(path) = custom_cover {
            let key = format!("ovcover:{ov_gen}:{}", path.display());
            self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), field, cx)
        } else {
            let row = &self.rows[i];
            let how = row.source.installed.then(|| Fetch::Cover(row.source.clone()));
            let url = row.manga["thumbnailUrl"].as_str().filter(|u| !u.is_empty()).map(str::to_string);
            self.covers.get_or_borrow(&self.cache, how, url.as_deref(), Some(&row.folder), field, cx)
        };
        let w = self.card_w;
        let r = crate::design::resolved();
        let card_var = r.families.cards;
        let framed = matches!(card_var, crate::design::Variant::B | crate::design::Variant::D);
        let scrim = card_var == crate::design::Variant::C;
        let cover_w = ui::series_card_cover_w(w, &r);
        let cover_h = cover_w * CARD_H / CARD_W;
        let art_rad = if framed || card_var == crate::design::Variant::A { r.radii.ctrl } else { r.radii.card };
        let scrim_accent = if theme::is_light() {
            theme::mix(theme::accent(), 0xFFFFFF, 0.55)
        } else {
            theme::accent_text()
        };
        let art = div()
            .relative()
            .rounded(u(art_rad))
            .overflow_hidden()
            .child(cover(image, &title, cover_w, cover_h, 0))
            .when_some(tracked_stats.filter(|_| !hide_unread), |d, (unread, _)| {
                let (bg, fg, lbl) = if unread > 0 {
                    (rgb(theme::accent()), rgb(theme::on(theme::accent())), format!("{unread}"))
                } else {
                    (theme::with_alpha(theme::surface(), 0xDD), rgb(theme::muted()), "READ".to_string())
                };
                d.child(
                    div()
                        .absolute()
                        .top(u(8.))
                        .left(u(8.))
                        .h(u(20.))
                        .min_w(u(20.))
                        .px(u(6.))
                        .rounded(u(r.status_badge_radius))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(bg)
                        .when(unread == 0 && r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                            b.border_1().border_color(ui::control_border_color(&r))
                        })
                        .font_family(crate::fonts::mono())
                        .text_size(u(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(lbl),
                )
            })
            .when_some(badge_tag, |d, tag| {
                d.child(
                    div()
                        .absolute()
                        .top(u(8.))
                        .right(u(8.))
                        .px(u(5.))
                        .py(u(2.))
                        .rounded(u(r.status_badge_radius))
                        .bg(theme::with_alpha(theme::surface(), 0xE6))
                        .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                            b.border_1().border_color(ui::control_border_color(&r))
                        })
                        .font_family(crate::fonts::mono())
                        .text_size(u(9.5))
                        .text_color(rgb(theme::accent_text()))
                        .child(tag),
                )
            })
            .when_some(tracked_stats.filter(|(_, frac)| *frac > 0. && !scrim), |d, (_, frac)| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(ui::progress_bar(frac, theme::accent())),
                )
            })
            .when(scrim, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(crate::ui::cover_scrim_overlay())
                        .flex()
                        .flex_col()
                        .justify_end()
                        .gap(u(2.))
                        .p(u(8.))
                        .child(
                            div()
                                .w_full()
                                .line_height(u(16.))
                                .text_size(u(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_clamp(2)
                                .text_ellipsis()
                                .text_color(rgb(crate::ui::COVER_SCRIM_TEXT))
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(6.))
                                .font_family(crate::fonts::mono())
                                .text_size(u(10.5))
                                .child(div().flex_none().text_color(theme::with_alpha(crate::ui::COVER_SCRIM_TEXT, 0xCC)).child(meta_left.clone()))
                                .child(div().min_w_0().truncate().text_color(rgb(scrim_accent)).child(source_name.clone())),
                        ),
                )
            })
            .when_some(tracked_stats.filter(|(_, frac)| *frac > 0. && scrim), |d, (_, frac)| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(ui::progress_bar(frac, theme::accent())),
                )
            });
        let row_key = row.folder.key.clone();
        let row_key_click = row_key.clone();
        ui::series_card_frame(gpui::SharedString::from(format!("saved-{row_key}")), &r)
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                let Some(row) = this.rows.iter().find(|r| r.folder.key == row_key) else { return };
                crate::menu::show(row.source.clone(), row.manga.clone(), Some(row.chapters.clone()), ev.position, cx);
            }))
            .w(u(w))
            .cursor_pointer()
            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
            .child(art)
            .when(!scrim, |d| {
                d.child(
                    div()
                        .px(u(if framed { 2. } else { 0. }))
                        .text_size(u(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .px(u(if framed { 2. } else { 0. }))
                        .when(card_var == crate::design::Variant::A, |b| {
                            b.pt(u(4.)).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                b.border_t_1().border_color(rgb(theme::rule()))
                            })
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(6.))
                        .font_family(crate::fonts::mono())
                        .text_size(u(11.))
                        .child(div().flex_none().text_color(rgb(theme::muted())).child(meta_left))
                        .child(div().min_w_0().truncate().text_color(rgb(theme::accent_text())).child(source_name)),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(row) = this.rows.iter().find(|r| r.folder.key == row_key_click) else { return };
                cx.emit(OpenSaved { source: row.source.clone(), manga: row.manga.clone(), chapters: row.chapters.clone() });
            }))
            .into_any_element()
    }
}

impl Render for Saved {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.cols, self.card_w) = grid(crate::content_width(window), PAD, GAP, CARD_W);
        let store = self.store.read(cx);
        let q = &self.query;
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                let row = &self.rows[i];
                Self::row_visible(store, &row.source.id, row.manga["url"].as_str().unwrap_or_default())
                    && Self::row_matches_query(store, row, q)
            })
            .collect();
        match self.sort {
            SortBy::Title => {
                let titles: HashMap<usize, String> = shown
                    .iter()
                    .map(|&i| {
                        let row = &self.rows[i];
                        let s_url = row.manga["url"].as_str().unwrap_or_default();
                        let raw_title = row.manga["title"].as_str().unwrap_or_default();
                        (i, store.display_title(&row.source.id, s_url, raw_title).to_string())
                    })
                    .collect();
                shown.sort_by(|a, b| crate::chapter_num::natural_cmp(&titles[a], &titles[b]));
            }
            SortBy::Chapters => shown.sort_by_key(|&i| std::cmp::Reverse(self.rows[i].chapters.len())),
            SortBy::Size => shown.sort_by_key(|&i| std::cmp::Reverse(self.rows[i].bytes)),
        }
        self.shown = shown;
        let (count, cols) = (self.shown.len(), self.cols);
        let chapters: usize = self.shown.iter().map(|&i| self.rows[i].chapters.len()).sum();
        let total_bytes: u64 = self.shown.iter().map(|&i| self.rows[i].bytes).sum();
        let note = if count > 0 {
            format!("{count} series · {chapters} {} · {}", if chapters == 1 { "chapter" } else { "chapters" }, format_bytes(total_bytes))
        } else {
            String::new()
        };
        let has_rows = self
            .rows
            .iter()
            .any(|r| Self::row_visible(store, &r.source.id, r.manga["url"].as_str().unwrap_or_default()));
        if !has_rows || self.confirm_all.is_some_and(|t| t.elapsed() > crate::ui::CONFIRM_FOR) {
            self.confirm_all = None;
            self.confirm_task = None;
        }
        if !has_rows || self.confirm_read.is_some_and(|t| t.elapsed() > crate::ui::CONFIRM_FOR) {
            self.confirm_read = None;
            self.confirm_read_task = None;
        }
        let confirming = self.confirm_all.is_some();
        let confirming_read = self.confirm_read.is_some();
        let notice = self.notice.clone();
        let delete_label = if self.query.is_empty() { "Delete all" } else { "Delete shown" };
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(notice, |d, msg| {
                d.child(
                    div()
                        .mx(u(PAD))
                        .mt(u(10.))
                        .px(u(12.))
                        .py(u(8.))
                        .rounded(u(crate::design::resolved().radii.ctrl))
                        .bg(rgb(theme::warning_wash()))
                        .when(crate::design::resolved().edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            let r_n = crate::design::resolved();
                            d.border_1().border_color(if r_n.allows_colored_outer_ring {
                                theme::with_alpha(theme::warning(), 0x55)
                            } else {
                                ui::control_border_color(&r_n)
                            })
                        })
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().text_size(u(12.5)).text_color(rgb(theme::warning())).child(msg))
                        .child(ui::action_button_compact("saved-notice-dismiss", "Dismiss", ui::ButtonTone::Ghost).on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        }))),
                )
            })
            .child(
                div()
                    .px(u(PAD))
                    .pt(u(14.))
                    .pb(u(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(12.))
                    .child(div().flex_1().min_w(u(140.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::faint())).child(note))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .when(has_rows, |d| {
                                d.child(div().w(u(220.)).max_w_full().child(self.search.clone()))
                                    .child(self.sort_switch.render("saved-sort", cx.listener(|this, i: &usize, _, cx| {
                                        this.sort_switch.pick(*i);
                                        this.sort = [SortBy::Title, SortBy::Chapters, SortBy::Size][*i];
                                        cx.notify();
                                    })))
                                    .child(ui::action_button("saved-open", "Open folder", ui::ButtonTone::Secondary).on_click(|_, _, _| {
                                        if let Some(d) = crate::downloads::dir() {
                                            let _ = std::fs::create_dir_all(&d);
                                            crate::open_folder(&d);
                                        }
                                    }))
                            })
                            .children((count > 0).then(|| {
                                ui::confirm_button("saved-del-read", "Delete read", "Click again", confirming_read).on_click(cx.listener(|this, _, _, cx| {
                                    if this.confirm_read.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                                        this.confirm_read_task = None;
                                        this.delete_read(cx);
                                    } else {
                                        this.confirm_all = None;
                                        this.confirm_task = None;
                                        let armed = std::time::Instant::now();
                                        this.confirm_read = Some(armed);
                                        this.confirm_read_task = Some(cx.spawn(async move |this, cx| {
                                            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                            let _ = this.update(cx, |this, cx| {
                                                if this.confirm_read == Some(armed) {
                                                    this.confirm_read = None;
                                                    this.confirm_read_task = None;
                                                    cx.notify();
                                                }
                                            });
                                        }));
                                        cx.notify();
                                    }
                                }))
                            }))
                            .children((count > 0).then(|| {
                                ui::confirm_button("saved-del-all", delete_label, "Click again", confirming).on_click(cx.listener(|this, _, _, cx| {
                                    if this.confirm_all.take().is_some_and(|t| t.elapsed() <= crate::ui::CONFIRM_FOR) {
                                        this.confirm_task = None;
                                        this.delete_all(cx);
                                    } else {
                                        this.confirm_read = None;
                                        this.confirm_read_task = None;
                                        let armed = std::time::Instant::now();
                                        this.confirm_all = Some(armed);
                                        this.confirm_task = Some(cx.spawn(async move |this, cx| {
                                            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                            let _ = this.update(cx, |this, cx| {
                                                if this.confirm_all == Some(armed) {
                                                    this.confirm_all = None;
                                                    this.confirm_task = None;
                                                    cx.notify();
                                                }
                                            });
                                        }));
                                        cx.notify();
                                    }
                                }))
                            })),
                    ),
            )
            .children((count == 0 && self.scanned).then(|| {
                let primary_btn = if has_rows {
                    ui::action_button("saved-empty-clear", "Clear search", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                        this.search.update(cx, |t, cx| t.clear(cx));
                        cx.notify();
                    }))
                } else {
                    ui::action_button("saved-empty-browse", "Browse", ui::ButtonTone::Primary).on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::ShowBrowse), cx);
                    })
                };
                let folder_btn = ui::action_button("saved-empty-folder", "Open folder", ui::ButtonTone::Secondary).on_click(|_, _, _| {
                    if let Some(d) = crate::downloads::dir() {
                        let _ = std::fs::create_dir_all(&d);
                        crate::open_folder(&d);
                    }
                });
                let actions = div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(u(8.))
                    .child(primary_btn)
                    .child(folder_btn);
                div().px(u(PAD)).child(ui::empty_state(
                    "icons/download.svg",
                    if has_rows { "No matching offline series" } else { "No offline series yet" },
                    if has_rows {
                        "Try clearing your search filter to see all offline series."
                    } else {
                        "Right-click a chapter, click DL, then Unread on a series page, or place CBZ folders in local/ to read offline."
                    },
                    Some(actions.into_any_element()),
                ))
            }))
            .child(
                uniform_list(
                    "saved",
                    count.div_ceil(cols),
                    cx.processor(move |this, range: Range<usize>, _window, cx| {
                        range
                            .map(|row| {
                                let cards: Vec<AnyElement> = (row * cols..((row + 1) * cols).min(this.shown.len())).map(|k| this.card(this.shown[k], cx)).collect();
                                div().flex().gap(u(GAP)).px(u(PAD)).py(u(GAP / 2.)).children(cards)
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.grid)
                .flex_1(),
            )
            .child(crate::scrollbar("saved-grid", self.grid.clone()))
    }
}

struct LocalFound {
    manga: Value,
    chapters: Vec<Value>,
    dir: std::path::PathBuf,
    bytes: u64,
    has_archive: bool,
}

fn dir_size_capped(dir: &std::path::Path, depth: usize) -> u64 {
    if depth == 0 {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return 0 };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_file() {
            total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        } else if ft.is_dir() {
            total = total.saturating_add(dir_size_capped(&p, depth - 1));
        }
    }
    total
}

fn scan_local_series(local_dir: &std::path::Path) -> Vec<LocalFound> {
    crate::local::list_series(local_dir)
        .into_iter()
        .filter_map(|manga| {
            let dir_str = manga["url"].as_str()?;
            let dir = std::path::PathBuf::from(dir_str);
            let chapters = crate::local::chapters(&dir);
            if chapters.is_empty() {
                return None;
            }
            let has_archive = folder_has_archive(&dir);
            let bytes = dir_size_capped(&dir, 6);
            Some(LocalFound { manga, chapters, dir, bytes, has_archive })
        })
        .collect()
}

fn folder_has_archive(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return false };
    entries.flatten().any(|e| {
        let p = e.path();
        p.is_file() && is_archive(&p)
    })
}

fn cmp_ch_num_desc(a: f64, b: f64) -> std::cmp::Ordering {
    match (a.is_finite(), b.is_finite()) {
        (true, true) => b.total_cmp(&a),
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => std::cmp::Ordering::Equal,
    }
}

fn newest_first(chapters: &mut [Value], listed: &[Value]) {
    let pos_by_url: HashMap<&str, usize> = listed
        .iter()
        .enumerate()
        .filter_map(|(i, l)| l["url"].as_str().map(|u| (u, i)))
        .collect();
    if listed.len() > chapters.len()
        && chapters.iter().all(|c| c["url"].as_str().is_some_and(|u| pos_by_url.contains_key(u)))
    {
        chapters.sort_by_cached_key(|c| c["url"].as_str().and_then(|u| pos_by_url.get(u).copied()).unwrap_or(usize::MAX));
    } else {
        chapters.sort_by(|a, b| {
            cmp_ch_num_desc(
                chapter_number(a).unwrap_or(f64::NAN),
                chapter_number(b).unwrap_or(f64::NAN),
            )
            .then_with(|| {
                crate::chapter_num::natural_cmp(
                    b["name"].as_str().unwrap_or(""),
                    a["name"].as_str().unwrap_or(""),
                )
            })
        });
    }
}

#[test]
fn downloads_list_newest_first_and_handle_nan_safely() {
    let ch = |n: u32| json!({ "url": format!("/c{n}"), "name": format!("Chapter {n}") });
    let urls = |list: &[Value]| list.iter().map(|c| c["url"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let mut got = vec![ch(41), ch(45), ch(42), ch(50)];
    let copy = got.clone();
    newest_first(&mut got, &copy);
    assert_eq!(urls(&got), ["/c50", "/c45", "/c42", "/c41"]);
    let mut got = vec![ch(9), ch(1)];
    newest_first(&mut got, &[ch(1), ch(10), ch(9)]);
    assert_eq!(urls(&got), ["/c1", "/c9"]);

    // Verify strict weak ordering when non-numeric titles yield NaN alongside numeric chapters.
    let mut mixed = vec![
        json!({ "url": "/a", "name": "Special" }),
        ch(3),
        json!({ "url": "/b", "name": "Bonus" }),
        ch(10),
        ch(1),
    ];
    newest_first(&mut mixed, &[]);
    assert_eq!(urls(&mixed)[..3], ["/c10", "/c3", "/c1"]);
    assert_eq!(cmp_ch_num_desc(f64::NAN, 1.0), std::cmp::Ordering::Greater);
    assert_eq!(cmp_ch_num_desc(1.0, f64::NAN), std::cmp::Ordering::Less);
    assert_eq!(cmp_ch_num_desc(f64::NAN, f64::NAN), std::cmp::Ordering::Equal);
}

#[test]
fn row_visible_hides_nsfw_and_hidden_category_downloads() {
    let dir = std::env::temp_dir().join(format!("kuro-saved-vis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let mk_series = |src: &str, url: &str, cats: Vec<i64>| {
        let mut s = crate::store::Series::new(src.into(), src.into(), json!({ "url": url, "title": url }));
        s.in_library = true;
        s.categories = cats;
        s
    };
    store.test_setup(
        vec![],
        vec![
            mk_series("safe", "/ok", vec![1]),
            mk_series("safe", "/hid", vec![10]),
            mk_series("safe", "/ncat", vec![20]),
            mk_series("nsfw-src", "/nsrc", vec![1]),
        ],
        |p| {
            p.hidden_categories = vec![10];
            p.nsfw_categories = vec![20];
            p.nsfw_sources = vec!["nsfw-src".into()];
            p.nsfw.downloaded = true;
        },
    );
    assert!(Saved::row_visible(&store, "safe", "/ok"));
    assert!(!Saved::row_visible(&store, "safe", "/hid"));
    assert!(!Saved::row_visible(&store, "safe", "/ncat"));
    assert!(!Saved::row_visible(&store, "nsfw-src", "/nsrc"));
    assert!(Saved::row_visible(&store, "safe", "/untracked"));
    assert!(!Saved::row_visible(&store, "nsfw-src", "/untracked"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scan_local_series_includes_archives_and_skips_empty_folders() {
    let dir = std::env::temp_dir().join(format!("kuro-saved-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let with_cbz = dir.join("Alpha Manga");
    let empty_dir = dir.join("Empty Folder");
    std::fs::create_dir_all(&with_cbz).unwrap();
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::write(with_cbz.join("Chapter 1.cbz"), b"abcd1234").unwrap();

    let found = scan_local_series(&dir);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].manga["title"].as_str(), Some("Alpha Manga"));
    assert_eq!(found[0].chapters.len(), 1);
    assert!(found[0].has_archive);
    assert_eq!(found[0].bytes, 8);
    let _ = std::fs::remove_dir_all(&dir);
}

//! Mihon / Tachiyomi `.tachibk` protobuf backup export and restore.

use super::proto::{
    B_CATEGORIES, B_MANGA, C_BOOKMARK, C_PAGE, C_READ, H_READ_AT, H_URL, M_ADDED, M_CATEGORIES, M_CHAPTERS,
    M_FAVORITE, M_HISTORY, M_SOURCE, M_URL, Msg, Raw, Val, category_msg, decode, gzip, incoming, new_chapter,
    new_manga, put_sources, put_tracks,
};
use crate::store::{Category, Series, Store, category_order_from_id};
use std::collections::HashMap;

/// One series as Mihon backs it up, with every chapter's read, bookmark and page.
/// Starts from the synced copy when there is one, so fields from the phone survive.
pub(super) fn backup_manga(s: &Series, raw: Option<Raw>, categories: &[Category]) -> Msg {
    let Raw { manga, chapters } = raw.unwrap_or_else(|| Raw { manga: new_manga(s), chapters: HashMap::new() });
    let mut m = manga.without(&[M_CATEGORIES, M_CHAPTERS, M_HISTORY]);
    m.set_int(M_FAVORITE, s.in_library as i64);
    if s.added_at > 0 {
        m.set_int(M_ADDED, s.added_at);
    }
    for &id in &s.categories {
        if let Some(order) = category_order_from_id(categories, id) {
            m.0.push((M_CATEGORIES, Val::Varint(order as u64)));
        }
    }
    put_tracks(&mut m, &s.tracks);
    let p = s.progress.as_ref();
    if s.chapters.is_empty() {
        // Never opened here, so the synced chapters are all there is.
        for c in chapters.values() {
            m.push(M_CHAPTERS, c);
        }
    }
    let read = s.read_flags(&s.chapters);
    for (i, c) in s.chapters.iter().enumerate() {
        let url = c["url"].as_str().unwrap_or("");
        let mut ch = chapters.get(url).cloned().unwrap_or_else(|| new_chapter(c, i));
        ch.set_int(C_READ, read[i] as i64);
        ch.set_int(C_BOOKMARK, s.bookmarks.contains(url) as i64);
        if let Some(p) = p.filter(|p| p.chapter_url == url) {
            ch.set_int(C_PAGE, p.page as i64);
        }
        m.push(M_CHAPTERS, &ch);
    }
    if let Some(p) = p {
        let mut h = Msg::default();
        h.set_str(H_URL, &p.chapter_url);
        h.set_int(H_READ_AT, p.at);
        m.push(M_HISTORY, &h);
    }
    m
}

/// Takes backup series in. Only adds: a series already here stays in the library and keeps its categories,
/// and sync's own record stays as it was, so restored changes go up on the next sync.
pub(super) fn restore_series(
    series: &mut Vec<Series>,
    mangas: &[Msg],
    sources: &HashMap<String, String>,
    categories: &[Category],
) -> usize {
    let mut taken = 0;
    for m in mangas {
        let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
        let before = series
            .iter()
            .find(|s| s.source == source && s.url() == url)
            .cloned();
        if let Some((ix, _)) = incoming(series, m, None, sources, true, categories) {
            let s = &mut series[ix];
            if let Some(old) = before {
                s.in_library |= old.in_library;
                let added: Vec<i64> = s
                    .categories
                    .iter()
                    .copied()
                    .filter(|c| !old.categories.contains(c))
                    .collect();
                s.categories = old.categories.into_iter().chain(added).collect();
                // The backup's unread chapters and missing bookmarks don't undo ones made here.
                s.marks
                    .extend(old.marks.into_iter().filter(|(_, read)| *read));
                s.bookmarks.extend(old.bookmarks);
                s.sync = old.sync;
                s.seed_chapter_progress();
            }
            taken += 1;
        }
    }
    taken
}

impl Store {
    /// The library and history as a Mihon backup file, and how many series it holds.
    pub fn backup(&self) -> Result<(Vec<u8>, usize), String> {
        let dir = self.sync_dir();
        let mut body = Msg::default();
        let mut sources = HashMap::new();
        let mut count = 0;
        let categories = self.categories();
        for s in self.all_series().iter().filter(|s| !s.url().is_empty() && (s.in_library || s.progress.is_some())) {
            let owned;
            let s_ref = if s.chapters_loaded {
                s
            } else {
                let mut cloned = s.clone();
                cloned.chapters = self.chapters_of(s);
                cloned.chapters_loaded = true;
                owned = cloned;
                &owned
            };
            let raw = s_ref.sync.as_ref().and_then(|_| Raw::load(&dir, &s_ref.source, s_ref.url()));
            body.push(B_MANGA, &backup_manga(s_ref, raw, &categories));
            sources.insert(s_ref.source.clone(), s_ref.source_name.clone());
            count += 1;
        }
        put_sources(&mut body, sources);
        for c in self.categories() {
            body.push(B_CATEGORIES, &category_msg(&c, c.version));
        }
        Ok((gzip(&body.encode())?, count))
    }


    /// Merges a Mihon or KuroYomi backup (`.tachibk` or versioned `.json`) into the library. Newer reading progress wins; nothing is removed.
    pub fn restore(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut gpui::Context<Self>,
    ) -> Result<usize, String> {
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
            return self.restore_json(bytes, cx);
        }
        let reply =
            decode(bytes, 0, false).map_err(|_| "That file isn't a Mihon backup".to_string())?;
        if reply.mangas.is_empty() {
            return Err("That backup has no series in it".into());
        }
        self.restore_categories(reply.categories.clone());
        for m in &reply.mangas {
            let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
            self.ensure_chapters(&source, &url);
        }
        let categories = self.categories();
        let mut taken = 0;
        self.edit_series(cx, |series| {
            taken = restore_series(series, &reply.mangas, &reply.sources, &categories)
        });
        Ok(taken)
    }
}

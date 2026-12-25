//! Covers load when their card is drawn, through the extension, and are decoded at card size.
//! A downloaded series with no working cover borrows one from its own folder.

use crate::u;
use crate::downloads::{chapter_name, images_in, is_archive, is_image, natural};
use crate::images::{self, ImageCache, Picture};
use crate::migrate::chapter_number;
use crate::{Source, drop_images, theme};
use gpui::{
    AnyElement, Context, Entity, FontWeight, IntoElement, ObjectFit, ParentElement, RenderImage, SharedString, Styled,
    StyledImage, div, img, prelude::FluentBuilder, relative, rgb,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const CARD_W: f32 = 168.;
pub const CARD_H: f32 = 252.;

/// How many cards fit across `width` (in real pixels), and how wide each is in design points.
pub fn grid(width: f32, pad: f32, gap: f32, min: f32) -> (usize, f32) {
    let inner = (width / crate::zoom() - 2. * pad).max(min);
    let cols = (((inner + gap) / (min + gap)).floor() as usize).max(1);
    (cols, (inner - gap * (cols - 1) as f32) / cols as f32)
}

#[cfg(test)]
#[test]
fn grid_fills_the_width() {
    let (cols, w) = grid(1280., 40., 24., CARD_W);
    assert_eq!(cols, 6);
    assert!((cols as f32 * w + 5. * 24. - 1200.).abs() < 0.01);
    assert_eq!(grid(100., 40., 24., CARD_W).0, 1);
}

/// Covers on disk are reused for this long before asking the site again.
const CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_cache_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir);
}

pub fn cache_dir() -> Option<&'static Path> {
    CACHE_DIR.get().map(PathBuf::as_path)
}

static COVERS_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn covers_gen() -> u64 {
    COVERS_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn clear_cache() {
    if let Some(dir) = CACHE_DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
    COVERS_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn cache_path(url: &str) -> Option<PathBuf> {
    CACHE_DIR.get().map(|d| d.join(format!("{:016x}", crate::fnv(url))))
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < CACHE_TTL))
}

/// Uses the disk copy while it's under a week old, or any old copy if the download fails.
pub async fn load_cover(source: &Source, cx: &mut gpui::AsyncApp, url: &str) -> Result<Picture, String> {
    let size = || images::fill((CARD_W * 2.) as u32, (CARD_H * 2.) as u32);
    if source.id == crate::local::SOURCE_ID {
        let raw_url = url.to_string();
        return cx.background_executor().spawn(async move {
            let bytes = if let Some(path) = raw_url.strip_prefix("file://") {
                std::fs::read(path).map_err(|e| e.to_string())?
            } else {
                crate::local::read_cover_bytes(Path::new(&raw_url)).ok_or_else(|| "no local cover".to_string())?
            };
            images::decode_cover_bytes(bytes, size()).await
        }).await;
    }
    let read = move |p: PathBuf| async move { images::decode_cover_bytes(std::fs::read(&p).map_err(|e| e.to_string())?, size()).await };
    let cached = cache_path(url);
    if let Some(p) = cached.clone() {
        // Keep metadata/read checks off the UI thread so large grids stay smooth.
        let hit = cx.background_executor().spawn(async move {
            if fresh(&p) {
                images::decode_cover_bytes(std::fs::read(&p).ok()?, size()).await.ok()
            } else {
                None
            }
        }).await;
        if let Some(picture) = hit {
            return Ok(picture);
        }
    }
    let downloaded = source.call(cx, "download", json!({ "url": url })).await.and_then(|v| {
        v.as_str().map(PathBuf::from).ok_or_else(|| "no file from host".to_string())
    });
    let path = match (downloaded, &cached) {
        (Ok(path), _) => path,
        (Err(e), Some(p)) => {
            let p = p.clone();
            return cx.background_executor().spawn(read(p)).await.map_err(|_| e);
        }
        (Err(e), None) => return Err(e),
    };
    let Some(target) = cached else {
        return cx.background_executor().spawn(images::decode_cover_file(path, size())).await;
    };
    cx.background_executor()
        .spawn(async move {
            let kept = std::fs::create_dir_all(target.parent().unwrap())
                .and_then(|_| std::fs::rename(&path, &target).or_else(|_| std::fs::copy(&path, &target).map(|_| ())));
            if kept.is_err() {
                return images::decode_cover_file(path, size()).await;
            }
            let _ = std::fs::remove_file(&path);
            let result = read(target.clone()).await;
            if result.is_err() {
                let _ = std::fs::remove_file(&target); // an error page, not a cover
            }
            result
        })
        .await
}

/// The cover as downloaded, for viewing large.
pub async fn load_full(cx: &mut gpui::AsyncApp, url: &str) -> Option<Picture> {
    let path = cache_path(url)?;
    cx.background_executor().spawn(async move { images::decode_bytes(std::fs::read(path).ok()?, images::fit(1600, 2400)).await.ok() }).await
}

/// The folder or archive name of the lowest numbered chapter, by name among ties and unnumbered ones
pub fn earliest_chapter(chapters: &[Value]) -> Option<String> {
    chapters
        .iter()
        .map(|c| (chapter_number(c).unwrap_or(f64::INFINITY), chapter_name(c)))
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| natural(&a.1, &b.1)))
        .map(|(_, name)| name)
}

/// Names a series folder's own cover, and changes when anything at its top level is added, removed or replaced
pub fn local_key(series: &Path) -> String {
    let mut entries: Vec<_> = std::fs::read_dir(series)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name(), e.metadata().ok().map(|m| (m.len(), m.modified().ok()))))
        .collect();
    entries.sort();
    let mut hash = std::hash::DefaultHasher::new();
    entries.hash(&mut hash);
    format!("local:{}:{:016x}", series.display(), hash.finish())
}

/// Skips hidden files and the copies macOS adds to archives
fn visible(name: &str) -> bool {
    !name.split(['/', '\\']).any(|part| part.starts_with('.') || part == "__MACOSX")
}

fn cover_files(series: &Path) -> Vec<PathBuf> {
    let is_cover = |p: &PathBuf| p.is_file() && is_image(p) && p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cover"));
    let mut found: Vec<PathBuf> = std::fs::read_dir(series).into_iter().flatten().flatten().map(|e| e.path()).filter(is_cover).collect();
    found.sort();
    found
}

/// The first page of a downloaded chapter. One from an archive is kept in the cover cache, so it's opened once.
fn first_page(series: &Path, chapter: &str) -> Option<Vec<u8>> {
    let file_name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let dir = series.join(chapter);
    if dir.is_dir() {
        let page = images_in(&dir)?.into_iter().filter(|p| visible(&file_name(p))).min_by(|a, b| natural(&file_name(a), &file_name(b)))?;
        return std::fs::read(page).ok();
    }
    let archive = std::fs::read_dir(series).ok()?.flatten().map(|e| e.path()).find(|p| is_archive(p) && p.file_stem().is_some_and(|s| s == chapter))?;
    let meta = archive.metadata().ok()?;
    let cached = cache_path(&format!("page:{}:{}:{:?}", archive.display(), meta.len(), meta.modified().ok()));
    if let Some(bytes) = cached.as_ref().and_then(|p| std::fs::read(p).ok()) {
        return Some(bytes);
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).ok()?).ok()?;
    let name = zip
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| is_image(Path::new(n.as_ref())) && visible(n.as_ref()))
        .min_by(|a, b| natural(a.as_ref(), b.as_ref()))?
        .into_owned();
    let mut bytes = Vec::new();
    // Capped so a broken or hostile archive can't fill the memory
    zip.by_name(&name).ok()?.take(64 << 20).read_to_end(&mut bytes).ok()?;
    if let Some(target) = cached {
        let part = target.with_extension("part");
        let _ = std::fs::create_dir_all(target.parent()?).and_then(|_| std::fs::write(&part, &bytes)).and_then(|_| std::fs::rename(&part, &target));
    }
    Some(bytes)
}

/// `cover.<ext>` in the series folder, else the earliest chapter's first page. Only reads the folder.
async fn load_local(series: PathBuf, chapter: Option<String>) -> Result<Picture, String> {
    let size = || images::fill((CARD_W * 2.) as u32, (CARD_H * 2.) as u32);
    for file in cover_files(&series) {
        if let Ok(bytes) = std::fs::read(file) {
            if let Ok(picture) = images::decode_bytes(bytes, size()).await {
                return Ok(picture);
            }
        }
    }
    let page = chapter.and_then(|c| first_page(&series, &c)).ok_or_else(|| format!("{}: no cover or page", series.display()))?;
    images::decode_bytes(page, size()).await
}

/// A downloaded series' folder, its earliest chapter and the key its own cover is cached under
pub struct Folder {
    pub dir: PathBuf,
    pub chapter: Option<String>,
    pub key: String,
}

pub enum Fetch {
    Cover(Source),
    /// A series folder and its earliest chapter, for when the normal cover won't load
    Local(PathBuf, Option<String>),
    /// A custom local cover image file set via SeriesOverride.cover_path.
    File(PathBuf),
    Icon,
    /// A tracker's search result, fetched without an extension
    Thumb,
}

async fn fetch(how: Fetch, cx: &mut gpui::AsyncApp, url: &str) -> Result<Picture, String> {
    match how {
        Fetch::Cover(source) => load_cover(&source, cx, url).await,
        Fetch::Local(series, chapter) => cx.background_executor().spawn(load_local(series, chapter)).await,
        Fetch::File(path) => {
            cx.background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    images::decode_cover_bytes(bytes, images::fill((CARD_W * 2.) as u32, (CARD_H * 2.) as u32)).await
                })
                .await
        }
        Fetch::Thumb => {
            let url = url.to_string();
            cx.background_executor()
                .spawn(async move { images::decode_cover_bytes(crate::extensions::fetch_icon(&url)?, images::fill(88, 128)).await })
                .await
        }
        Fetch::Icon => {
            let url = url.to_string();
            cx.background_executor()
                .spawn(async move { images::decode_cover_bytes(crate::extensions::fetch_icon(&url)?, images::fill(88, 88)).await })
                .await
        }
    }
}

#[derive(Default)]
pub struct Covers {
    cache_gen: u64,
    requested: HashSet<String>,
    failed: HashSet<String>,
    /// Not on disk while its extension isn't loaded. Tried again once there's a source to fetch from.
    missing: HashSet<String>,
}

impl Covers {
    /// `get`, borrowing from a downloaded series' folder once the normal cover can't be loaded
    pub fn get_or_borrow<V: 'static>(
        &mut self,
        cache: &Entity<ImageCache>,
        how: Option<Fetch>,
        url: Option<&str>,
        folder: Option<&Folder>,
        field: fn(&mut V) -> &mut Covers,
        cx: &mut Context<V>,
    ) -> Option<Arc<RenderImage>> {
        let offline = how.is_none();
        let image = self.get(cache, how, url, field, cx);
        let gave_up = url.is_none_or(|u| self.failed.contains(u) || (offline && self.missing.contains(u)));
        match folder {
            Some(f) if image.is_none() && gave_up => self.get(cache, Some(Fetch::Local(f.dir.clone(), f.chapter.clone())), Some(&f.key), field, cx),
            _ => image,
        }
    }

    /// Returns an already-decoded cover without starting a background fetch (used for off-screen cards).
    pub fn peek(&self, cache: &Entity<ImageCache>, url: Option<&str>, cx: &gpui::App) -> Option<Arc<RenderImage>> {
        let url = url?;
        let cur_gen = covers_gen();
        if self.cache_gen != cur_gen {
            return None;
        }
        cache.read(cx).peek(url).and_then(|p| p.first().cloned())
    }

    /// The cover if it's decoded, otherwise starts loading it and redraws when it's in.
    pub fn get<V: 'static>(
        &mut self,
        cache: &Entity<ImageCache>,
        how: Option<Fetch>,
        url: Option<&str>,
        field: fn(&mut V) -> &mut Covers,
        cx: &mut Context<V>,
    ) -> Option<Arc<RenderImage>> {
        let cur_gen = covers_gen();
        if self.cache_gen != cur_gen {
            self.cache_gen = cur_gen;
            self.requested.clear();
            self.failed.clear();
            self.missing.clear();
        }
        let url = url?;
        let is_icon = matches!(how, Some(Fetch::Icon));
        let cached = if is_icon {
            cache.read(cx).get_icon(url)
        } else {
            cache.update(cx, |c, _| c.get(url))
        };
        if let Some(picture) = cached {
            return picture.first().cloned();
        }
        let offline = how.is_none();
        if self.failed.contains(url) || (offline && self.missing.contains(url)) || !self.requested.insert(url.to_string()) {
            return None;
        }
        let (url, cache) = (url.to_string(), cache.clone());
        cx.spawn(async move |this, cx| {
            let result = match how {
                Some(how) => fetch(how, cx, &url).await,
                // The extension is gone, so only a cover saved on disk can show.
                None => match cache_path(&url) {
                    Some(p) => cx.background_executor().spawn(async move { images::decode_cover_bytes(std::fs::read(&p).map_err(|e| e.to_string())?, images::fill((CARD_W * 2.) as u32, (CARD_H * 2.) as u32)).await }).await,
                    None => Err("no cached cover".into()),
                },
            };
            let _ = this.update(cx, |view, cx| {
                let covers = field(view);
                covers.requested.remove(&url);
                match result {
                    Ok(picture) => {
                        let evicted: Vec<Arc<RenderImage>> = if is_icon {
                            cache
                                .update(cx, |c, _| c.insert_icon(url, picture))
                                .into_iter()
                                .flat_map(|p| p.to_vec())
                                .collect()
                        } else {
                            cache.update(cx, |c, _| c.insert(url, picture))
                        };
                        drop_images(cx, None, evicted);
                    }
                    Err(_) if offline => {
                        covers.missing.insert(url);
                    }
                    Err(e) => {
                        tracing::warn!(target: "covers", "cover: {e}");
                        covers.failed.insert(url);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        None
    }
}

/// Shows the title in display caps until the image loads. `badge` is the count in the corner.
pub fn cover(image: Option<Arc<RenderImage>>, title: &str, w: f32, h: f32, badge: usize) -> AnyElement {
    cover_with_downloads(image, title, w, h, badge, 0, false)
}

pub fn download_icon(color: u32) -> gpui::Svg {
    gpui::svg().path("icons/downloaded.svg").flex_none().size(u(12.)).text_color(rgb(color))
}

fn pill() -> gpui::Div {
    div()
        .min_w(u(24.))
        .h(u(24.))
        .px(u(7.))
        .rounded(u(12.))
        .bg(rgb(theme::bg()))
        .flex()
        .items_center()
        .justify_center()
        .gap(u(4.))
        .font_family(crate::fonts::mono())
        .text_size(u(12.))
        .text_color(rgb(theme::text()))
}

/// Overlay badge for Browse and Global Search cards already in the user's library.
pub fn in_library_badge() -> AnyElement {
    div()
        .absolute()
        .top(u(8.))
        .left(u(8.))
        .h(u(22.))
        .px(u(8.))
        .rounded(u(11.))
        .bg(rgb(theme::accent()))
        .flex()
        .items_center()
        .gap(u(4.))
        .font_family(crate::fonts::mono())
        .text_size(u(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(theme::on(theme::accent())))
        .child(crate::check(10., theme::on(theme::accent())))
        .child("IN LIBRARY")
        .into_any_element()
}

/// Wraps a cover in a subtle dim + badge when it's already saved in the library.
pub fn mark_in_library(cover: AnyElement, in_library: bool) -> AnyElement {
    if !in_library {
        return cover;
    }
    div()
        .relative()
        .child(cover)
        .child(div().absolute().inset_0().rounded(u(4.)).bg(gpui::rgba(0x00000066)))
        .child(in_library_badge())
        .into_any_element()
}

/// A cover that also counts downloaded chapters, left of the badge.
pub fn cover_with_downloads(image: Option<Arc<RenderImage>>, title: &str, w: f32, h: f32, badge: usize, downloads: usize, reserve_icon: bool) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .w(u(w))
        .h(u(h))
        .rounded(u(4.))
        .overflow_hidden()
        .bg(rgb(theme::surface()))
        .map(|d| match image {
            Some(image) => d.child(img(image).size_full().object_fit(ObjectFit::Cover)),
            None => d.flex().items_end().p_3().child(
                div()
                    .font_family(crate::fonts::display())
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(u((w / 8.).clamp(14., 26.)))
                    .line_height(relative(1.))
                    .text_color(rgb(theme::text()))
                    .line_clamp(4)
                    .child(SharedString::from(title.to_uppercase())),
            ),
        })
        .when(badge > 0 || downloads > 0, |d| {
            d.child(
                div()
                    .absolute()
                    .top(u(8.))
                    .when(reserve_icon, |d| d.left(u(8.)).right(u(40.)).flex_wrap())
                    .when(!reserve_icon, |d| d.right(u(8.)).when(downloads > 0, |d| d.left(u(72.)).flex_wrap().justify_end()))
                    .flex()
                    .gap(u(4.))
                    .children((downloads > 0).then(|| pill().child(download_icon(theme::text())).child(downloads.to_string())))
                    .children((badge > 0).then(|| pill().child(badge.to_string()))),
            )
        })
        .into_any_element()
}

#[cfg(test)]
#[test]
fn a_series_folder_stands_in_for_its_cover() {
    let ch = |name: &str| json!({ "name": name });
    assert_eq!(earliest_chapter(&[ch("Chapter 10"), ch("Extra"), ch("Chapter 2")]).as_deref(), Some("Chapter 2"));
    assert_eq!(earliest_chapter(&[ch("Vol 10"), ch("Vol 2")]).as_deref(), Some("Vol 2"));

    let root = std::env::temp_dir().join(format!("nano-cover-test-{}", std::process::id()));
    let pages = root.join("Chapter 1");
    std::fs::create_dir_all(&pages).unwrap();
    for name in ["10.jpg", "2.jpg", "._1.jpg", "ComicInfo.xml"] {
        std::fs::write(pages.join(name), name).unwrap();
    }
    assert_eq!(first_page(&root, "Chapter 1").unwrap(), b"2.jpg");

    let mut zip = zip::ZipWriter::new(std::fs::File::create(root.join("Chapter 2.CBZ")).unwrap());
    for name in ["__MACOSX/0.jpg", "p10.png", "p9.png", ".hidden.png"] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, name.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    assert_eq!(first_page(&root, "Chapter 2").unwrap(), b"p9.png");

    let before = local_key(&root);
    assert!(cover_files(&root).is_empty());
    std::fs::write(root.join("Cover.JPG"), b"art").unwrap();
    assert_eq!(cover_files(&root), [root.join("Cover.JPG")]);
    assert_ne!(local_key(&root), before);
    let _ = std::fs::remove_dir_all(&root);
}

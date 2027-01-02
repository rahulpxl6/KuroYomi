//! Chapters saved for reading offline, laid out like Mihon's so the folders mean the same in both apps:
//! `<downloads>/<Source (LANG)>/<Series title>/<scanlator>_<chapter>/001.jpg`.
//! Chapters download into `<name>_tmp` and get renamed when done, so a half-finished one never looks complete.

use crate::Source;
use gpui::{App, AppContext, AsyncApp, Context, Entity, Global};
use image::{DynamicImage, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};

static DEFAULT: OnceLock<PathBuf> = OnceLock::new();
static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static CBZ: AtomicBool = AtomicBool::new(false);
static CONCURRENCY: AtomicUsize = AtomicUsize::new(2);
static PAGE_CONCURRENCY: AtomicUsize = AtomicUsize::new(2);
static SOURCES_LIMIT: AtomicU32 = AtomicU32::new(0);
static PAGE_DELAY_MS: AtomicU32 = AtomicU32::new(0);
static SKIP_QUEUE_RETRY: AtomicBool = AtomicBool::new(false);
static DATA_SAVER: AtomicBool = AtomicBool::new(false);
static DATA_SAVER_QUALITY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(65);
static CBZ_PASSWORD: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new(String::new()));
static ARCHIVE_PASSWORDS: LazyLock<RwLock<HashMap<String, String>>> = LazyLock::new(|| RwLock::new(HashMap::new()));
static COMPRESS_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static DISK_GEN: AtomicU64 = AtomicU64::new(0);
static INDEX_READY: AtomicBool = AtomicBool::new(false);

const TMP: &str = "_tmp";
const SIDECAR: &str = "nano.json";
const MAX_COMPRESS_PIXELS: u64 = 24_000_000;
const MAX_COMPRESS_WIDTH: u32 = 8_192;
const MAX_COMPRESS_HEIGHT: u32 = 16_384;
const MAX_COMPRESS_ALLOC: u64 = 192 * 1024 * 1024;
const DISK_RESERVE_BYTES: u64 = 256 * 1024 * 1024;
const PER_CHAPTER_ESTIMATE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_BATCH_PREFLIGHT_BYTES: u64 = 1536 * 1024 * 1024;

pub const ENCRYPTED_ARCHIVE_PREFIX: &str = "Encrypted archive:";

/// Key uniquely identifying a download job across sources sharing chapter URLs.
pub type JobKey = (String, String);

/// How a finished chapter is stored: a folder of page images, or one CBZ archive.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Pages,
    Cbz,
}

/// Mihon's limit, less room for its optional hash suffix and ".cbz".
const MAX_NAME_BYTES: usize = 240 - 11;
/// Conservative Windows MAX_PATH budget minus room for `/00001.webp` or `.cbz.part` and `_tmp`.
const MAX_PATH_BUDGET: usize = 248 - 16;

pub fn is_password_error(err: &str) -> bool {
    err.starts_with(ENCRYPTED_ARCHIVE_PREFIX)
}

pub fn set_dir(dir: PathBuf) {
    let _ = DEFAULT.set(dir.clone());
    *DIR.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    INDEX_READY.store(false, Ordering::Relaxed);
}

pub fn default_dir() -> Option<PathBuf> {
    DEFAULT.get().cloned()
}

/// Applies the saved settings. An empty folder means the default one.
pub fn apply(folder: &str, format: Format) {
    let resolved = crate::portable::resolve(folder);
    let next = if folder.trim().is_empty() || resolved.as_os_str().is_empty() {
        default_dir()
    } else {
        Some(resolved)
    };
    let changed = {
        let mut guard = DIR.write().unwrap_or_else(|e| e.into_inner());
        let diff = *guard != next;
        *guard = next;
        diff
    };
    CBZ.store(format == Format::Cbz, Ordering::Relaxed);
    if changed {
        INDEX_READY.store(false, Ordering::Relaxed);
        let _ = crate::cache_db::dl_index_clear();
    }
    DISK_GEN.fetch_add(1, Ordering::Relaxed);
}

pub fn set_concurrency(n: u32) {
    let clamped = if n == 0 { 2 } else { n.clamp(1, 4) as usize };
    CONCURRENCY.store(clamped, Ordering::Relaxed);
}

pub fn set_page_concurrency(n: u32) {
    let clamped = if n == 0 { 2 } else { n.clamp(1, 3) as usize };
    PAGE_CONCURRENCY.store(clamped, Ordering::Relaxed);
}

/// Max distinct sources downloading simultaneously (`0` = no extra limit beyond chapter concurrency).
pub fn set_sources_limit(n: u32) {
    SOURCES_LIMIT.store(n.min(10), Ordering::Relaxed);
}

/// Optional delay in milliseconds between page fetches inside each worker (`0` = off).
pub fn set_page_delay_ms(ms: u32) {
    PAGE_DELAY_MS.store(ms.min(5000), Ordering::Relaxed);
}

pub fn set_skip_queue_retry(on: bool) {
    SKIP_QUEUE_RETRY.store(on, Ordering::Relaxed);
}

pub fn set_cbz_password(pw: &str) {
    *CBZ_PASSWORD.write().unwrap_or_else(|e| e.into_inner()) = pw.to_owned();
}

pub fn cbz_password() -> String {
    CBZ_PASSWORD.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Normalizes an archive path so `\\?\` long paths and normal paths share one password-memory key.
pub fn archive_key(path: &Path) -> String {
    let canon = std::fs::canonicalize(crate::fs_util::long_path(path)).unwrap_or_else(|_| path.to_path_buf());
    let s = canon.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\UNC\").map_or_else(
        || s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
        |rest| format!(r"\\{rest}"),
    );
    #[cfg(windows)]
    {
        stripped.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        stripped
    }
}

pub fn set_archive_passwords(map: &BTreeMap<String, String>) {
    let mut guard = ARCHIVE_PASSWORDS.write().unwrap_or_else(|e| e.into_inner());
    guard.clear();
    for (k, v) in map {
        if !k.is_empty() && !v.is_empty() {
            guard.insert(k.clone(), v.clone());
        }
    }
}

pub fn set_archive_password(path: &Path, pw: &str) {
    let key = archive_key(path);
    let mut guard = ARCHIVE_PASSWORDS.write().unwrap_or_else(|e| e.into_inner());
    if pw.is_empty() {
        guard.remove(&key);
    } else {
        guard.insert(key, pw.to_owned());
    }
}

/// Looks up the remembered per-archive password first, falling back to the global CBZ password.
pub fn archive_password_for(path: &Path) -> String {
    let key = archive_key(path);
    if let Some(pw) = ARCHIVE_PASSWORDS.read().unwrap_or_else(|e| e.into_inner()).get(&key)
        && !pw.is_empty()
    {
        return pw.clone();
    }
    cbz_password()
}

pub fn set_data_saver(on: bool, quality: u32) {
    DATA_SAVER.store(on, Ordering::Relaxed);
    let q = if quality == 0 { 65 } else { quality.clamp(40, 90) } as u8;
    DATA_SAVER_QUALITY.store(q, Ordering::Relaxed);
}

fn has_transparent_pixels(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    match img {
        DynamicImage::ImageRgba8(b) => b.pixels().any(|p| p[3] < 255),
        DynamicImage::ImageLumaA8(b) => b.pixels().any(|p| p[1] < 255),
        DynamicImage::ImageRgba16(b) => b.pixels().any(|p| p[3] < u16::MAX),
        DynamicImage::ImageLumaA16(b) => b.pixels().any(|p| p[1] < u16::MAX),
        DynamicImage::ImageRgba32F(b) => b.pixels().any(|p| p[3] < 1.0),
        _ => true,
    }
}

fn is_animated_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 21 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" && &bytes[12..16] == b"VP8X" && (bytes[20] & 0x02) != 0
}

fn maybe_compress_page(bytes: Vec<u8>) -> Vec<u8> {
    if !DATA_SAVER.load(Ordering::Relaxed) || bytes.len() < 180 * 1024 {
        return bytes;
    }
    // Preserve animated GIFs/WebPs and modern formats that are already tightly compressed.
    if matches!(detect_image_ext(&bytes), Some("gif" | "jxl" | "heic" | "heif")) || is_animated_webp(&bytes) {
        return bytes;
    }
    let quality = DATA_SAVER_QUALITY.load(Ordering::Relaxed).clamp(40, 90);
    // Serialize compression to prevent concurrent full-bitmap RAM spikes across page workers.
    let _guard = COMPRESS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(MAX_COMPRESS_WIDTH);
    limits.max_image_height = Some(MAX_COMPRESS_HEIGHT);
    limits.max_alloc = Some(MAX_COMPRESS_ALLOC);
    let Ok(mut dim_reader) = ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format() else {
        return bytes;
    };
    dim_reader.limits(limits.clone());
    let Ok((w, h)) = dim_reader.into_dimensions() else {
        return bytes;
    };
    if w == 0 || h == 0 || (w as u64).saturating_mul(h as u64) > MAX_COMPRESS_PIXELS {
        return bytes;
    }
    let Ok(mut reader) = ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format() else {
        return bytes;
    };
    reader.limits(limits);
    let Ok(img) = reader.decode() else { return bytes };
    // Never flatten transparent pages onto black JPEG backgrounds.
    if has_transparent_pixels(&img) {
        return bytes;
    }
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    let ok = match img {
        DynamicImage::ImageRgb8(ref rgb) => enc.encode_image(rgb).is_ok(),
        DynamicImage::ImageLuma8(ref gray) => enc.encode_image(gray).is_ok(),
        other => {
            let rgb = other.into_rgb8();
            enc.encode_image(&rgb).is_ok()
        }
    };
    if ok && out.len() + 16 * 1024 < bytes.len() {
        out
    } else {
        bytes
    }
}

/// Goes up when the chapters on disk may have changed.
pub fn disk_gen() -> u64 {
    DISK_GEN.load(Ordering::Relaxed)
}

pub fn bump_disk_gen() {
    DISK_GEN.fetch_add(1, Ordering::Relaxed);
}

/// Rebuilds the `cache.db` download index from disk, bumps `DISK_GEN`, and returns chapter count.
pub fn reindex() -> usize {
    let found = refresh_index_all();
    DISK_GEN.fetch_add(1, Ordering::Relaxed);
    found.iter().map(|f| f.names.len()).sum()
}

pub fn dir() -> Option<PathBuf> {
    DIR.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn utf16_len(path: &Path) -> usize {
    path.to_string_lossy().encode_utf16().count()
}

fn case_key(s: &str) -> String {
    s.to_lowercase()
}

fn invalid_placeholder(max_bytes: usize) -> String {
    if max_bytes == 0 {
        String::new()
    } else if max_bytes < 9 {
        "_".repeat(max_bytes)
    } else {
        "(invalid)".into()
    }
}

/// Returns the byte index where the extension begins (or `name.len()`) when the trimmed stem is a Windows reserved device name.
fn windows_reserved_stem_end(name: &str) -> Option<usize> {
    let dot = name.find('.').unwrap_or(name.len());
    let stem = name[..dot].trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "COM\u{00B9}"
            | "COM\u{00B2}"
            | "COM\u{00B3}"
            | "LPT\u{00B9}"
            | "LPT\u{00B2}"
            | "LPT\u{00B3}"
    );
    reserved.then_some(dot)
}

/// Mihon's `DiskUtil.buildValidFilename`: no FAT-invalid characters, no leading/trailing dots and spaces,
/// UTF-8 safe byte truncation, re-trimmed after truncation, and safe around Windows reserved names (including dotted stems and `max_bytes < 9`).
pub fn valid_name(name: &str, max_bytes: usize) -> String {
    if max_bytes == 0 {
        return String::new();
    }
    let name = name.trim_matches(|c| c == '.' || c == ' ');
    if name.is_empty() {
        return invalid_placeholder(max_bytes);
    }
    let mut out = String::with_capacity(name.len().min(max_bytes));
    for c in name.chars() {
        let bad = c <= '\u{1f}' || c == '\u{7f}' || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|');
        let c = if bad { '_' } else { c };
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    let trimmed = out.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return invalid_placeholder(max_bytes);
    }
    let mut final_name = trimmed.to_string();
    if let Some(dot) = windows_reserved_stem_end(&final_name) {
        let mut stem = final_name[..dot].trim_end_matches(' ').to_string();
        let rest = final_name[dot..].to_string();
        // Insert `_` right after the reserved stem (so `nul.txt` becomes `nul_.txt` and `CON .txt` becomes `CON_.txt`).
        while !stem.is_empty() && stem.len() + 1 + rest.len() > max_bytes {
            stem.pop();
        }
        let candidate = if stem.is_empty() {
            let mut r = "_".to_string();
            for ch in rest.chars() {
                if r.len() + ch.len_utf8() > max_bytes {
                    break;
                }
                r.push(ch);
            }
            r
        } else {
            format!("{stem}_{rest}")
        };
        let cleaned = candidate.trim_end_matches(['.', ' ']);
        final_name = if cleaned.is_empty() {
            invalid_placeholder(max_bytes)
        } else {
            cleaned.to_string()
        };
    }
    final_name
}

/// Computes a safe max length for the series folder inside `src_dir` using UTF-16 code units.
pub fn series_name_budget(src_dir: &Path) -> usize {
    let root_used = utf16_len(src_dir) + 1;
    240usize.min(MAX_PATH_BUDGET.saturating_sub(root_used).saturating_sub(32).max(24))
}

/// Computes a safe max byte length for the chapter folder/archive inside `series_dir` so full Windows paths stay Explorer-friendly.
pub fn chapter_byte_budget(series_dir: &Path) -> usize {
    let used = utf16_len(series_dir) + 1;
    let remaining = MAX_PATH_BUDGET.saturating_sub(used);
    MAX_NAME_BYTES.min(remaining.max(24))
}

/// Exact base-name match for `<Source Name> (<LANG>)` folders, preventing prefix collisions like `"Manga ("` matching `"Manga (Sub) (EN)"`.
pub fn folder_matches_source_name(dir_name: &str, source_name: &str) -> bool {
    let clean = valid_name(source_name, 240);
    if let Some((base, lang_paren)) = dir_name.rsplit_once(" (")
        && let Some(lang) = lang_paren.strip_suffix(')')
        && !lang.is_empty()
    {
        return base.eq_ignore_ascii_case(&clean);
    }
    false
}

fn dir_has_source_id(src_dir: &Path, source_id: &str) -> bool {
    let Ok(children) = std::fs::read_dir(crate::fs_util::long_path(src_dir)) else { return false };
    for entry in children.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let sidecar = p.join(SIDECAR);
        if let Ok(bytes) = std::fs::read(crate::fs_util::long_path(&sidecar))
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && val["source_id"].as_str() == Some(source_id)
        {
            return true;
        }
    }
    false
}

/// "Name (LANG)", like Mihon's `HttpSource.toString`. When a removed extension's language is unknown,
/// match exact `source_id` in sidecar metadata first, else exact `Name (LANG)` base-name match.
fn source_dir(source: &Source) -> Option<PathBuf> {
    let root = dir()?;
    if !source.lang.is_empty() {
        return Some(root.join(valid_name(&format!("{} ({})", source.name, source.lang.to_uppercase()), 240)));
    }
    let candidates: Vec<PathBuf> = std::fs::read_dir(crate::fs_util::long_path(&root))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| folder_matches_source_name(n, &source.name))
        })
        .collect();
    if let Some(exact) = candidates.iter().find(|p| dir_has_source_id(p, &source.id)) {
        return Some(exact.clone());
    }
    (candidates.len() == 1).then(|| candidates[0].clone())
}

pub fn series_dir(source: &Source, title: &str) -> Option<PathBuf> {
    let src_dir = source_dir(source)?;
    let budget = series_name_budget(&src_dir);
    Some(src_dir.join(valid_name(title, budget)))
}

/// Returns the active chapter filename budget for `(source, title)`, falling back to `MAX_NAME_BYTES`.
pub fn chapter_budget_for(source: &Source, title: &str) -> usize {
    series_dir(source, title).map_or(MAX_NAME_BYTES, |d| chapter_byte_budget(&d))
}

/// Mihon's chapter folder name: "scanlator_name", or just the name, truncated safely for Windows paths.
pub fn chapter_name_in(chapter: &Value, max_bytes: usize) -> String {
    let name = chapter["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("Chapter");
    match chapter["scanlator"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(group) => valid_name(&format!("{group}_{name}"), max_bytes),
        None => valid_name(name, max_bytes),
    }
}

pub fn chapter_name(chapter: &Value) -> String {
    chapter_name_in(chapter, MAX_NAME_BYTES)
}

/// Returns the exact entry name in `on_disk` matching `chapter` under either its path-budgeted name or legacy name (case-insensitively for NTFS).
pub fn matched_chapter_name(on_disk: &HashSet<String>, budget: usize, chapter: &Value) -> Option<String> {
    let budgeted = chapter_name_in(chapter, budget);
    if on_disk.contains(&budgeted) {
        return Some(budgeted);
    }
    let legacy = chapter_name(chapter);
    if on_disk.contains(&legacy) {
        return Some(legacy);
    }
    let b_low = case_key(&budgeted);
    let l_low = case_key(&legacy);
    on_disk.iter().find(|n| {
        let k = case_key(n);
        k == b_low || k == l_low
    }).cloned()
}

/// Checks whether `on_disk` contains `chapter` under either its path-budgeted name or unbudgeted legacy name (case-insensitively for NTFS).
pub fn contains_chapter(on_disk: &HashSet<String>, budget: usize, chapter: &Value) -> bool {
    matched_chapter_name(on_disk, budget, chapter).is_some()
}

fn dir_has_image(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return false };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && is_image(&p) {
            return true;
        }
    }
    false
}

/// Finished chapters in a series folder, by name: a non-empty folder of images or a `.cbz`/`.zip` archive.
/// Empty directories and `_tmp` staging folders are skipped, and NTFS case collisions are deduplicated.
fn chapter_names(dir: &Path) -> HashSet<String> {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return HashSet::new() };
    let mut out = HashSet::new();
    let mut seen_lower = HashSet::new();
    let mut items: Vec<(bool, String)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().into_string().ok()?;
            if path.is_dir() {
                if name.ends_with(TMP) || !dir_has_image(&path) {
                    return None;
                }
                return Some((true, name));
            }
            if is_archive(&path) {
                let stem = path.file_stem()?.to_str()?.to_string();
                return Some((false, stem));
            }
            None
        })
        .collect();
    // Prefer folders deterministically over duplicate archive stems differing only in case.
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, name) in items {
        if seen_lower.insert(case_key(&name)) {
            out.insert(name);
        }
    }
    out
}

fn dir_has_temp_artifacts(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return false };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(TMP) || name.ends_with(".cbz.part") || name.ends_with(".zip.part") {
            return true;
        }
    }
    false
}

pub fn is_archive(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "cbz" | "zip"))
}

/// Checks whether a CBZ/ZIP archive contains any encrypted entries (reads central directory only).
pub fn archive_is_encrypted(p: &Path) -> bool {
    let Ok(f) = std::fs::File::open(crate::fs_util::long_path(p)) else { return false };
    let Ok(mut zip) = zip::ZipArchive::new(f) else { return false };
    for i in 0..zip.len().min(64) {
        if let Ok(entry) = zip.by_index_raw(i)
            && entry.encrypted()
        {
            return true;
        }
    }
    false
}

/// The finished chapters of a series, by name.
pub fn downloaded(source: &Source, title: &str) -> HashSet<String> {
    series_dir(source, title).map(|d| chapter_names(&d)).unwrap_or_default()
}

fn find_chapter_entry(series: &Path, chapter: &Value) -> Option<(PathBuf, bool)> {
    let budget = chapter_byte_budget(series);
    let mut candidates = vec![chapter_name_in(chapter, budget)];
    let legacy = chapter_name(chapter);
    if legacy != candidates[0] {
        candidates.push(legacy);
    }
    for name in &candidates {
        let d = series.join(name);
        if crate::fs_util::long_path(&d).is_dir() && dir_has_image(&d) {
            return Some((d, true));
        }
        for ext in ["cbz", "zip"] {
            let a = series.join(format!("{name}.{ext}"));
            if crate::fs_util::long_path(&a).is_file() {
                return Some((a, false));
            }
        }
    }
    // NTFS case-insensitive fallback (e.g., metadata casing changed after download).
    let wanted: HashSet<String> = candidates.into_iter().map(|c| case_key(&c)).collect();
    let entries = std::fs::read_dir(crate::fs_util::long_path(series)).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() && !name.ends_with(TMP) && wanted.contains(&case_key(&name)) && dir_has_image(&p) {
            return Some((p, true));
        }
        if is_archive(&p)
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            && wanted.contains(&case_key(stem))
        {
            return Some((p, false));
        }
    }
    None
}

/// Returns the archive path for a downloaded CBZ/ZIP chapter, if present (used for password prompts).
pub fn chapter_archive_path(source: &Source, title: &str, chapter: &Value) -> Option<PathBuf> {
    let series = series_dir(source, title)?;
    let (path, is_dir) = find_chapter_entry(&series, chapter)?;
    (!is_dir).then_some(path)
}

/// A downloaded chapter's page files in reading order, surfacing explicit password errors for encrypted CBZ/ZIP archives.
pub fn local_pages_checked(source: &Source, title: &str, chapter: &Value) -> Result<Option<Vec<PathBuf>>, String> {
    let Some(series) = series_dir(source, title) else { return Ok(None) };
    let Some((path, is_dir)) = find_chapter_entry(&series, chapter) else { return Ok(None) };
    if is_dir {
        return Ok(images_in(&path));
    }
    extract_checked(&path).map(Some)
}

pub fn images_in(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut pages: Vec<PathBuf> = std::fs::read_dir(crate::fs_util::long_path(dir))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_image(p))
        .collect();
    pages.sort_by(|a, b| crate::chapter_num::natural_cmp_path(a, b));
    (!pages.is_empty()).then_some(pages)
}

/// Natural locale-aware ordering delegated to the shared `chapter_num` collator.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    crate::chapter_num::natural_cmp(a, b)
}

pub fn is_image(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "jxl" | "bmp" | "heic" | "heif"
        )
    })
}

/// Detects common manga/manhwa image formats including JXL and HEIF/HEIC (which `image::guess_format` misses).
pub fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0x0a]) || bytes.starts_with(b"\x00\x00\x00\x0CJXL \x0D\x0A\x87\x0A") {
        return Some("jxl");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let major = &bytes[8..12];
        if matches!(major, b"avif" | b"avis") {
            return Some("avif");
        }
        if matches!(major, b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs") {
            return Some("heic");
        }
        if matches!(major, b"mif1" | b"msf1") {
            let box_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
            let end = if box_len == 0 {
                bytes.len()
            } else if box_len < 16 {
                12
            } else {
                box_len.min(bytes.len())
            };
            if end > 16 {
                let compat = &bytes[16..end];
                if compat.as_chunks::<4>().0.iter().any(|b| matches!(b, b"avif" | b"avis")) {
                    return Some("avif");
                }
                if compat.as_chunks::<4>().0.iter().any(|b| matches!(b, b"heic" | b"heix" | b"hevc" | b"hevx")) {
                    return Some("heic");
                }
            }
            return Some("heif");
        }
    }
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Jpeg => Some("jpg"),
        image::ImageFormat::Png => Some("png"),
        image::ImageFormat::Gif => Some("gif"),
        image::ImageFormat::WebP => Some("webp"),
        image::ImageFormat::Avif => Some("avif"),
        image::ImageFormat::Bmp => Some("bmp"),
        _ => None,
    }
}

/// Verifies a page buffer is non-empty and not obviously truncated before keeping it on disk.
pub fn is_page_complete(bytes: &[u8], ext: &str) -> bool {
    if bytes.is_empty() {
        return false;
    }
    match ext {
        "jpg" | "jpeg" => {
            if bytes.len() < 4 || !bytes.starts_with(&[0xFF, 0xD8]) {
                return false;
            }
            let tail = &bytes[bytes.len().saturating_sub(1024)..];
            tail.windows(2).any(|w| w == [0xFF, 0xD9])
        }
        "png" => {
            if bytes.len() < 24 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return false;
            }
            let tail = &bytes[bytes.len().saturating_sub(64)..];
            tail.windows(8).any(|w| w == b"IEND\xaeB`\x82")
        }
        "gif" => {
            if bytes.len() < 14 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
                return false;
            }
            bytes.iter().rev().find(|b| !b.is_ascii_whitespace()).is_some_and(|&b| b == 0x3B)
        }
        "webp" => {
            if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
                return false;
            }
            let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
            declared > 0 && bytes.len() >= declared.saturating_add(8)
        }
        "bmp" => {
            if bytes.len() < 26 || &bytes[0..2] != b"BM" {
                return false;
            }
            let declared = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
            declared == 0 || bytes.len() >= declared
        }
        "jxl" | "avif" | "heic" | "heif" => bytes.len() >= 16,
        _ => true,
    }
}

fn is_valid_cached_page(path: &Path) -> bool {
    let lp = crate::fs_util::long_path(path);
    let Ok(meta) = std::fs::metadata(&lp) else { return false };
    if meta.len() == 0 || meta.len() > MAX_EXTRACT_ENTRY_BYTES {
        return false;
    }
    let Ok(bytes) = std::fs::read(&lp) else { return false };
    let Some(ext) = detect_image_ext(&bytes) else { return false };
    is_page_complete(&bytes, ext)
}

fn extract_base() -> PathBuf {
    // A portable copy leaves no unpacked pages behind on the computer it visits.
    crate::portable::data().map_or_else(std::env::temp_dir, |d| d.join("tmp")).join("nano-cbz")
}

/// Per-instance scratch folder so concurrent app instances never wipe each other's unpacked archives.
fn extract_root() -> PathBuf {
    extract_base().join(format!("pid-{}", std::process::id()))
}

const MAX_EXTRACT_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_EXTRACT_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_EXTRACT_ENTRIES: usize = 5000;

fn copy_capped(reader: impl std::io::Read, writer: &mut impl std::io::Write, limit: u64) -> Option<u64> {
    let copied = std::io::copy(&mut reader.take(limit + 1), writer).ok()?;
    (copied <= limit).then_some(copied)
}

fn extract_with_limits_checked(
    archive: &Path,
    out: &Path,
    max_entry: u64,
    max_total: u64,
    max_entries: usize,
) -> Result<Vec<PathBuf>, String> {
    let lp_archive = crate::fs_util::long_path(archive);
    let file = std::fs::File::open(&lp_archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Archive error: {e}"))?;
    if zip.len() > max_entries {
        return Err("Archive has too many entries".into());
    }
    let mut entries: Vec<(String, usize, bool)> = (0..zip.len())
        .filter_map(|i| {
            let file = zip.by_index_raw(i).ok()?;
            let name = file.name().ok()?;
            (!file.is_dir() && is_image(Path::new(name.as_ref()))).then(|| (name.into_owned(), i, file.encrypted()))
        })
        .collect();
    entries.sort_by(|a, b| crate::chapter_num::natural_cmp_filename(&a.0, &b.0));
    if entries.is_empty() {
        return Err("Archive has no readable images".into());
    }
    let part = out.with_extension("part");
    let lp_part = crate::fs_util::long_path(&part);
    let _ = std::fs::remove_dir_all(&lp_part);
    std::fs::create_dir_all(&lp_part).map_err(|e| e.to_string())?;
    let cleanup = |err: String| -> Result<Vec<PathBuf>, String> {
        let _ = std::fs::remove_dir_all(&lp_part);
        Err(err)
    };
    let pw = archive_password_for(archive);
    let mut total = 0u64;
    for (n, (name, i, encrypted)) in entries.iter().enumerate() {
        let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()).filter(|e| e.bytes().all(|b| b.is_ascii_alphanumeric())) else {
            return cleanup("Archive contains an unsupported image extension".into());
        };
        let remaining = max_total.saturating_sub(total);
        let limit = max_entry.min(remaining);
        let dest = lp_part.join(format!("{n:05}.{ext}"));
        let mut out_file = match std::fs::File::create(&dest) {
            Ok(f) => f,
            Err(e) => return cleanup(e.to_string()),
        };
        let copied = if *encrypted {
            if pw.is_empty() {
                return cleanup(format!("{ENCRYPTED_ARCHIVE_PREFIX} password required"));
            }
            match zip.by_index_decrypt(*i, pw.as_bytes()) {
                Ok(zf) => match copy_capped(zf, &mut out_file, limit) {
                    Some(c) => c,
                    None => return cleanup("Archive exceeds extraction size limit".into()),
                },
                Err(zip::result::ZipError::InvalidPassword) => {
                    return cleanup(format!("{ENCRYPTED_ARCHIVE_PREFIX} wrong password"));
                }
                Err(e) => {
                    return cleanup(format!("{ENCRYPTED_ARCHIVE_PREFIX} {e}"));
                }
            }
        } else {
            let zf = match zip.by_index(*i) {
                Ok(z) => z,
                Err(e) => return cleanup(format!("Archive read failed: {e}")),
            };
            match copy_capped(zf, &mut out_file, limit) {
                Some(c) => c,
                None => return cleanup("Archive exceeds extraction size limit".into()),
            }
        };
        total = total.saturating_add(copied);
    }
    if let Err(e) = crate::fs_util::rename_retry(&part, out) {
        return cleanup(e.to_string());
    }
    images_in(out).ok_or_else(|| "Archive has no readable images".into())
}

/// Unpacks an archive's pages to this process's scratch folder using stable FNV-1a hashing.
fn extract_checked(archive: &Path) -> Result<Vec<PathBuf>, String> {
    let meta = crate::fs_util::long_path(archive).metadata().map_err(|e| format!("{}: {e}", archive.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let key = format!("{}|{}|{mtime}", archive.to_string_lossy(), meta.len());
    let out = extract_root().join(format!("{:016x}", crate::fnv(&key)));
    if let Some(pages) = images_in(&out) {
        return Ok(pages);
    }
    extract_with_limits_checked(archive, &out, MAX_EXTRACT_ENTRY_BYTES, MAX_EXTRACT_TOTAL_BYTES, MAX_EXTRACT_ENTRIES)
}

#[cfg(test)]
fn extract(archive: &Path) -> Option<Vec<PathBuf>> {
    extract_checked(archive).ok()
}

/// Packs a chapter's pages into an archive (optionally AES-256 encrypted when `cbz_password` is configured).
fn pack(pages: &Path, archive: &Path) -> Result<(), String> {
    let files = images_in(pages).ok_or("no pages to pack")?;
    let lp_archive = crate::fs_util::long_path(archive);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&lp_archive).map_err(|e| e.to_string())?);
    let pw = cbz_password();
    let base_opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let options = if !pw.is_empty() {
        base_opts.with_aes_encryption(zip::AesMode::Aes256, &pw)
    } else {
        base_opts
    };
    for path in files {
        zip.start_file(path.file_name().and_then(|n| n.to_str()).unwrap_or("page"), options)
            .map_err(|e| e.to_string())?;
        let mut src = std::fs::File::open(crate::fs_util::long_path(&path)).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, &mut zip).map_err(|e| e.to_string())?;
    }
    zip.finish().map(drop).map_err(|e| e.to_string())
}

fn try_remove_empty_parents(series: &Path) {
    let lp_series = crate::fs_util::long_path(series);
    if std::fs::remove_dir(&lp_series).is_ok()
        && let Some(src_dir) = lp_series.parent()
    {
        let _ = std::fs::remove_dir(src_dir);
    }
}

fn prune_sidecar_in_dir(dir: &Path, remaining_names: &HashSet<String>) {
    let _guard = SIDECAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(SIDECAR);
    let lp_path = crate::fs_util::long_path(&path);
    if remaining_names.is_empty() && !dir_has_temp_artifacts(dir) {
        let _ = std::fs::remove_file(&lp_path);
        try_remove_empty_parents(dir);
        return;
    }
    let Ok(bytes) = std::fs::read(&lp_path) else { return };
    let Ok(mut saved) = serde_json::from_slice::<Value>(&bytes) else { return };
    let Some(chapters) = saved["chapters"].as_array().cloned() else { return };
    let budget = chapter_byte_budget(dir);
    let remaining_lower: HashSet<String> = remaining_names.iter().map(|n| case_key(n)).collect();
    let kept: Vec<Value> = chapters
        .iter()
        .filter(|c| {
            let b = case_key(&chapter_name_in(c, budget));
            let l = case_key(&chapter_name(c));
            remaining_lower.contains(&b) || remaining_lower.contains(&l)
        })
        .cloned()
        .collect();
    if kept.len() != chapters.len() {
        saved["chapters"] = Value::Array(kept);
        let _ = crate::fs_util::atomic_write(&path, saved.to_string());
    }
}

/// Releases cached ZIP file handles for any `.cbz`/`.zip` directly inside `dir` so Windows allows deletion.
pub fn release_archives_in_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(dir)) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && is_archive(&p) {
            crate::local::release_cached_archives(Some(&p));
        }
    }
}

/// Removes only in-progress staging artifacts (`_tmp`, `.cbz.part`, `.zip.part`) for a cancelled chapter,
/// never deleting an already-finished chapter folder or archive on disk.
pub fn delete_staging(source: &Source, title: &str, chapter: &Value) {
    if let Some(dir) = series_dir(source, title) {
        delete_staging_in_dir(&dir, chapter);
    }
}

fn delete_staging_in_dir(dir: &Path, chapter: &Value) {
    let budget = chapter_byte_budget(dir);
    let mut names = vec![chapter_name_in(chapter, budget)];
    let legacy = chapter_name(chapter);
    if legacy != names[0] {
        names.push(legacy);
    }
    for name in names {
        let _ = std::fs::remove_dir_all(crate::fs_util::long_path(&dir.join(format!("{name}{TMP}"))));
        let _ = std::fs::remove_file(crate::fs_util::long_path(&dir.join(format!("{name}.cbz.part"))));
        let _ = std::fs::remove_file(crate::fs_util::long_path(&dir.join(format!("{name}.zip.part"))));
    }
}

pub fn delete(source: &Source, title: &str, chapter: &Value) {
    let _ = delete_checked(source, title, chapter);
}

/// Deletes a chapter folder/archive and staging files, returning `true` when the series folder existed
/// and every matching target path was removed (or already absent).
pub fn delete_checked(source: &Source, title: &str, chapter: &Value) -> bool {
    let Some(dir) = series_dir(source, title) else {
        tracing::warn!(target: "downloads", "cannot resolve series dir for '{}' ({})", title, source.id);
        return false;
    };
    delete_chapter_in_dir(&dir, chapter)
}

/// Deletes a chapter directly inside the known series folder `dir`, pruning `nano.json` and updating `cache.db`.
pub fn delete_chapter_in_dir(dir: &Path, chapter: &Value) -> bool {
    if !crate::fs_util::long_path(dir).is_dir() {
        tracing::warn!(target: "downloads", "series dir missing during delete: {}", dir.display());
        return false;
    }
    let ok = delete_in_dir(dir, chapter);
    let remaining = chapter_names(dir);
    prune_sidecar_in_dir(dir, &remaining);
    refresh_index_for_series(dir);
    DISK_GEN.fetch_add(1, Ordering::Relaxed);
    ok
}

fn delete_in_dir(dir: &Path, chapter: &Value) -> bool {
    let budget = chapter_byte_budget(dir);
    let mut names = vec![chapter_name_in(chapter, budget)];
    let legacy = chapter_name(chapter);
    if legacy != names[0] {
        names.push(legacy);
    }
    let remove_dir = |p: &Path| match std::fs::remove_dir_all(crate::fs_util::long_path(p)) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            tracing::warn!(target: "downloads", "failed removing directory {}: {e}", p.display());
            false
        }
    };
    let remove_file = |p: &Path| match std::fs::remove_file(crate::fs_util::long_path(p)) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            tracing::warn!(target: "downloads", "failed removing file {}: {e}", p.display());
            false
        }
    };
    let mut ok = true;
    for name in names {
        let cbz = dir.join(format!("{name}.cbz"));
        let zip = dir.join(format!("{name}.zip"));
        crate::local::release_cached_archives(Some(&cbz));
        crate::local::release_cached_archives(Some(&zip));
        ok &= remove_dir(&dir.join(&name));
        ok &= remove_dir(&dir.join(format!("{name}{TMP}")));
        ok &= remove_file(&cbz);
        ok &= remove_file(&zip);
        ok &= remove_file(&dir.join(format!("{name}.cbz.part")));
        ok &= remove_file(&dir.join(format!("{name}.zip.part")));
    }
    ok
}

/// Removes an entire downloaded series folder when opting in to auto-delete on library removal.
/// Uses sidecar `source_id` when present, else exact `Name (LANG)` base-name matching (no prefix collisions).
pub fn delete_series_by_name(source_id: &str, source_name: &str, title: &str) {
    let Some(root) = dir() else { return };
    delete_series_by_name_in(&root, source_id, source_name, title);
}

fn delete_series_by_name_in(root: &Path, source_id: &str, source_name: &str, title: &str) {
    let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(root)) else { return };
    let mut candidates: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let dir_name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if !folder_matches_source_name(dir_name, source_name) {
            continue;
        }
        let budget = series_name_budget(&p);
        let mut titles = vec![valid_name(title, budget)];
        let legacy = valid_name(title, 240);
        if legacy != titles[0] {
            titles.push(legacy);
        }
        for name in titles {
            let sdir = p.join(name);
            let lp_sdir = crate::fs_util::long_path(&sdir);
            if !lp_sdir.is_dir() {
                continue;
            }
            let sidecar_sid = std::fs::read(lp_sdir.join(SIDECAR))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|val| val["source_id"].as_str().filter(|s| !s.is_empty()).map(str::to_owned));
            candidates.push((p.clone(), sdir, sidecar_sid));
        }
    }
    let has_exact = !source_id.is_empty() && candidates.iter().any(|(_, _, sid)| sid.as_deref() == Some(source_id));
    let src_dirs_count: HashSet<&Path> = candidates.iter().map(|(p, _, _)| p.as_path()).collect::<HashSet<_>>();
    let allow_untagged = !has_exact && src_dirs_count.len() <= 1;
    let mut removed = false;
    let mut touched_parents: Vec<PathBuf> = Vec::new();
    for (parent, sdir, sidecar_sid) in candidates {
        let should_delete = if has_exact {
            sidecar_sid.as_deref() == Some(source_id)
        } else if !source_id.is_empty() && let Some(sid) = sidecar_sid.as_deref() {
            sid == source_id
        } else {
            allow_untagged
        };
        if !should_delete {
            continue;
        }
        release_archives_in_dir(&sdir);
        if std::fs::remove_dir_all(crate::fs_util::long_path(&sdir)).is_ok() {
            let _ = crate::cache_db::dl_index_remove(&index_key(&sdir));
            removed = true;
            touched_parents.push(parent);
        }
    }
    for parent in touched_parents {
        let _ = std::fs::remove_dir(crate::fs_util::long_path(&parent));
    }
    if removed {
        DISK_GEN.fetch_add(1, Ordering::Relaxed);
    }
}

/// A series with chapters on disk, as found by `scan` or loaded from the `cache.db` download index.
#[derive(Clone)]
pub struct Found {
    /// The series folder
    pub dir: PathBuf,
    pub source_dir: String,
    pub title: String,
    pub names: HashSet<String>,
    pub bytes: u64,
    /// The series details and chapters saved beside the files when they were downloaded.
    pub saved: Value,
}

pub(crate) fn index_key(dir: &Path) -> String {
    let s = dir.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\UNC\").map_or_else(
        || s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
        |rest| format!(r"\\{rest}"),
    );
    #[cfg(windows)]
    {
        let mut norm = stripped.replace('/', "\\");
        let bytes = norm.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_lowercase() {
            norm.replace_range(0..1, &(bytes[0].to_ascii_uppercase() as char).to_string());
        }
        norm
    }
    #[cfg(not(windows))]
    {
        stripped
    }
}

fn read_dir_mtime_ns(dir: &Path) -> i64 {
    crate::fs_util::long_path(dir)
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64)
}

fn build_index_row(found: &Found) -> crate::cache_db::DlIndexRow {
    let source_id = found.saved["source_id"].as_str().unwrap_or_default().to_string();
    let mut names: Vec<String> = found.names.iter().cloned().collect();
    names.sort();
    crate::cache_db::DlIndexRow {
        series_dir: index_key(&found.dir),
        source_dir: found.source_dir.clone(),
        source_id,
        title: found.title.clone(),
        chapter_count: found.names.len(),
        bytes: found.bytes,
        names,
        saved_json: found.saved.to_string(),
        mtime_ns: read_dir_mtime_ns(&found.dir),
    }
}

fn found_from_index_row(row: crate::cache_db::DlIndexRow) -> Found {
    let saved: Value = serde_json::from_str(&row.saved_json).unwrap_or_default();
    Found {
        dir: PathBuf::from(row.series_dir),
        source_dir: row.source_dir,
        title: row.title,
        names: row.names.into_iter().collect(),
        bytes: row.bytes,
        saved,
    }
}

/// Every series in the downloads folder that has a finished chapter, by title (walks disk).
pub fn scan() -> Vec<Found> {
    let Some(root) = dir() else { return vec![] };
    let lp_root = crate::fs_util::long_path(&root);
    let subdirs = |p: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(crate::fs_util::long_path(p))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    };
    let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let mut found: Vec<Found> = subdirs(&lp_root)
        .into_iter()
        .flat_map(|source| {
            let sname = name(&source);
            subdirs(&source).into_iter().map(move |series| (sname.clone(), series))
        })
        .filter_map(|(source_dir, series)| {
            let names = chapter_names(&series);
            if names.is_empty() {
                return None;
            }
            let saved: Value = std::fs::read(crate::fs_util::long_path(&series.join(SIDECAR)))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let clean_dir = PathBuf::from(index_key(&series));
            let title = saved["manga"]["title"].as_str().map_or_else(|| name(&clean_dir), str::to_string);
            let bytes = dir_size(&clean_dir);
            Some(Found { dir: clean_dir, source_dir, title, names, bytes, saved })
        })
        .collect();
    found.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.title, &b.title));
    found
}

/// Rebuilds the SQLite `dl_index` table from disk and returns the fresh list.
pub fn refresh_index_all() -> Vec<Found> {
    let found = scan();
    let rows: Vec<crate::cache_db::DlIndexRow> = found.iter().map(build_index_row).collect();
    let _ = crate::cache_db::dl_index_replace_all(&rows);
    INDEX_READY.store(true, Ordering::Relaxed);
    found
}

/// Updates or removes one series row in `cache.db`'s `dl_index` without walking the whole downloads folder.
pub fn refresh_index_for_series(series_dir: &Path) {
    let clean = PathBuf::from(index_key(series_dir));
    let names = chapter_names(&clean);
    if names.is_empty() {
        let _ = crate::cache_db::dl_index_remove(&index_key(&clean));
        return;
    }
    let source_dir = clean
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let saved: Value = std::fs::read(crate::fs_util::long_path(&clean.join(SIDECAR)))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let title = saved["manga"]["title"]
        .as_str()
        .map_or_else(|| clean.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(), str::to_string);
    let found = Found {
        bytes: dir_size(&clean),
        dir: clean,
        source_dir,
        title,
        names,
        saved,
    };
    let _ = crate::cache_db::dl_index_upsert(&build_index_row(&found));
}

/// Returns `(items, needs_background_reconcile)` using `cache.db`'s download index to avoid NTFS rescan storms.
pub fn scan_cached() -> (Vec<Found>, bool) {
    if let Some(rows) = crate::cache_db::dl_index_list()
        && (!rows.is_empty() || INDEX_READY.load(Ordering::Relaxed))
    {
        let mut found: Vec<Found> = rows.into_iter().map(found_from_index_row).collect();
        found.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.title, &b.title));
        return (found, !INDEX_READY.load(Ordering::Relaxed));
    }
    (refresh_index_all(), false)
}

static SIDECAR_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn remember_in_dir(dir: &Path, source_id: &str, manga: &Value, chapter: &Value) {
    let _guard = SIDECAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(SIDECAR);
    let mut saved: Value = std::fs::read(crate::fs_util::long_path(&path))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    if !source_id.is_empty() {
        saved["source_id"] = Value::String(source_id.to_owned());
    }
    saved["manga"] = manga.clone();
    let chapters = saved["chapters"].as_array().cloned().unwrap_or_default();
    let mut chapters: Vec<Value> = chapters.into_iter().filter(|c| c["url"] != chapter["url"]).collect();
    chapters.push(chapter.clone());
    saved["chapters"] = Value::Array(chapters);
    let _ = crate::fs_util::atomic_write(&path, saved.to_string());
}

/// Keeps the series' details, source ID, and downloaded chapters next to the files, so they can be browsed without the extension.
fn remember(job: &Job) {
    let Some(dir) = series_dir(&job.source, &job.title) else { return };
    remember_in_dir(&dir, &job.source.id, &job.manga, &job.chapter);
    refresh_index_for_series(&dir);
}

/// Clears this process's unpacked archive scratch folder without disturbing concurrent instances.
pub fn clear_scratch() {
    let _ = std::fs::remove_dir_all(crate::fs_util::long_path(&extract_root()));
}

/// Removes downloaded series folders discovered under `downloads::dir()`, empty source dirs,
/// the `dl_index` cache, and this process's unpacked scratch files. Returns `(removed_series, failed_series)`.
pub fn clear_all() -> (usize, usize) {
    let Some(root) = dir() else {
        clear_scratch();
        let _ = crate::cache_db::dl_index_clear();
        return (0, 0);
    };
    let (removed, failed) = clear_all_in(&root);
    clear_scratch();
    let _ = crate::cache_db::dl_index_clear();
    INDEX_READY.store(true, Ordering::Relaxed);
    if removed > 0 {
        DISK_GEN.fetch_add(1, Ordering::Relaxed);
    }
    (removed, failed)
}

/// Removes downloaded series folders (identified by `chapter_names`, `nano.json`, or leftover temp artifacts) under `root`
/// and any source directories left empty, leaving unrelated top-level files untouched.
pub fn clear_all_in(root: &Path) -> (usize, usize) {
    let Ok(sources) = std::fs::read_dir(crate::fs_util::long_path(root)) else {
        return (0, 0);
    };
    let mut removed = 0usize;
    let mut failed = 0usize;
    for src_entry in sources.flatten() {
        let src = src_entry.path();
        if !src.is_dir() {
            continue;
        }
        let Ok(children) = std::fs::read_dir(crate::fs_util::long_path(&src)) else {
            continue;
        };
        let mut touched = false;
        for ch_entry in children.flatten() {
            let series = ch_entry.path();
            if !series.is_dir() {
                continue;
            }
            if !chapter_names(&series).is_empty()
                || dir_has_temp_artifacts(&series)
                || crate::fs_util::long_path(&series.join(SIDECAR)).is_file()
            {
                touched = true;
                release_archives_in_dir(&series);
                match std::fs::remove_dir_all(crate::fs_util::long_path(&series)) {
                    Ok(()) => removed += 1,
                    Err(e) => {
                        tracing::warn!(target: "downloads", "failed removing {}: {e}", series.display());
                        failed += 1;
                    }
                }
            }
        }
        if touched {
            let _ = std::fs::remove_dir(crate::fs_util::long_path(&src));
        }
    }
    (removed, failed)
}

/// Returns free space available to the caller on the volume holding `path` (walks up to the nearest existing directory).
pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !crate::fs_util::long_path(probe).exists() {
        probe = probe.parent()?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                lp_directory_name: *const u16,
                lp_free_bytes_available_to_caller: *mut u64,
                lp_total_number_of_bytes: *mut u64,
                lp_total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }
        let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free) };
        (ok != 0).then_some(free_avail)
    }
    #[cfg(not(windows))]
    {
        let _ = probe;
        None
    }
}

/// Checks whether the downloads drive has enough headroom for `chapter_count` chapters.
pub fn check_disk_space(path: &Path, chapter_count: usize) -> Result<(), String> {
    let Some(avail) = available_disk_bytes(path) else {
        return Ok(());
    };
    let required = DISK_RESERVE_BYTES
        .saturating_add((chapter_count as u64).saturating_mul(PER_CHAPTER_ESTIMATE_BYTES))
        .min(MAX_BATCH_PREFLIGHT_BYTES);
    if avail < required {
        return Err(format!(
            "Low disk space: {} free (need at least {} headroom).",
            format_bytes(avail),
            format_bytes(required)
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub struct Job {
    pub source: Source,
    pub title: String,
    pub manga: Value,
    pub chapter: Value,
}

impl Job {
    pub fn url(&self) -> String {
        self.chapter["url"].as_str().unwrap_or_default().to_string()
    }

    pub fn key(&self) -> JobKey {
        (self.source.id.clone(), self.url())
    }
}

#[derive(Clone, PartialEq)]
pub enum State {
    Queued,
    /// Pages done out of the total.
    Running(usize, usize),
    Failed(String),
}

/// The download queue with configurable chapter, source, and page concurrency, delay throttle, reorder, and source grouping.
pub struct Downloads {
    /// Held here so the position survives the reader covering this screen
    scroll: gpui::ScrollHandle,
    pub queue: VecDeque<Job>,
    pub states: HashMap<JobKey, State>,
    pub completed_gen: u64,
    pub last_completed: Option<(String, String, String)>,
    running: bool,
    paused: bool,
    group_by_source: bool,
    drag_from: Option<usize>,
    drag_over: Option<usize>,
    /// Set when a running chapter is cancelled; slot remains accounted for until its task exits.
    cancelled: HashSet<JobKey>,
    /// Jobs currently undergoing background on-disk deduplication before entering `queue` (key -> generation token).
    pending_check: HashMap<JobKey, u64>,
    pending_seq: u64,
    confirm_cancel_all: Option<std::time::Instant>,
    confirm_cancel_task: Option<gpui::Task<()>>,
    focused_idx: Option<usize>,
    focus: gpui::FocusHandle,
    space_warning: Option<String>,
    /// Tracks per-running-job start time and cumulative downloaded bytes for speed/ETA display.
    progress_stats: HashMap<JobKey, (std::time::Instant, u64)>,
    store: Option<Entity<crate::store::Store>>,
}

struct Shared(Entity<Downloads>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    clear_scratch();
    let entity = cx.new(|cx| Downloads {
        scroll: Default::default(),
        queue: VecDeque::new(),
        states: HashMap::new(),
        completed_gen: 0,
        last_completed: None,
        running: false,
        paused: false,
        group_by_source: false,
        drag_from: None,
        drag_over: None,
        cancelled: HashSet::new(),
        pending_check: HashMap::new(),
        pending_seq: 0,
        confirm_cancel_all: None,
        confirm_cancel_task: None,
        focused_idx: None,
        focus: cx.focus_handle(),
        space_warning: None,
        progress_stats: HashMap::new(),
        store: None,
    });
    cx.set_global(Shared(entity));
}

fn should_accept_pending(pending: &mut HashMap<JobKey, u64>, key: &JobKey, tok: u64) -> bool {
    if pending.get(key) == Some(&tok) {
        pending.remove(key);
        true
    } else {
        false
    }
}

impl Downloads {
    pub fn set_store(&mut self, store: Entity<crate::store::Store>) {
        self.store = Some(store);
    }

    pub fn state(&self, source_id: &str, url: &str) -> Option<&State> {
        self.states.get(&(source_id.to_owned(), url.to_owned()))
    }

    pub fn has_job(&self, source_id: &str, url: &str) -> bool {
        self.states.contains_key(&(source_id.to_owned(), url.to_owned()))
    }

    pub fn wake(&mut self, cx: &mut Context<Self>) {
        self.next(cx);
    }
}

pub fn get(cx: &App) -> Entity<Downloads> {
    cx.global::<Shared>().0.clone()
}

pub fn dir_size(path: &Path) -> u64 {
    let path = crate::fs_util::long_path(path);
    let Ok(meta) = std::fs::symlink_metadata(&path) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| dir_size(&e.path()))
        .sum()
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * KB;
    const GB: f64 = 1024. * MB;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= 10. * KB {
        format!("{:.0} KB", b / KB)
    } else if b >= KB {
        let kb = b / KB;
        if (kb * 10.).round() % 10. == 0. {
            format!("{:.0} KB", kb)
        } else {
            format!("{:.1} KB", kb)
        }
    } else {
        format!("{bytes} B")
    }
}

fn can_start_with_source_limit(active_sources: &HashSet<String>, candidate_source: &str, sources_limit: usize) -> bool {
    if sources_limit == 0 || active_sources.contains(candidate_source) {
        return true;
    }
    active_sources.len() < sources_limit
}

impl Downloads {
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn counts(&self) -> (usize, usize) {
        let active = self
            .states
            .iter()
            .filter(|(k, s)| !self.cancelled.contains(*k) && matches!(s, State::Queued | State::Running(_, _)))
            .count();
        let failed = self.states.values().filter(|s| matches!(s, State::Failed(_))).count();
        (active, failed)
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        cx.notify();
        if !self.paused {
            self.next(cx);
        }
    }

    pub fn set_group_by_source(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.group_by_source != on {
            self.group_by_source = on;
            self.drag_from = None;
            self.drag_over = None;
            cx.notify();
        }
    }

    fn is_running(&self, key: &JobKey) -> bool {
        matches!(self.states.get(key), Some(State::Running(_, _)))
    }

    fn is_failed(&self, key: &JobKey) -> bool {
        matches!(self.states.get(key), Some(State::Failed(_)))
    }

    fn first_waiting_index(&self) -> usize {
        self.queue
            .iter()
            .position(|j| matches!(self.states.get(&j.key()), Some(State::Queued)))
            .unwrap_or(self.queue.len())
    }

    fn last_waiting_index(&self) -> Option<usize> {
        self.queue.iter().rposition(|j| matches!(self.states.get(&j.key()), Some(State::Queued)))
    }

    fn scroll_focused_into_view(&self) {
        let Some(fi) = self.focused_idx else { return };
        let z = crate::zoom().max(0.1);
        let row_h = 68. * z;
        let vp_h = f32::from(self.scroll.bounds().size.height).max(row_h * 4.);
        let cur_y = (-f32::from(self.scroll.offset().y)).max(0.);
        let top_y = fi as f32 * row_h;
        let bot_y = top_y + row_h;
        if top_y < cur_y {
            self.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-top_y)));
        } else if bot_y > cur_y + vp_h {
            self.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-(bot_y - vp_h))));
        }
    }

    pub fn clear_failed(&mut self, cx: &mut Context<Self>) {
        let failed_keys: HashSet<JobKey> = self
            .states
            .iter()
            .filter(|(_, s)| matches!(s, State::Failed(_)))
            .map(|(k, _)| k.clone())
            .collect();
        if failed_keys.is_empty() {
            return;
        }
        self.queue.retain(|j| !failed_keys.contains(&j.key()));
        for k in &failed_keys {
            self.states.remove(k);
            self.progress_stats.remove(k);
        }
        self.drag_from = None;
        self.drag_over = None;
        if self.queue.is_empty() {
            self.focused_idx = None;
            self.space_warning = None;
        } else if let Some(fi) = self.focused_idx {
            self.focused_idx = Some(fi.min(self.queue.len() - 1));
        }
        cx.notify();
    }

    pub fn move_job(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if self.group_by_source || from >= self.queue.len() || to >= self.queue.len() || from == to {
            return;
        }
        let from_key = self.queue[from].key();
        let to_key = self.queue[to].key();
        if !matches!(self.states.get(&from_key), Some(State::Queued))
            || !matches!(self.states.get(&to_key), Some(State::Queued))
        {
            return;
        }
        let Some(job) = self.queue.remove(from) else { return };
        self.queue.insert(to, job);
        self.drag_from = None;
        self.drag_over = None;
        self.focused_idx = Some(to);
        self.scroll_focused_into_view();
        cx.notify();
    }

    pub fn prioritize_key(&mut self, source_id: &str, url: &str, cx: &mut Context<Self>) {
        let key = (source_id.to_owned(), url.to_owned());
        if self.is_failed(&key) {
            self.retry_key(source_id, url, cx);
            return;
        }
        let Some(i) = self.queue.iter().position(|j| j.key() == key) else { return };
        if self.is_running(&key) {
            return;
        }
        let target = self.first_waiting_index();
        if i <= target {
            return;
        }
        let job = self.queue.remove(i).unwrap();
        self.queue.insert(target.min(self.queue.len()), job);
        self.states.insert(key, State::Queued);
        self.drag_from = None;
        self.drag_over = None;
        cx.notify();
        self.next(cx);
    }

    pub fn touches_series(&self, source_id: &str, title: &str) -> bool {
        let norm = |s: &str| valid_name(s, 240).to_lowercase();
        let want = norm(title);
        self.queue.iter().any(|j| j.source.id == source_id && norm(&j.title) == want)
    }

    pub fn enqueue(&mut self, jobs: Vec<Job>, cx: &mut Context<Self>) {
        let existing: HashSet<JobKey> = self.queue.iter().map(Job::key).collect();
        let mut to_check = Vec::new();
        for job in jobs {
            let key = job.key();
            if existing.contains(&key) || self.pending_check.contains_key(&key) {
                continue;
            }
            self.pending_seq = self.pending_seq.wrapping_add(1);
            let tok = self.pending_seq;
            self.pending_check.insert(key, tok);
            to_check.push((tok, job));
        }
        if to_check.is_empty() {
            return;
        }
        // Check disk off the UI thread so already-saved chapters never flash Queued -> Running(0,1).
        cx.spawn(async move |this, cx| {
            let (checked_keys, missing) = cx
                .background_executor()
                .spawn(async move {
                    let mut checked_keys = Vec::with_capacity(to_check.len());
                    let mut missing = Vec::new();
                    let mut dir_cache: HashMap<PathBuf, (usize, HashSet<String>)> = HashMap::new();
                    for (tok, job) in to_check {
                        let key = job.key();
                        checked_keys.push((key, tok));
                        let saved = series_dir(&job.source, &job.title).is_some_and(|dir| {
                            let (budget, names) = dir_cache
                                .entry(dir.clone())
                                .or_insert_with(|| (chapter_byte_budget(&dir), chapter_names(&dir)));
                            contains_chapter(names, *budget, &job.chapter)
                        });
                        if !saved {
                            missing.push(job);
                        }
                    }
                    (checked_keys, missing)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Only enqueue jobs whose pending_check token was not cancelled or superseded while scanning disk.
                let mut still_pending: HashSet<JobKey> = HashSet::new();
                for (key, tok) in checked_keys {
                    if should_accept_pending(&mut this.pending_check, &key, tok) {
                        still_pending.insert(key);
                    }
                }
                let mut waiting: HashSet<JobKey> = this.queue.iter().map(Job::key).collect();
                let mut added = 0usize;
                for job in missing {
                    let key = job.key();
                    if !still_pending.contains(&key) || !waiting.insert(key.clone()) {
                        continue;
                    }
                    this.states.insert(key, State::Queued);
                    this.queue.push_back(job);
                    added += 1;
                }
                if added == 0 {
                    return;
                }
                if added >= 1
                    && let Some(root) = dir()
                {
                    let active_queued = this
                        .states
                        .values()
                        .filter(|s| matches!(s, State::Queued | State::Running(_, _)))
                        .count();
                    cx.spawn(async move |this, cx| {
                        let err = cx
                            .background_executor()
                            .spawn(async move { check_disk_space(&root, active_queued).err() })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.space_warning != err {
                                this.space_warning = err;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
                cx.notify();
                this.next(cx);
            });
        })
        .detach();
    }

    pub fn cancel_key(&mut self, source_id: &str, url: &str, cx: &mut Context<Self>) {
        let key = (source_id.to_owned(), url.to_owned());
        self.pending_check.remove(&key);
        if let Some(i) = self.queue.iter().position(|j| j.key() == key) {
            if self.is_running(&key) {
                // Keep State::Running until the worker exits so `next()` never overshoots CONCURRENCY.
                self.cancelled.insert(key);
            } else {
                self.queue.remove(i);
                self.states.remove(&key);
            }
        } else {
            self.states.remove(&key);
        }
        self.drag_from = None;
        self.drag_over = None;
        if self.queue.is_empty() {
            self.space_warning = None;
            self.focused_idx = None;
        } else if let Some(fi) = self.focused_idx
            && fi >= self.queue.len()
        {
            self.focused_idx = Some(self.queue.len() - 1);
        }
        cx.notify();
    }

    pub fn cancel_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_cancel_all = None;
        self.confirm_cancel_task = None;
        self.pending_check.clear();
        let mut kept = VecDeque::new();
        let queue = std::mem::take(&mut self.queue);
        for job in queue {
            let key = job.key();
            if self.is_running(&key) {
                self.cancelled.insert(key);
                kept.push_back(job);
            } else {
                self.states.remove(&key);
            }
        }
        self.queue = kept;
        self.states.retain(|k, s| self.cancelled.contains(k) && matches!(s, State::Running(_, _)));
        self.drag_from = None;
        self.drag_over = None;
        self.focused_idx = None;
        if self.queue.is_empty() {
            self.space_warning = None;
        }
        cx.notify();
    }

    /// Retries a single failed chapter, optionally jumping to the front of the queue.
    pub fn retry_key(&mut self, source_id: &str, url: &str, cx: &mut Context<Self>) {
        let key = (source_id.to_owned(), url.to_owned());
        if !matches!(self.states.get(&key), Some(State::Failed(_))) {
            return;
        }
        self.states.insert(key.clone(), State::Queued);
        if SKIP_QUEUE_RETRY.load(Ordering::Relaxed)
            && let Some(i) = self.queue.iter().position(|j| j.key() == key)
        {
            let target = self.first_waiting_index();
            if i > target {
                let job = self.queue.remove(i).unwrap();
                self.queue.insert(target.min(self.queue.len()), job);
            }
        }
        cx.notify();
        self.next(cx);
    }

    /// Puts all failed chapters back in line, optionally skipping ahead of waiting items (O(N)).
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        let skip = SKIP_QUEUE_RETRY.load(Ordering::Relaxed);
        let failed_keys: HashSet<JobKey> = self
            .queue
            .iter()
            .filter_map(|j| {
                let k = j.key();
                matches!(self.states.get(&k), Some(State::Failed(_))).then_some(k)
            })
            .collect();
        for key in &failed_keys {
            self.states.insert(key.clone(), State::Queued);
        }
        if skip && !failed_keys.is_empty() {
            let mut front = Vec::new();
            let mut rest = VecDeque::new();
            let mut running = VecDeque::new();
            while let Some(job) = self.queue.pop_front() {
                let k = job.key();
                if self.is_running(&k) {
                    running.push_back(job);
                } else if failed_keys.contains(&k) {
                    front.push(job);
                } else {
                    rest.push_back(job);
                }
            }
            self.queue = running;
            self.queue.extend(front);
            self.queue.extend(rest);
        }
        cx.notify();
        self.next(cx);
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.paused {
            return;
        }
        let max_conc = CONCURRENCY.load(Ordering::Relaxed);
        let sources_limit = SOURCES_LIMIT.load(Ordering::Relaxed) as usize;
        let mut active_count = 0usize;
        let mut active_sources: HashSet<String> = HashSet::new();
        for (k, s) in &self.states {
            if matches!(s, State::Running(_, _)) || self.cancelled.contains(k) {
                active_count += 1;
                active_sources.insert(k.0.clone());
            }
        }
        if active_count >= max_conc {
            return;
        }
        let mut to_start: Vec<Job> = Vec::new();
        for job in &self.queue {
            if active_count >= max_conc {
                break;
            }
            let key = job.key();
            if self.states.get(&key) != Some(&State::Queued) || self.cancelled.contains(&key) {
                continue;
            }
            if !can_start_with_source_limit(&active_sources, &job.source.id, sources_limit) {
                continue;
            }
            active_count += 1;
            active_sources.insert(job.source.id.clone());
            to_start.push(job.clone());
        }
        if to_start.is_empty() {
            return;
        }
        self.running = true;
        for job in to_start {
            let key = job.key();
            self.states.insert(key.clone(), State::Running(0, 1));
            cx.spawn(async move |this, cx| {
                let result = download(&job, &this, cx).await;
                let _ = this.update(cx, |this, cx| {
                    let cancelled = this.cancelled.remove(&key);
                    if cancelled {
                        this.queue.retain(|j| j.key() != key);
                        this.states.remove(&key);
                        let del_job = job.clone();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .spawn(async move {
                                    // Remove staging artifacts only; never wipe an already-finished chapter/CBZ.
                                    delete_staging(&del_job.source, &del_job.title, &del_job.chapter);
                                })
                                .await;
                            let _ = this.update(cx, |_, cx| cx.notify());
                        })
                        .detach();
                    } else {
                        match result {
                            Ok(DownloadOutcome::Downloaded(completed_name)) => {
                                this.queue.retain(|j| j.key() != key);
                                this.states.remove(&key);
                                this.progress_stats.remove(&key);
                                this.completed_gen += 1;
                                DISK_GEN.fetch_add(1, Ordering::Relaxed);
                                this.last_completed = Some((job.source.id.clone(), job.title.clone(), completed_name));
                            }
                            Ok(DownloadOutcome::AlreadyPresent) => {
                                this.queue.retain(|j| j.key() != key);
                                this.states.remove(&key);
                                this.progress_stats.remove(&key);
                            }
                            Err(e) => {
                                this.progress_stats.remove(&key);
                                if let Some(i) = this.queue.iter().position(|j| j.key() == key) {
                                    let job = this.queue.remove(i).unwrap();
                                    this.queue.push_back(job);
                                }
                                this.states.insert(key, State::Failed(e));
                            }
                        }
                    }
                    this.drag_from = None;
                    this.drag_over = None;
                    this.running = this.states.values().any(|s| matches!(s, State::Running(_, _)));
                    cx.notify();
                    this.next(cx);
                });
            })
            .detach();
        }
    }
}

const DOWNLOAD_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

async fn call_with_cancel<F>(
    this: &gpui::WeakEntity<Downloads>,
    key: &JobKey,
    cx: &mut AsyncApp,
    work: F,
) -> Result<Value, String>
where
    F: std::future::Future<Output = Result<Value, String>>,
{
    let watch = {
        let this = this.clone();
        let key = key.clone();
        let wcx = cx.clone();
        async move {
            let started = std::time::Instant::now();
            loop {
                if started.elapsed() >= DOWNLOAD_OP_TIMEOUT {
                    return Err("Took too long to download".into());
                }
                if this.read_with(&wcx, |d, _| d.cancelled.contains(&key)).unwrap_or(true) {
                    return Err("Canceled".into());
                }
                wcx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            }
        }
    };
    futures::pin_mut!(work, watch);
    match futures::future::select(work, watch).await {
        futures::future::Either::Left((res, _)) => res,
        futures::future::Either::Right((err, _)) => err,
    }
}

enum DownloadOutcome {
    Downloaded(String),
    AlreadyPresent,
}

async fn download(job: &Job, this: &gpui::WeakEntity<Downloads>, cx: &mut AsyncApp) -> Result<DownloadOutcome, String> {
    let key = job.key();
    let prep_job = job.clone();
    let (dir, name, tmp, already_done, existing_stems) = cx
        .background_executor()
        .spawn(async move {
            let dir = series_dir(&prep_job.source, &prep_job.title).ok_or_else(|| "No downloads folder".to_string())?;
            let budget = chapter_byte_budget(&dir);
            let name = chapter_name_in(&prep_job.chapter, budget);
            let names = chapter_names(&dir);
            let already_done = contains_chapter(&names, budget, &prep_job.chapter);
            if already_done {
                return Ok::<_, String>((dir, name, PathBuf::new(), true, HashSet::new()));
            }
            check_disk_space(&dir, 1)?;
            let tmp = dir.join(format!("{name}{TMP}"));
            std::fs::create_dir_all(crate::fs_util::long_path(&tmp)).map_err(|e| format!("{}: {e}", tmp.display()))?;
            let mut stems = HashSet::new();
            if let Ok(entries) = std::fs::read_dir(crate::fs_util::long_path(&tmp)) {
                for e in entries.flatten() {
                    let p = e.path();
                    if !p.is_file() {
                        continue;
                    }
                    // Verify cached retry pages so 0-byte or truncated files are re-downloaded cleanly.
                    if is_valid_cached_page(&p)
                        && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                    {
                        stems.insert(stem.to_string());
                    } else {
                        let _ = std::fs::remove_file(crate::fs_util::long_path(&p));
                    }
                }
            }
            Ok((dir, name, tmp, false, stems))
        })
        .await?;

    if this.read_with(cx, |d, _| d.cancelled.contains(&key)).unwrap_or(true) {
        return Err("Canceled".into());
    }
    if already_done {
        return Ok(DownloadOutcome::AlreadyPresent);
    }

    let source = job.source.for_chapter(&job.chapter);
    let mut pages_cx = cx.clone();
    let pages = call_with_cancel(this, &key, cx, source.call(&mut pages_cx, "pages", json!({ "chapter": job.chapter }))).await?;
    let pages = pages.as_array().cloned().unwrap_or_default();
    if pages.is_empty() {
        return Err("This chapter has no pages".into());
    }
    let total = pages.len();
    let digits = total.to_string().len().max(3);
    let existing_stems = std::sync::Arc::new(existing_stems);
    let page_workers = PAGE_CONCURRENCY.load(Ordering::Relaxed).clamp(1, 3).min(total);
    let cursor = std::sync::Arc::new(AtomicUsize::new(0));
    let completed = std::sync::Arc::new(AtomicUsize::new(0));
    let downloaded_bytes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let started_at = std::time::Instant::now();
    let _ = this.update(cx, |d, _| {
        d.progress_stats.insert(key.clone(), (started_at, 0));
    });
    let first_err: std::sync::Arc<Mutex<Option<String>>> = std::sync::Arc::new(Mutex::new(None));
    let pages = std::sync::Arc::new(pages);

    let mut handles = Vec::with_capacity(page_workers);
    for _ in 0..page_workers {
        let mut wcx = cx.clone();
        let wthis = this.clone();
        let wsource = source.clone();
        let wpages = pages.clone();
        let wtmp = tmp.clone();
        let wkey = key.clone();
        let wcursor = cursor.clone();
        let wdone = completed.clone();
        let wbytes = downloaded_bytes.clone();
        let werr = first_err.clone();
        let wexisting = existing_stems.clone();
        handles.push(cx.spawn(async move |_| {
            loop {
                if werr.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                    break;
                }
                if wthis.read_with(&wcx, |d, _| d.cancelled.contains(&wkey)).unwrap_or(true) {
                    let mut g = werr.lock().unwrap_or_else(|e| e.into_inner());
                    if g.is_none() {
                        *g = Some("Canceled".into());
                    }
                    break;
                }
                while wthis.read_with(&wcx, |d, _| d.paused && !d.cancelled.contains(&wkey)).unwrap_or(false) {
                    wcx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                }
                if wthis.read_with(&wcx, |d, _| d.cancelled.contains(&wkey)).unwrap_or(true) {
                    let mut g = werr.lock().unwrap_or_else(|e| e.into_inner());
                    if g.is_none() {
                        *g = Some("Canceled".into());
                    }
                    break;
                }
                let i = wcursor.fetch_add(1, Ordering::Relaxed);
                if i >= total {
                    break;
                }
                let stem = format!("{:0digits$}", i + 1);
                if !wexisting.contains(&stem) {
                    let mut delay_left = if i > 0 { PAGE_DELAY_MS.load(Ordering::Relaxed) as u64 } else { 0 };
                    let mut aborted = false;
                    while delay_left > 0 {
                        if werr.lock().unwrap_or_else(|e| e.into_inner()).is_some()
                            || wthis.read_with(&wcx, |d, _| d.cancelled.contains(&wkey)).unwrap_or(true)
                        {
                            let mut g = werr.lock().unwrap_or_else(|e| e.into_inner());
                            if g.is_none() {
                                *g = Some("Canceled".into());
                            }
                            aborted = true;
                            break;
                        }
                        if wthis.read_with(&wcx, |d, _| d.paused).unwrap_or(false) {
                            wcx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                            continue;
                        }
                        let step = delay_left.min(100);
                        wcx.background_executor().timer(std::time::Duration::from_millis(step)).await;
                        delay_left -= step;
                    }
                    if aborted {
                        break;
                    }
                    let page = wpages[i].clone();
                    let fetched: Result<(), String> = async {
                        let bytes = match crate::page_cache::get(&page.to_string()) {
                            Some(bytes) => bytes,
                            None => {
                                let mut call_cx = wcx.clone();
                                let path = call_with_cancel(&wthis, &wkey, &mut wcx, wsource.call(&mut call_cx, "download", json!({ "page": page }))).await?;
                                let path = PathBuf::from(path.as_str().ok_or("no file from host")?);
                                wcx.background_executor()
                                    .spawn(async move {
                                        let bytes = std::fs::read(crate::fs_util::long_path(&path)).map_err(|e| e.to_string());
                                        let _ = std::fs::remove_file(crate::fs_util::long_path(&path));
                                        bytes
                                    })
                                    .await?
                            }
                        };
                        let bytes = wcx.background_executor().spawn(async move { maybe_compress_page(bytes) }).await;
                        let ext = detect_image_ext(&bytes).ok_or("A page isn't an image")?;
                        if !is_page_complete(&bytes, ext) {
                            return Err("Downloaded page was empty or truncated".into());
                        }
                        wbytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                        let file = wtmp.join(format!("{stem}.{ext}"));
                        wcx.background_executor()
                            .spawn(async move { crate::fs_util::atomic_write(&file, bytes) })
                            .await
                            .map_err(|e| e.to_string())
                    }
                    .await;
                    if let Err(e) = fetched {
                        let mut g = werr.lock().unwrap_or_else(|e| e.into_inner());
                        if g.is_none() {
                            *g = Some(e);
                        }
                        break;
                    }
                }
                let count = wdone.fetch_add(1, Ordering::Relaxed) + 1;
                let total_b = wbytes.load(Ordering::Relaxed);
                let _ = wthis.update(&mut wcx, |d, cx| {
                    if matches!(d.states.get(&wkey), Some(State::Running(_, _))) {
                        d.states.insert(wkey.clone(), State::Running(count, total));
                        if let Some(st) = d.progress_stats.get_mut(&wkey) {
                            st.1 = total_b;
                        }
                        cx.notify();
                    }
                });
            }
        }));
    }
    for h in handles {
        h.await;
    }
    if let Some(err) = first_err.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Err(err);
    }
    if this.read_with(cx, |d, _| d.cancelled.contains(&key)).unwrap_or(true) {
        return Err("Canceled".into());
    }
    let finish_job = job.clone();
    let finish_name = name.clone();
    let as_cbz = CBZ.load(Ordering::Relaxed);
    cx.background_executor()
        .spawn(async move {
            let done = dir.join(&finish_name);
            if as_cbz {
                let part = dir.join(format!("{finish_name}.cbz.part"));
                let archive = dir.join(format!("{finish_name}.cbz"));
                let part_guard = crate::fs_util::TempFileGuard::new(crate::fs_util::long_path(&part));
                pack(&tmp, &part)?;
                crate::fs_util::rename_retry(&part, &archive).map_err(|e| e.to_string())?;
                let _ = part_guard.disarm();
                let _ = std::fs::remove_dir_all(crate::fs_util::long_path(&tmp));
            } else {
                crate::fs_util::rename_retry(&tmp, &done).map_err(|e| e.to_string())?;
            }
            remember(&finish_job);
            Ok::<_, String>(())
        })
        .await?;
    Ok(DownloadOutcome::Downloaded(name))
}

impl gpui::Render for Downloads {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        use crate::{theme, u, ui};
        use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, rgb};
        let failed = self.states.values().filter(|s| matches!(s, State::Failed(_))).count();
        let first_wait = self.first_waiting_index();
        let queue_len = self.queue.len();
        let grouped = self.group_by_source;
        let note = match (queue_len, self.paused) {
            (0, true) => "Queue paused — new downloads wait until resumed".to_string(),
            (_, true) => "Queue paused — resume to continue downloading".to_string(),
            (_, false) => String::new(),
        };
        if self.queue.is_empty() || self.confirm_cancel_all.is_some_and(|t| t.elapsed() >= ui::CONFIRM_FOR) {
            self.confirm_cancel_all = None;
            self.confirm_cancel_task = None;
        }
        let cancel_armed = self.confirm_cancel_all.is_some();
        let button = |id: &'static str, label: &'static str| ui::action_button(id, label, ui::ButtonTone::Secondary);
        let retry_label: SharedString = format!("Retry all failed ({failed})").into();
        let drag_from = self.drag_from;
        let drag_over = self.drag_over;
        let focused_idx = self.focused_idx;
        let last_wait = self.last_waiting_index();
        let render_row = |this: &Self, i: usize, job: &Job, cx: &mut Context<Self>| -> AnyElement {
            let key = job.key();
            let is_cancelling = this.cancelled.contains(&key);
            let state = this.states.get(&key).cloned().unwrap_or(State::Queued);
            let is_running = matches!(state, State::Running(_, _)) || is_cancelling;
            let is_failed = matches!(state, State::Failed(_));
            let is_queued = matches!(state, State::Queued) && !is_cancelling;
            let is_dragging = drag_from == Some(i);
            let is_focused = focused_idx == Some(i);
            let rail = match &state {
                _ if is_cancelling => ui::RowRail::None,
                State::Running(_, _) if this.paused => ui::RowRail::None,
                State::Running(_, _) => ui::RowRail::Active,
                State::Failed(_) => ui::RowRail::Failed,
                State::Queued => ui::RowRail::None,
            };
            let show_bar = is_running && !is_cancelling;
            let bar_color = match &state {
                State::Running(_, _) if this.paused => theme::faint(),
                State::Failed(_) => theme::danger(),
                _ => theme::accent(),
            };
            let (pill_label, pill_tone, detail_text, fraction, color) = match &state {
                _ if is_cancelling => ("Canceling".to_string(), ui::StatusTone::Neutral, Some("Stopping current request…".to_string()), 0., theme::faint()),
                State::Queued if this.paused => ("Paused".to_string(), ui::StatusTone::Warn, None, 0., theme::faint()),
                State::Queued => ("Waiting".to_string(), ui::StatusTone::Neutral, None, 0., theme::faint()),
                State::Running(d, n) if this.paused => {
                    let frac = *d as f32 / (*n).max(1) as f32;
                    ("Paused".to_string(), ui::StatusTone::Warn, Some(format!("{d} of {n} pages")), frac, theme::muted())
                }
                State::Running(d, n) => {
                    let frac = *d as f32 / (*n).max(1) as f32;
                    let pct = (frac * 100.).round() as usize;
                    let mut detail = format!("{d} of {n} pages");
                    if !this.paused
                        && let Some((started_at, bytes_done)) = this.progress_stats.get(&key)
                    {
                        let elapsed = started_at.elapsed().as_secs_f32();
                        if elapsed >= 0.5 && *bytes_done > 0 {
                            let bps = *bytes_done as f32 / elapsed;
                            let speed_str = if bps >= 1_048_576. {
                                format!("{:.1} MB/s", bps / 1_048_576.)
                            } else {
                                format!("{:.0} KB/s", bps / 1024.)
                            };
                            detail.push_str(" · ");
                            detail.push_str(&speed_str);
                            if *d > 0 && *d < *n {
                                let eta_s = ((elapsed / *d as f32) * (*n - *d) as f32).round() as u64;
                                if eta_s >= 60 {
                                    detail.push_str(&format!(" · ~{}m {}s left", eta_s / 60, eta_s % 60));
                                } else {
                                    detail.push_str(&format!(" · ~{eta_s}s left"));
                                }
                            }
                        }
                    }
                    (format!("{pct}%"), ui::StatusTone::Accent, Some(detail), frac, theme::muted())
                }
                State::Failed(e) => ("Failed".to_string(), ui::StatusTone::Danger, Some(e.clone()), 0., theme::danger_text()),
            };
            let can_drag = is_queued && !grouped;
            let can_prioritize = is_queued && !grouped && i > first_wait;
            let can_up = is_queued && !grouped && i > first_wait;
            let can_down = is_queued && !grouped && last_wait.is_some_and(|lw| i < lw);
            let drop_target = !grouped && drag_from.is_some() && drag_over == Some(i) && drag_from != Some(i) && is_queued;
            let drop_below = drag_from.is_some_and(|f| f < i);
            let r = crate::design::resolved();
            let (top_sid, top_url) = (key.0.clone(), key.1.clone());
            let (retry_sid, retry_url) = (key.0.clone(), key.1.clone());
            let (cancel_sid, cancel_url) = (key.0.clone(), key.1.clone());
            let card_row = r.row_card_style;
            let row_border = if r.row_hairline_rule { theme::rule() } else { theme::border() };
            let stable_job_id = format!("{}::{}", key.0, key.1);
            let disp_title = {
                let murl = job.manga["url"].as_str().unwrap_or_default();
                this.store
                    .as_ref()
                    .map(|st| st.read(cx).display_title(&job.source.id, murl, &job.title).to_string())
                    .unwrap_or_else(|| job.title.clone())
            };
            let ch_name = job.chapter["name"].as_str().unwrap_or("Chapter").to_string();
            let src_name = job.source.name.clone();
            let title_tip: SharedString = disp_title.clone().into();
            let ch_tip: SharedString = ch_name.clone().into();
            let src_tip: SharedString = src_name.clone().into();
            let detail_tip: Option<SharedString> = detail_text.clone().map(Into::into);
            let dl_base = ui::apply_row_rail(
                div()
                    .id(SharedString::from(format!("dl-row-{stable_job_id}")))
                    .relative()
                    .py(u(11.))
                    .px(u(if card_row { 12. } else { 8. }))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .when(is_dragging, |d| d.opacity(0.55).cursor_grabbing())
                    .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(if is_focused { theme::rim_strong() } else { gpui::transparent_black().into() })
                    })
                    .when(card_row, |d| {
                        d.mb(u(6.))
                            .rounded(u(r.radii.card))
                            .bg(rgb(if is_failed { theme::danger_wash() } else { theme::surface() }))
                    })
                    .when(!card_row, |d| d.border_b_1().border_color(rgb(row_border)))
                    .when(drop_target && !drop_below, |d| {
                        d.child(div().absolute().top_0().left_0().right_0().h(gpui::px(2.)).bg(rgb(theme::accent())))
                    })
                    .when(drop_target && drop_below, |d| {
                        d.child(div().absolute().bottom_0().left_0().right_0().h(gpui::px(2.)).bg(rgb(theme::accent())))
                    }),
                rail,
                &r,
            );
            let dl_row = if card_row {
                ui::apply_surface_rim(dl_base, &r, r.radii.card)
            } else {
                dl_base
            };
            dl_row
            .when(can_drag, |d| {
                d.on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if !this.group_by_source && this.drag_from.is_some() && this.drag_over != Some(i) {
                        this.drag_over = Some(i);
                        cx.notify();
                    }
                }))
                .on_mouse_up(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    if let Some(from) = this.drag_from.take() {
                        this.drag_over = None;
                        if !this.group_by_source && from != i {
                            this.move_job(from, i, cx);
                        } else {
                            cx.notify();
                        }
                    }
                }))
                .child(
                    div()
                        .id(SharedString::from(format!("dl-grip-{stable_job_id}")))
                        .flex_none()
                        .cursor_grab()
                        .when(is_dragging, |g| g.cursor_grabbing())
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Drag to reorder (or Alt+Up/Down)".into())).into())
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.group_by_source {
                                this.drag_from = Some(i);
                                this.drag_over = Some(i);
                                this.focused_idx = Some(i);
                                cx.notify();
                            }
                        }))
                        .child(
                            gpui::svg()
                                .path("icons/grip.svg")
                                .flex_none()
                                .size(u(14.))
                                .text_color(rgb(theme::faint())),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(u(160.))
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("dl-title-{stable_job_id}")))
                                    .min_w_0()
                                    .max_w(u(420.))
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
                                    .child(disp_title),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("dl-ch-{stable_job_id}")))
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_color(rgb(theme::muted()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(ch_tip.clone())).into())
                                    .child(ch_name),
                            )
                            .when(!grouped, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("dl-src-{stable_job_id}")))
                                        .max_w(u(140.))
                                        .truncate()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(10.5))
                                        .text_color(rgb(theme::faint()))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(src_tip.clone())).into())
                                        .child(src_name),
                                )
                            })
                            .child(div().flex_none().child(ui::status_pill(pill_label, pill_tone))),
                    )
                    .when(show_bar, |d| d.child(ui::progress_bar(fraction, bar_color)))
                    .when_some(detail_text, |d, dt| {
                        let dt_tip = detail_tip.clone().unwrap_or_default();
                        d.child(
                            div()
                                .id(SharedString::from(format!("dl-detail-{stable_job_id}")))
                                .truncate()
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.))
                                .text_color(rgb(color))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(dt_tip.clone())).into())
                                .child(dt),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .when(is_failed, |d| {
                        d.child(ui::action_button_compact(SharedString::from(format!("retry-one-{stable_job_id}")), "Retry", ui::ButtonTone::Primary).on_click(cx.listener(move |this, _, _, cx| this.retry_key(&retry_sid, &retry_url, cx))))
                    })
                    .when(is_queued && !grouped, |d| {
                        d.child(
                            ui::action_button_compact(SharedString::from(format!("move-up-{stable_job_id}")), "", ui::ButtonTone::Secondary)
                                .size(u(ui::BTN_H))
                                .px_0()
                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Move up (Alt+Up)".into())).into())
                                .child(
                                    gpui::svg()
                                        .path("icons/chevron.svg")
                                        .size(u(12.))
                                        .text_color(rgb(theme::body()))
                                        .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))),
                                )
                                .map(|b| ui::disabled(b, !can_up))
                                .when(can_up, |b| b.on_click(cx.listener(move |this, _, _, cx| this.move_job(i, i - 1, cx)))),
                        )
                        .child(
                            ui::action_button_compact(SharedString::from(format!("move-down-{stable_job_id}")), "", ui::ButtonTone::Secondary)
                                .size(u(ui::BTN_H))
                                .px_0()
                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Move down (Alt+Down)".into())).into())
                                .child(
                                    gpui::svg()
                                        .path("icons/chevron.svg")
                                        .size(u(12.))
                                        .text_color(rgb(theme::body())),
                                )
                                .map(|b| ui::disabled(b, !can_down))
                                .when(can_down, |b| b.on_click(cx.listener(move |this, _, _, cx| this.move_job(i, i + 1, cx)))),
                        )
                        .child(
                            ui::action_button_compact(SharedString::from(format!("move-top-{stable_job_id}")), "Top", ui::ButtonTone::Secondary)
                                .map(|b| ui::disabled(b, !can_prioritize))
                                .when(can_prioritize, |b| b.on_click(cx.listener(move |this, _, _, cx| this.prioritize_key(&top_sid, &top_url, cx)))),
                        )
                    })
                    .when(!is_cancelling, |d| {
                        d.child(ui::action_button_compact(SharedString::from(format!("cancel-{stable_job_id}")), "Cancel", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.cancel_key(&cancel_sid, &cancel_url, cx))))
                    }),
            )
            .into_any_element()
        };
        let rows: Vec<AnyElement> = if grouped {
            let mut order: Vec<(String, String, Vec<usize>)> = Vec::new();
            let mut pos_by_sid: HashMap<String, usize> = HashMap::new();
            for (i, job) in self.queue.iter().enumerate() {
                if let Some(&pos) = pos_by_sid.get(&job.source.id) {
                    order[pos].2.push(i);
                } else {
                    pos_by_sid.insert(job.source.id.clone(), order.len());
                    order.push((job.source.id.clone(), job.source.name.clone(), vec![i]));
                }
            }
            let mut out = Vec::new();
            for (_, sname, idxs) in order {
                out.push(
                    div()
                        .pt(u(14.))
                        .pb(u(6.))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .child(ui::section_label(sname, Some(idxs.len())))
                        .into_any_element(),
                );
                for i in idxs {
                    out.push(render_row(self, i, &self.queue[i], cx));
                }
            }
            out
        } else {
            self.queue.iter().enumerate().map(|(i, job)| render_row(self, i, job, cx)).collect()
        };
        let empty = self.queue.is_empty();
        let space_warning = self.space_warning.clone();
        let page = div()
            .id("downloads")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.drag_from.is_some() {
                    this.drag_from = None;
                    this.drag_over = None;
                    cx.notify();
                }
            }))
            .px(u(ui::PAGE_PAD))
            .pt(u(14.))
            .pb(u(40.))
            .when_some(space_warning, |d, warn| {
                d.child(
                    div().mb(u(12.)).child(ui::notice_banner(
                        warn,
                        ui::ToastTone::Warn,
                        "dl-space-dismiss",
                        cx.listener(|this, _, _, cx| {
                            this.space_warning = None;
                            cx.notify();
                        }),
                    )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(div().flex_1().min_w(u(120.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(if self.paused && empty { theme::warning() } else { theme::faint() })).child(if empty && !self.paused { String::new() } else { note }))
                    .when(!empty, |d| {
                        d.child(ui::filter_chip("group-src", "Group by source", grouped).on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.group_by_source;
                            this.set_group_by_source(next, cx);
                            if let Some(store) = this.store.clone() {
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_group_by_source = next));
                            }
                        })))
                    })
                    .when(!empty || self.paused, |d| d.child(ui::action_button("pause-queue", if self.paused { "Resume" } else { "Pause" }, if self.paused { ui::ButtonTone::Primary } else { ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx)))))
                    .when(failed > 0, |d| d.child(ui::action_button("retry", retry_label, ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.retry(cx)))))
                    .when(failed > 0, |d| d.child(ui::action_button("clear-failed", "Clear failed", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.clear_failed(cx)))))
                    .when(!empty, |d| {
                        d.child(ui::confirm_button("cancel-all", "Cancel all", ui::confirm_label("cancel all"), cancel_armed).on_click(cx.listener(|this, _, _, cx| {
                            if this.confirm_cancel_all.is_some_and(|t| t.elapsed() < ui::CONFIRM_FOR) {
                                this.cancel_all(cx);
                            } else {
                                let stamp = std::time::Instant::now();
                                this.confirm_cancel_all = Some(stamp);
                                this.confirm_cancel_task = Some(cx.spawn(async move |this, cx| {
                                    cx.background_executor().timer(ui::CONFIRM_FOR).await;
                                    let _ = this.update(cx, |this, cx| {
                                        if this.confirm_cancel_all == Some(stamp) {
                                            this.confirm_cancel_all = None;
                                            this.confirm_cancel_task = None;
                                            cx.notify();
                                        }
                                    });
                                }));
                                cx.notify();
                            }
                        })))
                    })
                    .when(!empty, |d| {
                        d.child(button("open-folder", "Open folder").on_click(|_, _, _| {
                            if let Some(dir) = dir() {
                                crate::open_folder(&dir);
                            }
                        }))
                    }),
            )
            .child(div().pt(u(20.)).children(rows))
            .when(empty, |d| {
                let browse_btn = ui::action_button("dl-empty-browse", "Browse", ui::ButtonTone::Primary).on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::ShowBrowse), cx);
                });
                let folder_btn = button("empty-open-folder", "Open folder").on_click(|_, _, _| {
                    if let Some(dir) = dir() {
                        crate::open_folder(&dir);
                    }
                });
                let actions = div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(u(8.))
                    .child(browse_btn)
                    .child(folder_btn);
                d.child(ui::empty_state(
                    "icons/download.svg",
                    if self.paused { "Queue paused" } else { "Nothing queued" },
                    if self.paused {
                        "Resume the queue to start downloading newly added chapters."
                    } else {
                        "Right-click a chapter on a series page (or open the DL menu and choose Unread) to save chapters offline as folders or CBZ."
                    },
                    Some(gpui::IntoElement::into_any_element(actions)),
                ))
            });
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.focus.focus(window, cx);
            }))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                let m = &ev.keystroke.modifiers;
                if ev.keystroke.key == "space" && !m.modified() {
                    if !this.queue.is_empty() || this.paused {
                        this.toggle_pause(cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                if this.queue.is_empty() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "down" if m.alt && !this.group_by_source => {
                        if let Some(fi) = this.focused_idx && this.last_waiting_index().is_some_and(|lw| fi < lw) {
                            this.move_job(fi, fi + 1, cx);
                            cx.stop_propagation();
                        }
                    }
                    "up" if m.alt && !this.group_by_source => {
                        if let Some(fi) = this.focused_idx && fi > 0 {
                            this.move_job(fi, fi - 1, cx);
                            cx.stop_propagation();
                        }
                    }
                    "down" if !m.modified() => {
                        this.focused_idx = Some(this.focused_idx.map_or(0, |i| (i + 1).min(this.queue.len() - 1)));
                        this.scroll_focused_into_view();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" if !m.modified() => {
                        this.focused_idx = Some(this.focused_idx.map_or(0, |i| i.saturating_sub(1)));
                        this.scroll_focused_into_view();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" if !m.modified() => {
                        if let Some(fi) = this.focused_idx
                            && let Some(job) = this.queue.get(fi)
                        {
                            let key = job.key();
                            if matches!(this.states.get(&key), Some(State::Failed(_))) {
                                this.retry_key(&key.0, &key.1, cx);
                                cx.stop_propagation();
                            }
                        }
                    }
                    "delete" | "backspace" if !m.modified() => {
                        if let Some(fi) = this.focused_idx
                            && let Some(job) = this.queue.get(fi)
                        {
                            let key = job.key();
                            if !matches!(this.states.get(&key), Some(State::Running(_, _))) {
                                this.cancel_key(&key.0, &key.1, cx);
                                cx.stop_propagation();
                            }
                        }
                    }
                    _ => {}
                }
            }))
            .child(page)
            .child(crate::scrollbar("downloads-scroll", self.scroll.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_mihons() {
        assert_eq!(valid_name(" ..Re:Zero? / Part 2.. ", 240), "Re_Zero_ _ Part 2");
        assert_eq!(valid_name("...", 240), "(invalid)");
        assert_eq!(valid_name("...", 4), "____");
        assert_eq!(valid_name("", 0), "");
        assert_eq!(valid_name("ééé", 4), "éé");
        assert_eq!(valid_name("abc   def", 6), "abc");
        assert_eq!(valid_name("abc...def", 6), "abc");
        assert_eq!(valid_name("CON", 240), "CON_");
        assert_eq!(valid_name("CON .txt", 240), "CON_.txt");
        assert_eq!(valid_name("nul.txt", 240), "nul_.txt");
        assert_eq!(valid_name("CONIN$", 240), "CONIN$_");
        assert_eq!(valid_name("CONOUT$", 240), "CONOUT$_");
        assert_eq!(valid_name("COM\u{00B9}.txt", 240), "COM\u{00B9}_.txt");
        assert_eq!(valid_name("LPT\u{00B3}", 240), "LPT\u{00B3}_");
        assert!(valid_name("CON.txt", 7).len() <= 7);
        assert_eq!(valid_name("CON.txt", 7), "CO_.txt");
        assert!(valid_name("...", 6).len() <= 6);
        assert!(chapter_byte_budget(Path::new(&"a".repeat(210))) < MAX_NAME_BYTES);
        assert_eq!(chapter_name(&json!({ "name": "Ch. 1", "scanlator": "Team" })), "Team_Ch. 1");
        assert_eq!(chapter_name(&json!({ "name": "Ch. 1", "scanlator": "" })), "Ch. 1");
        assert_eq!(chapter_name(&json!({ "name": " " })), "Chapter");
    }

    #[test]
    fn folder_matching_avoids_prefix_collisions() {
        assert!(folder_matches_source_name("Manga (EN)", "Manga"));
        assert!(folder_matches_source_name("Manga (JP)", "Manga"));
        assert!(!folder_matches_source_name("Manga (Sub) (EN)", "Manga"));
        assert!(!folder_matches_source_name("MangaPlus (EN)", "Manga"));
        assert!(!folder_matches_source_name("Manga", "Manga"));
    }

    #[test]
    fn chapter_names_skips_empty_and_tmp_dirs() {
        let root = std::env::temp_dir().join(format!("nano-dl-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Empty")).unwrap();
        std::fs::create_dir_all(root.join("Ch1_tmp")).unwrap();
        std::fs::write(root.join("Ch1_tmp").join("1.jpg"), b"x").unwrap();
        std::fs::create_dir_all(root.join("Ch2")).unwrap();
        std::fs::write(root.join("Ch2").join("1.jpg"), b"x").unwrap();
        std::fs::create_dir_all(root.join("Notes")).unwrap();
        std::fs::write(root.join("Notes").join("readme.txt"), b"hi").unwrap();
        assert_eq!(chapter_names(&root), HashSet::from(["Ch2".to_string()]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_jxl_heif_and_validates_truncation() {
        assert_eq!(detect_image_ext(&[0xff, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some("jxl"));
        assert_eq!(detect_image_ext(b"\x00\x00\x00\x0CJXL \x0D\x0A\x87\x0A\x00\x00\x00\x00"), Some("jxl"));
        let heic = b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1heic";
        assert_eq!(detect_image_ext(heic), Some("heic"));
        let heif = b"\x00\x00\x00\x18ftypmif1\x00\x00\x00\x00mif1miaf";
        assert_eq!(detect_image_ext(heif), Some("heif"));
        assert!(is_image(Path::new("001.heic")));
        assert!(is_image(Path::new("001.heif")));
        assert!(is_page_complete(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xFF, 0xD9], "jpg"));
        assert!(!is_page_complete(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10], "jpg"));
        assert!(!is_page_complete(&[], "png"));
        assert!(!is_page_complete(b"\x89PNG\r\n\x1a\n0123456789abcdefIEND", "png"), "PNG missing CRC must fail");
        assert!(is_page_complete(b"\x89PNG\r\n\x1a\n0123456789abcdefIEND\xaeB`\x82", "png"));
        assert!(is_page_complete(b"RIFF\x04\x00\x00\x00WEBP", "webp"));
        assert!(!is_page_complete(b"RIFF\x99\x00\x00\x00WEBP", "webp"));
        let anim_webp = b"RIFF\x18\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x02\x00\x00\x00";
        assert!(is_animated_webp(anim_webp));
        let static_webp = b"RIFF\x18\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x00\x00\x00\x00";
        assert!(!is_animated_webp(static_webp));
    }

    #[test]
    fn archive_round_trips() {
        let root = std::env::temp_dir().join(format!("nano-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pages = root.join("pages");
        std::fs::create_dir_all(&pages).unwrap();
        std::fs::write(pages.join("10.jpg"), b"ten").unwrap();
        std::fs::write(pages.join("2.png"), b"two").unwrap();
        let read = |files: Vec<PathBuf>| files.iter().map(|p| std::fs::read(p).unwrap()).collect::<Vec<_>>();
        assert_eq!(read(images_in(&pages).unwrap()), [b"two", b"ten"]);
        let cbz = root.join("Ch. 1.cbz");
        pack(&pages, &cbz).unwrap();
        assert_eq!(chapter_names(&root), HashSet::from(["Ch. 1".to_string(), "pages".to_string()]));
        let out = extract(&cbz).unwrap();
        assert_eq!(read(out), [b"two", b"ten"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn extract_enforces_caps_and_reports_encrypted_errors() {
        let root = std::env::temp_dir().join(format!("nano-dl-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pages = root.join("pages");
        std::fs::create_dir_all(&pages).unwrap();
        std::fs::write(pages.join("1.jpg"), vec![b'A'; 512]).unwrap();
        std::fs::write(pages.join("2.jpg"), vec![b'B'; 512]).unwrap();
        let cbz = root.join("Ch.cbz");
        pack(&pages, &cbz).unwrap();
        let out = root.join("out");
        assert!(extract_with_limits_checked(&cbz, &out, 128, 2048, 10).is_err(), "entry cap must reject");
        assert!(!out.with_extension("part").exists(), "part dir must be cleaned up on reject");
        assert!(extract_with_limits_checked(&cbz, &out, 1024, 600, 10).is_err(), "total cap must reject");
        assert!(extract_with_limits_checked(&cbz, &out, 1024, 2048, 1).is_err(), "entry count cap must reject");
        assert_eq!(extract_with_limits_checked(&cbz, &out, 1024, 2048, 10).unwrap().len(), 2);

        // Encrypted archive round-trip via per-archive password memory.
        let enc_cbz = root.join("Secret.cbz");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&enc_cbz).unwrap());
            let opts = zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "hunter2");
            z.start_file("001.jpg", opts).unwrap();
            std::io::Write::write_all(&mut z, b"secret-bytes").unwrap();
            z.finish().unwrap();
        }
        let enc_out = root.join("enc_out");
        set_archive_password(&enc_cbz, "");
        let prev_global = cbz_password();
        set_cbz_password("");
        let err = extract_with_limits_checked(&enc_cbz, &enc_out, 1024, 2048, 10).unwrap_err();
        assert!(is_password_error(&err), "expected password error, got: {err}");
        assert!(!enc_out.with_extension("part").exists());
        set_archive_password(&enc_cbz, "wrong");
        let err = extract_with_limits_checked(&enc_cbz, &enc_out, 1024, 2048, 10).unwrap_err();
        assert!(is_password_error(&err), "expected wrong-password error, got: {err}");
        set_archive_password(&enc_cbz, "hunter2");
        assert_eq!(extract_with_limits_checked(&enc_cbz, &enc_out, 1024, 2048, 10).unwrap().len(), 1);
        set_archive_password(&enc_cbz, "");
        set_cbz_password(&prev_global);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remember_and_prune_sidecar_work_atomically() {
        let root = std::env::temp_dir().join(format!("nano-remember-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let manga = json!({ "title": "Concurrent" });
        let handles: Vec<_> = (0..16)
            .map(|i| {
                let d = root.clone();
                let m = manga.clone();
                std::thread::spawn(move || remember_in_dir(&d, "src.a", &m, &json!({ "url": format!("/c{i}"), "name": format!("Ch {i}") })))
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let saved: Value = serde_json::from_slice(&std::fs::read(root.join(SIDECAR)).unwrap()).unwrap();
        assert_eq!(saved["source_id"].as_str(), Some("src.a"));
        assert_eq!(saved["chapters"].as_array().unwrap().len(), 16, "no concurrent chapter entry may be lost");
        assert!(!root.join(format!("{SIDECAR}.tmp")).exists());

        prune_sidecar_in_dir(&root, &HashSet::from(["Ch 0".to_string(), "Ch 3".to_string()]));
        let pruned: Value = serde_json::from_slice(&std::fs::read(root.join(SIDECAR)).unwrap()).unwrap();
        assert_eq!(pruned["chapters"].as_array().unwrap().len(), 2);

        prune_sidecar_in_dir(&root, &HashSet::new());
        assert!(!root.join(SIDECAR).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn source_limit_and_disk_space_helpers_behave_cleanly() {
        let active = HashSet::from(["a".to_string(), "b".to_string()]);
        assert!(can_start_with_source_limit(&active, "c", 0));
        assert!(can_start_with_source_limit(&active, "a", 2));
        assert!(!can_start_with_source_limit(&active, "c", 2));
        assert!(can_start_with_source_limit(&active, "c", 3));
        assert!(available_disk_bytes(&std::env::temp_dir()).is_none_or(|b| b > 0));
    }

    #[test]
    fn compress_preserves_alpha_png() {
        let prev = DATA_SAVER.swap(true, Ordering::Relaxed);
        // Generate a noisy RGBA image so the encoded PNG genuinely exceeds the 180 KB threshold.
        let mut seed: u32 = 0x1234_5678;
        let img = image::RgbaImage::from_fn(260, 260, |x, y| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let r = (seed >> 24) as u8;
            let g = (seed >> 16) as u8;
            let b = (seed >> 8) as u8;
            let a = if x == 0 && y == 0 { 0 } else { 255 };
            image::Rgba([r, g, b, a])
        });
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        assert!(buf.len() >= 180 * 1024, "test PNG should exceed compression threshold (got {})", buf.len());
        let out = maybe_compress_page(buf.clone());
        assert_eq!(out, buf);
        DATA_SAVER.store(prev, Ordering::Relaxed);
    }

    #[test]
    fn delete_series_by_name_refuses_ambiguous_cross_language_delete() {
        let root = std::env::temp_dir().join(format!("nano-dl-del-safe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let en = root.join("MangaDex (EN)").join("Solo");
        let ja = root.join("MangaDex (JA)").join("Solo");
        std::fs::create_dir_all(&en).unwrap();
        std::fs::create_dir_all(&ja).unwrap();
        // Neither has sidecar source_id: must NOT wipe both languages blindly.
        delete_series_by_name_in(&root, "md-en", "MangaDex", "Solo");
        assert!(en.is_dir() && ja.is_dir(), "ambiguous untagged folders across languages must be spared");
        // Tag EN only: must delete EN and leave JA untouched.
        std::fs::write(en.join(SIDECAR), r#"{"source_id":"md-en"}"#).unwrap();
        delete_series_by_name_in(&root, "md-en", "MangaDex", "Solo");
        assert!(!en.exists(), "exact source_id match must be deleted");
        assert!(ja.is_dir(), "unmatched other-language folder must be spared");
        // Single remaining folder with no sidecar: allowed to delete.
        delete_series_by_name_in(&root, "md-ja", "MangaDex", "Solo");
        assert!(!ja.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn index_key_normalizes_windows_prefixes_slashes_and_drive_case() {
        assert_eq!(index_key(Path::new(r"\\?\c:/downloads/Solo")), r"C:\downloads\Solo");
        assert_eq!(index_key(Path::new(r"\\?\UNC\server\share\Solo")), r"\\server\share\Solo");
        assert_eq!(index_key(Path::new(r"d:\dl\Solo")), r"D:\dl\Solo");
    }

    #[test]
    fn delete_staging_spares_finished_folders_and_archives() {
        let root = std::env::temp_dir().join(format!("nano-dl-staging-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ch1 = json!({ "name": "Chapter 1" });
        let ch2 = json!({ "name": "Chapter 2" });
        let done_dir = root.join("Chapter 1");
        let tmp_dir = root.join(format!("Chapter 1{TMP}"));
        std::fs::create_dir_all(&done_dir).unwrap();
        std::fs::create_dir_all(&tmp_dir).unwrap();
        std::fs::write(done_dir.join("001.jpg"), b"done").unwrap();
        std::fs::write(tmp_dir.join("001.jpg"), b"part").unwrap();
        std::fs::write(root.join("Chapter 2.cbz"), b"zip").unwrap();
        std::fs::write(root.join("Chapter 2.cbz.part"), b"part").unwrap();

        delete_staging_in_dir(&root, &ch1);
        assert!(!tmp_dir.exists(), "staging _tmp folder must be removed on cancel");
        assert!(done_dir.join("001.jpg").is_file(), "finished chapter folder must survive cancel");

        delete_staging_in_dir(&root, &ch2);
        assert!(!root.join("Chapter 2.cbz.part").exists(), "staging .cbz.part must be removed on cancel");
        assert!(root.join("Chapter 2.cbz").is_file(), "finished .cbz must survive cancel");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn matched_chapter_name_resolves_legacy_names_without_double_count() {
        let ch = json!({ "name": "A Very Long Legacy Chapter Name That Exceeds Budget" });
        let legacy = chapter_name(&ch);
        let budgeted = chapter_name_in(&ch, 20);
        assert_ne!(legacy, budgeted);
        let on_disk = HashSet::from([legacy.clone()]);
        assert_eq!(matched_chapter_name(&on_disk, 20, &ch), Some(legacy.clone()));
        assert!(contains_chapter(&on_disk, 20, &ch));
        // Inserting matched name into `have` prevents Saved::resolve from appending `legacy` twice.
        let have = HashSet::from([matched_chapter_name(&on_disk, 20, &ch).unwrap().to_lowercase()]);
        let rest: Vec<&String> = on_disk.iter().filter(|n| !have.contains(&n.to_lowercase())).collect();
        assert!(rest.is_empty(), "legacy chapter must not appear twice: {rest:?}");
    }

    #[test]
    fn delete_in_dir_removes_finished_and_staging_and_reports_success() {
        let root = std::env::temp_dir().join(format!("nano-dl-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ch = json!({ "name": "Chapter 7" });
        std::fs::create_dir_all(root.join("Chapter 7")).unwrap();
        std::fs::create_dir_all(root.join(format!("Chapter 7{TMP}"))).unwrap();
        std::fs::write(root.join("Chapter 7").join("001.jpg"), b"ok").unwrap();
        std::fs::write(root.join("Chapter 7.cbz"), b"zip").unwrap();
        std::fs::write(root.join("Chapter 7.cbz.part"), b"part").unwrap();
        assert!(delete_chapter_in_dir(&root, &ch));
        assert!(!root.join("Chapter 7").exists());
        assert!(!root.join(format!("Chapter 7{TMP}")).exists());
        assert!(!root.join("Chapter 7.cbz").exists());
        assert!(!root.join("Chapter 7.cbz.part").exists());
        assert!(!delete_chapter_in_dir(&root.join("missing"), &ch), "missing series dir must report failure");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_check_token_helper_rejects_cancelled_or_superseded_entries() {
        let k1 = ("src".to_string(), "/ch1".to_string());
        let k2 = ("src".to_string(), "/ch2".to_string());
        let mut pending = HashMap::from([(k1.clone(), 2u64)]);
        assert!(!should_accept_pending(&mut pending, &k1, 1), "stale token must be rejected");
        assert_eq!(pending.get(&k1), Some(&2u64), "stale rejection must keep newer token");
        assert!(!should_accept_pending(&mut pending, &k2, 1), "cancelled key must be rejected");
        assert!(should_accept_pending(&mut pending, &k1, 2), "matching token must be accepted");
        assert!(!pending.contains_key(&k1), "accepted key must be removed from pending");
    }
}

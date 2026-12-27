//! Three font slots, each with a bundled default. Other fonts come from Google Fonts into the data folder.

use gpui::{App, SharedString};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

pub const SLOTS: [(&str, &str, &str); 3] = [
    ("display", "Headings", "Big Shoulders Display"),
    ("sans", "Text", "IBM Plex Sans"),
    ("mono", "Labels and numbers", "IBM Plex Mono"),
];

pub fn google() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| include_str!("../fonts/google-fonts.txt").lines().collect())
}

static DIR: OnceLock<PathBuf> = OnceLock::new();
static CHOSEN: RwLock<[Option<String>; 3]> = RwLock::new([None, None, None]);
static LOADED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn set_dir(dir: PathBuf) {
    let _ = DIR.set(dir);
}

pub fn dir() -> PathBuf {
    DIR.get().cloned().unwrap_or_default()
}

pub fn choose(chosen: &HashMap<String, String>) {
    *CHOSEN.write().unwrap_or_else(|e| e.into_inner()) = SLOTS.map(|(key, ..)| chosen.get(key).cloned());
}

fn family(slot: usize) -> SharedString {
    CHOSEN.read().unwrap_or_else(|e| e.into_inner())[slot].clone().unwrap_or_else(|| SLOTS[slot].2.to_string()).into()
}

pub fn display() -> SharedString {
    family(0)
}

pub fn sans() -> SharedString {
    family(1)
}

pub fn mono() -> SharedString {
    family(2)
}

/// Platform fallback for the small Japanese labels, avoiding a bundled CJK font.
pub fn cjk() -> &'static str {
    if cfg!(target_os = "macos") {
        "Hiragino Sans"
    } else if cfg!(windows) {
        "Yu Gothic UI"
    } else {
        "Noto Sans CJK JP"
    }
}

/// Ordered cross-platform fallback stack covering JP/KR/SC/TC, Arabic, Hebrew,
/// Devanagari, Thai, Cyrillic, Greek, symbols, and emoji without bundling large fonts.
pub fn fallback_list() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &[
            "Hiragino Sans",
            "Apple SD Gothic Neo",
            "PingFang SC",
            "PingFang TC",
            "Geeza Pro",
            "Arial Hebrew",
            "Kohinoor Devanagari",
            "Thonburi",
            "Apple Symbols",
            "Apple Color Emoji",
        ]
    } else if cfg!(windows) {
        &[
            "Yu Gothic UI",
            "Meiryo",
            "Malgun Gothic",
            "Microsoft YaHei UI",
            "Microsoft JhengHei UI",
            "Nirmala UI",
            "Leelawadee UI",
            "Segoe UI",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
            "Arial",
        ]
    } else {
        &[
            "Noto Sans CJK JP",
            "Noto Sans CJK KR",
            "Noto Sans CJK SC",
            "Noto Sans CJK TC",
            "Noto Sans Arabic",
            "Noto Sans Hebrew",
            "Noto Sans Devanagari",
            "Noto Sans Thai",
            "Noto Sans Symbols 2",
            "Noto Color Emoji",
        ]
    }
}

pub fn fallbacks() -> gpui::FontFallbacks {
    static FALLBACKS: OnceLock<gpui::FontFallbacks> = OnceLock::new();
    FALLBACKS
        .get_or_init(|| gpui::FontFallbacks::from_fonts(fallback_list().iter().map(|s| (*s).to_string()).collect()))
        .clone()
}

pub fn files() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir()) else { return vec![] };
    let names = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).map(|n| n.to_lowercase());
    names.filter(|n| n.ends_with(".ttf") || n.ends_with(".otf")).collect()
}

pub fn installed(files: &[String], family: &str) -> bool {
    let want = family.replace(' ', "").to_lowercase();
    files.iter().any(|f| f.split(['-', '[', '.']).next() == Some(&want))
}

pub fn load(cx: &App) {
    let Ok(entries) = std::fs::read_dir(dir()) else { return };
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let new: Vec<(PathBuf, Vec<u8>)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("otf"))
                && !loaded.contains(p)
        })
        .filter_map(|p| std::fs::read(&p).ok().map(|b| (p, b)))
        .collect();
    if new.is_empty() {
        return;
    }
    let bytes = new.iter().map(|(_, b)| Cow::Owned(b.clone())).collect();
    match cx.text_system().add_fonts(bytes) {
        Ok(()) => loaded.extend(new.into_iter().map(|(p, _)| p)),
        Err(e) => tracing::warn!(target: "fonts", "{e}"),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Face {
    weight: String,
    url: String,
    ext: &'static str,
    subset: Option<String>,
}

fn is_windows_reserved(s: &str) -> bool {
    let up = s.to_ascii_uppercase();
    matches!(
        up.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

fn sanitize_font_stem(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains(['/', '\\', ':', '\0']) || trimmed.chars().any(char::is_control) {
        return Err("Invalid font family name".into());
    }
    let stem: String = trimmed.chars().filter(|c| c.is_alphanumeric()).take(80).collect();
    if stem.is_empty() || is_windows_reserved(&stem) {
        return Err("Invalid font family name".into());
    }
    Ok(stem)
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn font_ext(url: &str) -> Option<&'static str> {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    let file = path.rsplit('/').next().unwrap_or(&path);
    if path.ends_with(".otf") {
        Some("otf")
    } else if path.ends_with(".ttf") {
        Some("ttf")
    } else if file.contains('.') {
        // Reject explicit non-TTF/OTF extensions (.woff2, .woff, .eot, .svg, etc.).
        None
    } else {
        // Legacy Google Fonts URLs occasionally omit an extension.
        Some("ttf")
    }
}

fn is_https_font_url(url: &str) -> bool {
    let u = url.trim();
    u.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        && !u.contains('@')
        && !u.contains('\\')
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn parse_weight(block: &str) -> Option<String> {
    let raw = block.split("font-weight:").nth(1)?.trim_start().split([';', '}']).next()?.trim();
    let nums: Vec<u32> = raw.split_whitespace().filter_map(|p| p.parse::<u32>().ok()).collect();
    match nums.as_slice() {
        [single] => Some(single.to_string()),
        [start, end, ..] => Some(format!("{start}_{end}")),
        [] => None,
    }
}

fn faces(css: &str) -> Vec<Face> {
    let mut out = Vec::new();
    let mut parts = css.split("@font-face");
    let mut prev = parts.next().unwrap_or("");
    for block in parts {
        let subset = prev
            .rsplit_once("/*")
            .and_then(|(_, tail)| tail.split_once("*/"))
            .map(|(comment, _)| {
                comment
                    .trim()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                    .collect::<String>()
                    .trim_matches('_')
                    .to_string()
            })
            .filter(|s| !s.is_empty());
        let range_tag = block
            .split("unicode-range:")
            .nth(1)
            .and_then(|s| s.split([';', '}']).next())
            .map(|r| format!("{:08x}", (crate::fnv(r.trim()) & 0xffff_ffff) as u32));
        if let (Some(weight), Some(raw_url)) = (parse_weight(block), block.split("url(").nth(1).and_then(|s| s.split(')').next())) {
            let lower_block = block.to_ascii_lowercase();
            let is_woff2_fmt = lower_block.contains("format('woff2')")
                || lower_block.contains("format(\"woff2\")")
                || lower_block.contains("format(woff2)");
            let url = raw_url.trim().trim_matches(['\'', '"']).to_string();
            if !is_woff2_fmt && is_https_font_url(&url)
                && let Some(ext) = font_ext(&url)
            {
                out.push(Face { weight, url, ext, subset: subset.or(range_tag) });
            }
        }
        prev = block;
    }
    out
}

fn face_filename(stem: &str, face: &Face, count_for_weight: usize, index_in_weight: usize) -> String {
    if count_for_weight <= 1 {
        format!("{stem}-{}.{}", face.weight, face.ext)
    } else if let Some(sub) = face.subset.as_deref().filter(|s| !s.is_empty()) {
        format!("{stem}-{}-{sub}-{index_in_weight}.{}", face.weight, face.ext)
    } else {
        format!("{stem}-{}-{index_in_weight}.{}", face.weight, face.ext)
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::fs_util::atomic_write(path, bytes).map_err(|e| e.to_string())
}

pub fn download(name: &str) -> Result<usize, String> {
    let stem = sanitize_font_stem(name)?;
    // Force a non-WOFF2 User-Agent so Google Fonts serves TTF/OTF files GPUI can load.
    const FONT_UA: &str = "KuroYomi/1.0";
    let agent = crate::net::agent(crate::net::Profile::HttpsStrict);
    let encoded = url_encode_query(name.trim());
    // Not every family has every weight.
    let css_res = [format!("{encoded}:400,500,600,700"), encoded]
        .iter()
        .find_map(|f| {
            crate::net::execute_with_retry(1, true, true, || {
                agent
                    .get(format!("https://fonts.googleapis.com/css?family={f}"))
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .header("User-Agent", FONT_UA)
                    .call()
            })
            .ok()
        })
        .ok_or("couldn't reach Google Fonts")?;
    let css = crate::net::read_string_capped(css_res, 2 * 1024 * 1024)?;
    let faces = faces(&css);
    if faces.is_empty() {
        return Err("Google Fonts has no TTF/OTF family by that name".into());
    }
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let mut totals: HashMap<String, usize> = HashMap::new();
    for f in &faces {
        *totals.entry(f.weight.clone()).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for face in &faces {
        let idx = seen.entry(face.weight.clone()).or_default();
        let this_idx = *idx;
        *idx += 1;
        let res = crate::net::execute_with_retry(1, true, true, || {
            agent
                .get(&face.url)
                .config()
                .http_status_as_error(false)
                .build()
                .header("User-Agent", FONT_UA)
                .call()
        })
        .map_err(|e| crate::net::redact_log(&e.to_string()))?;
        let bytes = crate::net::read_bytes_capped(res, 20 * 1024 * 1024)?;
        let file = dir().join(face_filename(&stem, face, totals[&face.weight], this_idx));
        write_atomic(&file, &bytes)?;
    }
    Ok(faces.len())
}

pub fn folder() -> String {
    Path::new(&dir()).display().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn installed_matches_whole_families() {
        let files = vec!["robotomono-400.ttf".to_string(), "inter[opsz,wght].ttf".to_string()];
        assert!(super::installed(&files, "Roboto Mono") && super::installed(&files, "Inter"));
        assert!(!super::installed(&files, "Roboto") && !super::installed(&files, "Google Sans"));
    }

    #[test]
    fn the_google_list_has_google_sans() {
        assert!(super::google().len() > 1500 && super::google().contains(&"Google Sans"));
    }

    #[test]
    fn reads_weights_variable_ranges_subsets_and_skips_woff2() {
        let css = "/* cyrillic */\n@font-face {\n  font-weight: 400 700;\n  src: url('https://fonts.gstatic.com/a.ttf') format('truetype');\n  unicode-range: U+0400-045F;\n}\n/* latin */\n@font-face {\n  font-weight: 400 700;\n  src: url(https://fonts.gstatic.com/b.otf?v=woff2) format('opentype');\n  unicode-range: U+0000-00FF;\n}\n@font-face {\n  font-weight: 400;\n  src: url(https://fonts.gstatic.com/c.woff2) format('woff2');\n}";
        let parsed = super::faces(css);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].weight, "400_700");
        assert_eq!(parsed[0].ext, "ttf");
        assert_eq!(parsed[0].subset.as_deref(), Some("cyrillic"));
        assert_eq!(parsed[1].ext, "otf", "query string containing woff2 must not confuse path extension");
        assert_eq!(parsed[1].subset.as_deref(), Some("latin"));
        let f0 = super::face_filename("Inter", &parsed[0], 2, 0);
        let f1 = super::face_filename("Inter", &parsed[1], 2, 1);
        assert_ne!(f0, f1, "different scripts sharing a weight must not overwrite each other");
        assert!(super::installed(&[f0.to_lowercase()], "Inter"));
        assert!(super::faces("nope").is_empty());
    }

    #[test]
    fn sanitizes_font_names_and_url_encodes_queries() {
        assert!(super::sanitize_font_stem("../../etc/passwd").is_err());
        assert!(super::sanitize_font_stem("CON").is_err());
        assert!(super::sanitize_font_stem("   ").is_err());
        assert_eq!(super::sanitize_font_stem("IBM Plex Sans").unwrap(), "IBMPlexSans");
        assert_eq!(super::url_encode_query("A&B C+D"), "A%26B%20C%2BD");
        assert_eq!(super::font_ext("https://fonts.gstatic.com/x.woff"), None);
        assert_eq!(super::font_ext("https://fonts.gstatic.com/x.eot"), None);
        assert_eq!(super::font_ext("https://fonts.gstatic.com/s/font"), Some("ttf"));
        let css = "@font-face { font-weight: 400; src: url('https://fonts.gstatic.com/x') format(woff2); }";
        assert!(super::faces(css).is_empty());
    }
}

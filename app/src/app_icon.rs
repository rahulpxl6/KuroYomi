//! Dynamic KuroYomi Logo Studio renderer.
//!
//! Combines 24 embedded kanji alpha masks (plus the bespoke hero `玄` modern calligraphy brush mask)
//! with 12 distinct procedural icon designs (`Brush`, `Borderless`, `Bordered`, `Neon`, `Panel`,
//! `Eclipse`, `Glass`, `Hanko`, `Cyber`, `Peel`, `Filled`, `GlyphOnly`) and 4 surface modes
//! (`Auto`, `Obsidian`, `TrueBlack`, `Light`).
//!
//! Renders native BGRA bitmaps so the sidebar mark, About hero card, App Lock emblem, Appearance
//! Logo Studio live previews, and Win32 window/taskbar icon (`WM_SETICON`) all stay pixel-accurate
//! and switch instantaneously.

use crate::theme;
use gpui::RenderImage;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

const GEN_BRUSH_PNG: &[u8] = include_bytes!("../assets/icons/kanji/gen_brush.png");

/// Default signature KuroYomi Void & Electric Violet palette.
pub const VIOLET_DARK_BORDER: u32 = 0x5C4A80;
pub const VIOLET_DARK_GLYPH_TOP: u32 = 0xD8B4FE;
pub const VIOLET_DARK_GLYPH_MID: u32 = 0x9D54F6;
pub const VIOLET_DARK_GLYPH_BOT: u32 = 0x6B24D4;
pub const VIOLET_LIGHT_BORDER: u32 = 0xA78BFA;
pub const VIOLET_LIGHT_GLYPH_TOP: u32 = 0x7C3AED;
pub const VIOLET_LIGHT_GLYPH_MID: u32 = 0x6D28D9;
pub const VIOLET_LIGHT_GLYPH_BOT: u32 = 0x3B0764;
pub const VIOLET_FILLED_TOP: u32 = 0x8B5CF6;
pub const VIOLET_FILLED_BOT: u32 = 0x4C1D95;
pub const VIOLET_ACCENT_ID: &str = "violet";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphInfo {
    pub slug: &'static str,
    pub kanji: &'static str,
    pub romaji: &'static str,
    pub meaning: &'static str,
    pub png: &'static [u8],
}

/// 24 curated Japanese marks: all 19 requested by the user (`玄` default) + 5 KuroYomi extras.
pub const GLYPHS: &[GlyphInfo] = &[
    GlyphInfo { slug: "gen", kanji: "玄", romaji: "Gen", meaning: "Deep", png: include_bytes!("../assets/icons/kanji/gen.png") },
    GlyphInfo { slug: "kuro", kanji: "黒", romaji: "Kuro", meaning: "Black", png: include_bytes!("../assets/icons/kanji/kuro.png") },
    GlyphInfo { slug: "sumi", kanji: "墨", romaji: "Sumi", meaning: "Ink", png: include_bytes!("../assets/icons/kanji/sumi.png") },
    GlyphInfo { slug: "yoru", kanji: "夜", romaji: "Yoru", meaning: "Night", png: include_bytes!("../assets/icons/kanji/yoru.png") },
    GlyphInfo { slug: "mei", kanji: "冥", romaji: "Mei", meaning: "Abyss", png: include_bytes!("../assets/icons/kanji/mei.png") },
    GlyphInfo { slug: "kage", kanji: "影", romaji: "Kage", meaning: "Shadow", png: include_bytes!("../assets/icons/kanji/kage.png") },
    GlyphInfo { slug: "yami", kanji: "闇", romaji: "Yami", meaning: "Dark", png: include_bytes!("../assets/icons/kanji/yami.png") },
    GlyphInfo { slug: "tsuki", kanji: "月", romaji: "Tsuki", meaning: "Moon", png: include_bytes!("../assets/icons/kanji/tsuki.png") },
    GlyphInfo { slug: "ga", kanji: "画", romaji: "Ga", meaning: "Art", png: include_bytes!("../assets/icons/kanji/ga.png") },
    GlyphInfo { slug: "maki", kanji: "巻", romaji: "Maki", meaning: "Scroll", png: include_bytes!("../assets/icons/kanji/maki.png") },
    GlyphInfo { slug: "ren", kanji: "連", romaji: "Ren", meaning: "Serial", png: include_bytes!("../assets/icons/kanji/ren.png") },
    GlyphInfo { slug: "waku", kanji: "枠", romaji: "Waku", meaning: "Panel", png: include_bytes!("../assets/icons/kanji/waku.png") },
    GlyphInfo { slug: "wa", kanji: "話", romaji: "Wa", meaning: "Story", png: include_bytes!("../assets/icons/kanji/wa.png") },
    GlyphInfo { slug: "satsu", kanji: "冊", romaji: "Satsu", meaning: "Volume", png: include_bytes!("../assets/icons/kanji/satsu.png") },
    GlyphInfo { slug: "sho", kanji: "書", romaji: "Sho", meaning: "Book", png: include_bytes!("../assets/icons/kanji/sho.png") },
    GlyphInfo { slug: "shou", kanji: "章", romaji: "Shō", meaning: "Chapter", png: include_bytes!("../assets/icons/kanji/shou.png") },
    GlyphInfo { slug: "peji", kanji: "頁", romaji: "Pēji", meaning: "Page", png: include_bytes!("../assets/icons/kanji/peji.png") },
    GlyphInfo { slug: "bun", kanji: "文", romaji: "Bun", meaning: "Text", png: include_bytes!("../assets/icons/kanji/bun.png") },
    GlyphInfo { slug: "ten", kanji: "典", romaji: "Ten", meaning: "Classic", png: include_bytes!("../assets/icons/kanji/ten.png") },
    GlyphInfo { slug: "shiori", kanji: "栞", romaji: "Shiori", meaning: "Mark", png: include_bytes!("../assets/icons/kanji/shiori.png") },
    GlyphInfo { slug: "hon", kanji: "本", romaji: "Hon", meaning: "Tome", png: include_bytes!("../assets/icons/kanji/hon.png") },
    GlyphInfo { slug: "yomi", kanji: "読", romaji: "Yomi", meaning: "Read", png: include_bytes!("../assets/icons/kanji/yomi.png") },
    GlyphInfo { slug: "kami", kanji: "紙", romaji: "Kami", meaning: "Paper", png: include_bytes!("../assets/icons/kanji/kami.png") },
    GlyphInfo { slug: "yume", kanji: "夢", romaji: "Yume", meaning: "Dream", png: include_bytes!("../assets/icons/kanji/yume.png") },
];

pub fn glyph_index_from_pref(pref: &str) -> usize {
    if pref.is_empty() {
        return 0;
    }
    GLYPHS
        .iter()
        .position(|g| g.slug == pref || g.kanji == pref)
        .unwrap_or(0)
}

pub fn glyph_info(index: usize) -> &'static GlyphInfo {
    &GLYPHS[index.min(GLYPHS.len() - 1)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconMode {
    Auto,
    Obsidian,
    TrueBlack,
    Light,
}

impl IconMode {
    pub fn from_pref(s: &str) -> Self {
        match s {
            "dark" | "obsidian" => Self::Obsidian,
            "amoled" | "black" => Self::TrueBlack,
            "light" => Self::Light,
            _ => Self::Auto,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Auto => "",
            Self::Obsidian => "dark",
            Self::TrueBlack => "amoled",
            Self::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Obsidian => "Obsidian",
            Self::TrueBlack => "True Black",
            Self::Light => "Crisp Pearl",
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Obsidian => 1,
            Self::TrueBlack => 2,
            Self::Light => 3,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Obsidian,
            2 => Self::TrueBlack,
            3 => Self::Light,
            _ => Self::Auto,
        }
    }
}

/// 12 distinct HD icon designs inspired by the KuroYomi brand concept sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    Brush,
    Borderless,
    Bordered,
    Neon,
    Panel,
    Eclipse,
    Glass,
    Hanko,
    Cyber,
    Peel,
    Filled,
    GlyphOnly,
}

impl IconStyle {
    pub const ALL: &'static [IconStyle] = &[
        Self::GlyphOnly,
        Self::Brush,
        Self::Borderless,
        Self::Bordered,
        Self::Neon,
        Self::Panel,
        Self::Eclipse,
        Self::Glass,
        Self::Hanko,
        Self::Cyber,
        Self::Peel,
        Self::Filled,
    ];

    pub fn from_pref(s: &str) -> Self {
        match s {
            "" | "glyph" | "glyph_flat" => Self::GlyphOnly,
            "brush" | "round" => Self::Brush,
            "borderless" | "flat" => Self::Borderless,
            "bordered" | "rim" => Self::Bordered,
            "neon" => Self::Neon,
            "panel" => Self::Panel,
            "eclipse" | "mon" => Self::Eclipse,
            "glass" => Self::Glass,
            "hanko" | "seal" => Self::Hanko,
            "cyber" | "tech" => Self::Cyber,
            "peel" | "fold" => Self::Peel,
            "filled" | "bloom" => Self::Filled,
            _ => Self::GlyphOnly,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::GlyphOnly => "",
            Self::Brush => "brush",
            Self::Borderless => "borderless",
            Self::Bordered => "bordered",
            Self::Neon => "neon",
            Self::Panel => "panel",
            Self::Eclipse => "eclipse",
            Self::Glass => "glass",
            Self::Hanko => "hanko",
            Self::Cyber => "cyber",
            Self::Peel => "peel",
            Self::Filled => "filled",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Brush => "Modern Brush",
            Self::Borderless => "Obsidian Flat",
            Self::Bordered => "Signature Rim",
            Self::Neon => "Neon Line Art",
            Self::Panel => "Manga Panel",
            Self::Eclipse => "Eclipse Mon",
            Self::Glass => "Glassmorphism",
            Self::Hanko => "Modern Hanko",
            Self::Cyber => "Cyber Tech",
            Self::Peel => "Page Peel",
            Self::Filled => "Violet Bloom",
            Self::GlyphOnly => "Glyph Only",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Brush => "Hero · Glow",
            Self::Borderless => "Clean fill",
            Self::Bordered => "Gradient rim",
            Self::Neon => "Hollow outline",
            Self::Panel => "Comic frame",
            Self::Eclipse => "Crest ring",
            Self::Glass => "Frosted panes",
            Self::Hanko => "Carved seal",
            Self::Cyber => "HUD circuit",
            Self::Peel => "Folded corner",
            Self::Filled => "Solid fill",
            Self::GlyphOnly => "Transparent",
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::GlyphOnly => 0,
            Self::Brush => 1,
            Self::Borderless => 2,
            Self::Bordered => 3,
            Self::Neon => 4,
            Self::Panel => 5,
            Self::Eclipse => 6,
            Self::Glass => 7,
            Self::Hanko => 8,
            Self::Cyber => 9,
            Self::Peel => 10,
            Self::Filled => 11,
        }
    }

    fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or(Self::GlyphOnly)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconPalette {
    pub is_dark: bool,
    pub bg_top: u32,
    pub bg_bot: u32,
    pub border_top: u32,
    pub border_bot: u32,
    pub glyph_top: u32,
    pub glyph_mid: u32,
    pub glyph_bot: u32,
    pub glow: u32,
    pub filled_top: u32,
    pub filled_bot: u32,
}

static MODE: AtomicU8 = AtomicU8::new(0);
static STYLE: AtomicU8 = AtomicU8::new(0);
static GLYPH: AtomicU8 = AtomicU8::new(0);
static FIXED_ACCENT: AtomicBool = AtomicBool::new(true);

type MaskData = (u32, u32, Vec<u8>);
static GEN_BRUSH_MASK: OnceLock<MaskData> = OnceLock::new();
static GLYPH_MASKS: OnceLock<Vec<MaskData>> = OnceLock::new();
type CacheKey = (u32, u8, IconStyle, usize, Option<u32>);
const IMG_CACHE_CAP: usize = 256;

struct IconLru {
    map: HashMap<CacheKey, Arc<RenderImage>>,
    order: VecDeque<CacheKey>,
}

impl IconLru {
    fn new() -> Self {
        Self { map: HashMap::new(), order: VecDeque::new() }
    }

    fn get(&mut self, key: &CacheKey) -> Option<Arc<RenderImage>> {
        let img = self.map.get(key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(*key);
        Some(img)
    }

    fn insert(&mut self, key: CacheKey, img: Arc<RenderImage>, cap: usize) -> Vec<Arc<RenderImage>> {
        let mut evicted = Vec::new();
        if let Some(old) = self.map.insert(key, img) {
            evicted.push(old);
        }
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
        while self.order.len() > cap {
            if let Some(oldest) = self.order.pop_front()
                && let Some(old) = self.map.remove(&oldest)
            {
                evicted.push(old);
            }
        }
        evicted
    }
}

static IMG_CACHE: LazyLock<Mutex<IconLru>> = LazyLock::new(|| Mutex::new(IconLru::new()));
static PENDING_DROPS: LazyLock<Mutex<Vec<Arc<RenderImage>>>> = LazyLock::new(Mutex::default);

/// Converts a logical pixel size into exact physical pixels matching app zoom and monitor DPI.
pub fn phys_px(logical: f32, window: &gpui::Window) -> u32 {
    (logical * crate::zoom() * window.scale_factor()).round().clamp(16.0, 512.0) as u32
}

/// Drops evicted icon textures from GPUI's atlas on the UI thread.
pub fn drain_dropped_images(window: &mut gpui::Window, cx: &mut gpui::App) {
    let batch = {
        let mut q = PENDING_DROPS.lock().unwrap_or_else(|e| e.into_inner());
        if q.is_empty() {
            return;
        }
        std::mem::take(&mut *q)
    };
    crate::drop_images(cx, Some(window), batch);
}

pub fn configure(mode: &str, style: &str, glyph: &str, fixed_accent: bool) {
    MODE.store(IconMode::from_pref(mode).as_u8(), Ordering::Relaxed);
    STYLE.store(IconStyle::from_pref(style).as_u8(), Ordering::Relaxed);
    GLYPH.store(glyph_index_from_pref(glyph) as u8, Ordering::Relaxed);
    FIXED_ACCENT.store(fixed_accent, Ordering::Relaxed);
}

pub fn active_mode() -> IconMode {
    IconMode::from_u8(MODE.load(Ordering::Relaxed))
}

pub fn active_style() -> IconStyle {
    IconStyle::from_u8(STYLE.load(Ordering::Relaxed))
}

pub fn active_glyph_index() -> usize {
    (GLYPH.load(Ordering::Relaxed) as usize).min(GLYPHS.len() - 1)
}

#[cfg(test)]
pub fn active_glyph() -> &'static GlyphInfo {
    glyph_info(active_glyph_index())
}

pub fn uses_fixed_accent() -> bool {
    FIXED_ACCENT.load(Ordering::Relaxed)
}

pub fn resolved_mode() -> IconMode {
    match active_mode() {
        IconMode::Auto => {
            if theme::is_light() {
                IconMode::Light
            } else {
                IconMode::Obsidian
            }
        }
        other => other,
    }
}

pub fn active_accent_override() -> Option<u32> {
    if uses_fixed_accent() {
        None
    } else {
        Some(theme::accent())
    }
}

pub fn palette(mode: IconMode, accent_override: Option<u32>) -> IconPalette {
    let eff = match mode {
        IconMode::Auto => {
            if theme::is_light() {
                IconMode::Light
            } else {
                IconMode::Obsidian
            }
        }
        m => m,
    };
    match (eff, accent_override) {
        (IconMode::Obsidian, None) => IconPalette {
            is_dark: true,
            bg_top: 0x1A1822,
            bg_bot: 0x0D0C12,
            border_top: VIOLET_DARK_BORDER,
            border_bot: 0x2E2646,
            glyph_top: VIOLET_DARK_GLYPH_TOP,
            glyph_mid: VIOLET_DARK_GLYPH_MID,
            glyph_bot: VIOLET_DARK_GLYPH_BOT,
            glow: 0x7C3AED,
            filled_top: VIOLET_FILLED_TOP,
            filled_bot: VIOLET_FILLED_BOT,
        },
        (IconMode::TrueBlack, None) => IconPalette {
            is_dark: true,
            bg_top: 0x060508,
            bg_bot: 0x000000,
            border_top: 0x6D4CC2,
            border_bot: 0x2B1E4F,
            glyph_top: VIOLET_DARK_GLYPH_TOP,
            glyph_mid: VIOLET_DARK_GLYPH_MID,
            glyph_bot: VIOLET_DARK_GLYPH_BOT,
            glow: 0x7C3AED,
            filled_top: VIOLET_FILLED_TOP,
            filled_bot: VIOLET_FILLED_BOT,
        },
        (IconMode::Light, None) => IconPalette {
            is_dark: false,
            bg_top: 0xFFFFFF,
            bg_bot: 0xF1ECFF,
            border_top: VIOLET_LIGHT_BORDER,
            border_bot: 0x7C3AED,
            glyph_top: VIOLET_LIGHT_GLYPH_TOP,
            glyph_mid: VIOLET_LIGHT_GLYPH_MID,
            glyph_bot: VIOLET_LIGHT_GLYPH_BOT,
            glow: 0xA78BFA,
            filled_top: VIOLET_FILLED_TOP,
            filled_bot: VIOLET_FILLED_BOT,
        },
        (IconMode::Obsidian, Some(accent)) => IconPalette {
            is_dark: true,
            bg_top: theme::mix(0x18171E, accent, 0.06),
            bg_bot: 0x0D0C12,
            border_top: theme::lighten(accent, 0.04),
            border_bot: theme::darken(accent, 0.42),
            glyph_top: theme::lighten(accent, 0.34),
            glyph_mid: accent,
            glyph_bot: theme::darken(accent, 0.28),
            glow: accent,
            filled_top: theme::darken(accent, 0.12),
            filled_bot: theme::darken(accent, 0.44),
        },
        (IconMode::TrueBlack, Some(accent)) => IconPalette {
            is_dark: true,
            bg_top: theme::mix(0x060508, accent, 0.04),
            bg_bot: 0x000000,
            border_top: theme::lighten(accent, 0.02),
            border_bot: theme::darken(accent, 0.46),
            glyph_top: theme::lighten(accent, 0.34),
            glyph_mid: accent,
            glyph_bot: theme::darken(accent, 0.28),
            glow: accent,
            filled_top: theme::darken(accent, 0.12),
            filled_bot: theme::darken(accent, 0.44),
        },
        (IconMode::Light, Some(accent)) => IconPalette {
            is_dark: false,
            bg_top: 0xFFFFFF,
            bg_bot: theme::mix(0xFFFFFF, accent, 0.09),
            border_top: theme::lighten(accent, 0.22),
            border_bot: theme::darken(accent, 0.15),
            glyph_top: theme::darken(accent, 0.08),
            glyph_mid: theme::darken(accent, 0.22),
            glyph_bot: theme::darken(accent, 0.48),
            glow: theme::lighten(accent, 0.18),
            filled_top: theme::darken(accent, 0.12),
            filled_bot: theme::darken(accent, 0.44),
        },
        (IconMode::Auto, _) => unreachable!(),
    }
}

fn decode_mask(bytes: &[u8]) -> MaskData {
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let luma = img.into_luma8();
            let (w, h) = luma.dimensions();
            (w, h, luma.into_raw())
        }
        Err(e) => {
            tracing::error!(target: "app_icon", "failed to decode embedded kanji mask: {e}");
            (1, 1, vec![0])
        }
    }
}

fn gen_brush_mask() -> &'static MaskData {
    GEN_BRUSH_MASK.get_or_init(|| decode_mask(GEN_BRUSH_PNG))
}

fn glyph_mask_for(index: usize, style: IconStyle, allow_brush: bool) -> &'static MaskData {
    let idx = index.min(GLYPHS.len() - 1);
    // Avoid dry-brush splatter speckles when `allow_brush` is false (sidebar, taskbar, small sizes).
    if idx == 0 && (style == IconStyle::Brush || (style == IconStyle::GlyphOnly && allow_brush)) {
        return gen_brush_mask();
    }
    let all = GLYPH_MASKS.get_or_init(|| GLYPHS.iter().map(|g| decode_mask(g.png)).collect());
    &all[idx]
}

fn sample_mask(mask: &MaskData, u: f32, v: f32) -> f32 {
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return 0.0;
    }
    let (mw, mh, data) = mask;
    let x = u * (*mw as f32 - 1.0);
    let y = v * (*mh as f32 - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(*mw - 1);
    let y1 = (y0 + 1).min(*mh - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |cx: u32, cy: u32| data[(cy * *mw + cx) as usize] as f32 / 255.0;
    let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
    let bot = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
    top * (1.0 - fy) + bot * fy
}

fn rasterize_mask(mask: &MaskData, size: usize, scale: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; size * size];
    let s = size as f32;
    for y in 0..size {
        let vy = (y as f32 + 0.5) / s;
        let mv = (vy - 0.5) / scale + 0.5;
        for x in 0..size {
            let vx = (x as f32 + 0.5) / s;
            let mu = (vx - 0.5) / scale + 0.5;
            out[y * size + x] = sample_mask(mask, mu, mv);
        }
    }
    out
}

/// Fast separable box blur (2 passes ≈ Gaussian) for crisp neon/brush halos.
fn blur_field(src: &[f32], size: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || size == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0.0f32; size * size];
    let mut dst = src.to_vec();
    let r = radius as isize;
    let div = (2 * radius + 1) as f32;
    for _ in 0..2 {
        for y in 0..size {
            let row = y * size;
            let mut sum = 0.0f32;
            for k in -r..=r {
                let x = k.clamp(0, size as isize - 1) as usize;
                sum += dst[row + x];
            }
            for x in 0..size {
                tmp[row + x] = sum / div;
                let left = (x as isize - r).clamp(0, size as isize - 1) as usize;
                let right = (x as isize + r + 1).clamp(0, size as isize - 1) as usize;
                sum += dst[row + right] - dst[row + left];
            }
        }
        for x in 0..size {
            let mut sum = 0.0f32;
            for k in -r..=r {
                let y = k.clamp(0, size as isize - 1) as usize;
                sum += tmp[y * size + x];
            }
            for y in 0..size {
                dst[y * size + x] = sum / div;
                let top = (y as isize - r).clamp(0, size as isize - 1) as usize;
                let bot = (y as isize + r + 1).clamp(0, size as isize - 1) as usize;
                sum += tmp[bot * size + x] - tmp[top * size + x];
            }
        }
    }
    dst
}

/// Sliding-window 1D extremum (`O(len)` independent of `radius`) using a monotonic deque.
fn slide_1d(src: &[f32], stride: usize, len: usize, radius: usize, is_max: bool, dst: &mut [f32], dq: &mut VecDeque<usize>) {
    dq.clear();
    let take = |a: f32, b: f32| if is_max { a >= b } else { a <= b };
    let mut push_idx = 0usize;
    for i in 0..len {
        let win_end = (i + radius).min(len - 1);
        while push_idx <= win_end {
            let v = src[push_idx * stride];
            while let Some(&back) = dq.back() {
                if take(v, src[back * stride]) {
                    dq.pop_back();
                } else {
                    break;
                }
            }
            dq.push_back(push_idx);
            push_idx += 1;
        }
        let win_start = i.saturating_sub(radius);
        while let Some(&front) = dq.front() {
            if front < win_start {
                dq.pop_front();
            } else {
                break;
            }
        }
        dst[i * stride] = dq.front().map_or(src[i * stride], |&best| src[best * stride]);
    }
}

fn morph_separable(src: &[f32], size: usize, radius: usize, is_max: bool) -> Vec<f32> {
    let mut horiz = vec![0.0f32; size * size];
    let mut out = vec![0.0f32; size * size];
    let mut dq = VecDeque::with_capacity(radius * 2 + 2);
    for y in 0..size {
        let row = y * size;
        slide_1d(&src[row..row + size], 1, size, radius, is_max, &mut horiz[row..row + size], &mut dq);
    }
    for x in 0..size {
        slide_1d(&horiz[x..], size, size, radius, is_max, &mut out[x..], &mut dq);
    }
    out
}

/// Computes hollow outline (`dilate - erode`) for `Neon` and knockout rim for `Panel` in O(size²).
fn outline_field(src: &[f32], size: usize, radius: i32) -> (Vec<f32>, Vec<f32>) {
    let r = radius.max(1) as usize;
    if size == 0 {
        return (vec![], vec![]);
    }
    let dilated = morph_separable(src, size, r, true);
    let eroded = morph_separable(src, size, r, false);
    let edge = dilated.iter().zip(eroded.iter()).map(|(d, e)| (d - e).clamp(0.0, 1.0)).collect();
    (edge, dilated)
}

fn rgb_f(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 0xFF) as f32,
        ((color >> 8) & 0xFF) as f32,
        (color & 0xFF) as f32,
    ]
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn tri_grad(top: [f32; 3], mid: [f32; 3], bot: [f32; 3], t: f32) -> [f32; 3] {
    if t < 0.45 {
        lerp3(top, mid, t / 0.45)
    } else {
        lerp3(mid, bot, (t - 0.45) / 0.55)
    }
}

fn sdf_rounded_box(px: f32, py: f32, hw: f32, hh: f32, radius: f32) -> f32 {
    let qx = px.abs() - (hw - radius);
    let qy = py.abs() - (hh - radius);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - radius
}

/// Renders an anti-aliased BGRA image (native byte order for both GPUI `RenderImage` and Win32 `HICON`).
pub fn render_bgra(
    size: u32,
    mode: IconMode,
    style: IconStyle,
    glyph_index: usize,
    accent_override: Option<u32>,
) -> Vec<u8> {
    render_bgra_ex(size, mode, style, glyph_index, accent_override, size > 48)
}

fn render_bgra_ex(
    size: u32,
    mode: IconMode,
    style: IconStyle,
    glyph_index: usize,
    accent_override: Option<u32>,
    allow_brush: bool,
) -> Vec<u8> {
    let size = size.max(8);
    let sz = size as usize;
    let s = size as f32;
    let half = s * 0.5;
    let pal = palette(mode, accent_override);

    let (bg_t, bg_b) = if style == IconStyle::Filled {
        (rgb_f(pal.filled_top), rgb_f(pal.filled_bot))
    } else {
        (rgb_f(pal.bg_top), rgb_f(pal.bg_bot))
    };
    let (gl_t, gl_m, gl_b) = if style == IconStyle::Filled {
        (rgb_f(0xFFFFFF), rgb_f(0xF8F5FF), rgb_f(0xEDE9FE))
    } else {
        (rgb_f(pal.glyph_top), rgb_f(pal.glyph_mid), rgb_f(pal.glyph_bot))
    };
    let bdr_t = rgb_f(pal.border_top);
    let bdr_b = rgb_f(pal.border_bot);
    let glow_c = rgb_f(pal.glow);

    // Masks are tightly normalized at 96% fill, so these scales reflect true optical ink fill.
    let is_gen_brush = glyph_index == 0 && (style == IconStyle::Brush || (style == IconStyle::GlyphOnly && allow_brush));
    let glyph_scale = match style {
        IconStyle::GlyphOnly => 0.98,
        IconStyle::Brush => {
            if size <= 48 {
                if is_gen_brush { 0.88 } else { 0.84 }
            } else if is_gen_brush {
                0.82
            } else {
                0.76
            }
        }
        IconStyle::Borderless | IconStyle::Filled | IconStyle::Peel => {
            if size <= 48 { 0.86 } else { 0.74 }
        }
        IconStyle::Bordered | IconStyle::Neon | IconStyle::Glass | IconStyle::Panel => {
            if size <= 48 { 0.78 } else { 0.68 }
        }
        IconStyle::Eclipse | IconStyle::Hanko | IconStyle::Cyber => {
            if size <= 48 { 0.68 } else { 0.58 }
        }
    };

    let mask = glyph_mask_for(glyph_index, style, allow_brush);
    let glyph_buf = rasterize_mask(mask, sz, glyph_scale);

    // Precompute glow / outline fields only for styles that need them.
    let blur_r = (s * 0.042).round().max(1.0) as usize;
    let glow_buf = match style {
        IconStyle::Brush | IconStyle::Eclipse | IconStyle::Neon => Some(blur_field(&glyph_buf, sz, blur_r)),
        _ => None,
    };
    let (edge_buf, dilate_buf) = match style {
        IconStyle::Neon => {
            let r = (s * 0.017).round().max(1.0) as i32;
            let (e, _) = outline_field(&glyph_buf, sz, r);
            (Some(e), None)
        }
        IconStyle::Panel => {
            let r = (s * 0.020).round().max(1.0) as i32;
            let (_, d) = outline_field(&glyph_buf, sz, r);
            (None, Some(d))
        }
        _ => (None, None),
    };
    let neon_glow = edge_buf.as_ref().map(|e| blur_field(e, sz, (s * 0.032).round().max(1.0) as usize));

    let radius = 200.0 / 1024.0 * s;
    let rim_w = match style {
        IconStyle::Bordered => (28.0 / 1024.0 * s).max(1.5),
        IconStyle::Brush | IconStyle::Panel | IconStyle::Eclipse | IconStyle::Glass | IconStyle::Hanko | IconStyle::Neon | IconStyle::Cyber => (18.0 / 1024.0 * s).max(1.1),
        _ => 0.0,
    };
    // Match the reference sheets: neutral dark graphite/silver outer squircle bevel on every design,
    // keeping colored/accent outer borders solely on `Signature Rim` (`Bordered`).
    let (rim_t, rim_b) = if style == IconStyle::Bordered {
        (bdr_t, bdr_b)
    } else if pal.is_dark {
        (rgb_f(0x4C4C56), rgb_f(0x232329))
    } else {
        (rgb_f(0xCECED8), rgb_f(0xB4B4C0))
    };

    let mut out = vec![0u8; sz * sz * 4];
    for y in 0..sz {
        let vy = (y as f32 + 0.5) / s;
        let dy = (y as f32 + 0.5) - half;
        let bg_c = lerp3(bg_t, bg_b, vy);
        let gl_c = tri_grad(gl_t, gl_m, gl_b, vy);
        let bdr_c = lerp3(bdr_t, bdr_b, vy);
        let rim_c = lerp3(rim_t, rim_b, vy);
        let row = y * sz;
        for x in 0..sz {
            let vx = (x as f32 + 0.5) / s;
            let dx = (x as f32 + 0.5) - half;
            let g_a = glyph_buf[row + x];

            let (rgb, alpha) = if style == IconStyle::GlyphOnly {
                if g_a <= 0.001 {
                    continue;
                }
                (gl_c, g_a)
            } else {
                let dist = sdf_rounded_box(dx, dy, half - 0.25, half - 0.25, radius);
                let shape_a = (0.5 - dist).clamp(0.0, 1.0);
                if shape_a <= 0.001 {
                    continue;
                }
                let mut c = bg_c;

                match style {
                    IconStyle::Brush => {
                        if let Some(gl) = &glow_buf {
                            c = lerp3(c, glow_c, gl[row + x] * if pal.is_dark { 0.44 } else { 0.24 });
                        }
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                    }
                    IconStyle::Borderless | IconStyle::Bordered | IconStyle::Filled => {
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                    }
                    IconStyle::Neon => {
                        // Subtle dark interior tint + crisp luminous outline + outer neon bloom.
                        c = lerp3(c, glow_c, g_a * if pal.is_dark { 0.14 } else { 0.08 });
                        if let Some(ng) = &neon_glow {
                            c = lerp3(c, glow_c, (ng[row + x] * if pal.is_dark { 0.92 } else { 0.45 }).clamp(0.0, 1.0));
                        }
                        if let Some(edge) = &edge_buf {
                            let core = lerp3(gl_c, rgb_f(0xFFFFFF), if pal.is_dark { 0.42 } else { 0.0 });
                            c = lerp3(c, core, edge[row + x]);
                        }
                    }
                    IconStyle::Panel => {
                        // Comic panel diagonal slash gutters behind a bold framed breakout glyph.
                        let line1 = (vy - (0.34 - 0.12 * vx)).abs();
                        let line2 = (vy - (0.68 + 0.14 * vx)).abs();
                        let line3 = (vx - (0.52 + 0.16 * (vy - 0.5))).abs();
                        let gut = (0.018f32 - line1.min(line2).min(line3)).max(0.0) / 0.018;
                        let panel_fill = if pal.is_dark { rgb_f(pal.glow) } else { rgb_f(pal.border_top) };
                        c = lerp3(c, panel_fill, 0.20 * (1.0 - gut));
                        if gut > 0.0 {
                            let seam = if pal.is_dark { rgb_f(0x09080C) } else { rgb_f(0xFFFFFF) };
                            c = lerp3(c, seam, gut * 0.92);
                        }
                        // Inner rounded comic border.
                        let idist = sdf_rounded_box(dx, dy, half * 0.80, half * 0.80, radius * 0.55);
                        let iw = (14.0 / 1024.0 * s).max(1.2);
                        let frame_a = ((iw * 0.5) - idist.abs()).clamp(0.0, 1.0);
                        c = lerp3(c, gl_c, frame_a * 0.72);
                        // Bold dark knockout behind the kanji so it pops over gutters.
                        if let Some(dil) = &dilate_buf {
                            let ko = if pal.is_dark { rgb_f(0x0C0A12) } else { rgb_f(0xFFFFFF) };
                            c = lerp3(c, ko, dil[row + x] * 0.92);
                        }
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                    }
                    IconStyle::Eclipse => {
                        let r_dist = (dx * dx + dy * dy).sqrt();
                        let ring_r = s * 0.365;
                        let ring_w = (30.0 / 1024.0 * s).max(1.6);
                        let ring_a = ((ring_w * 0.5 + 0.5) - (r_dist - ring_r).abs()).clamp(0.0, 1.0);
                        let aura = (1.0 - ((r_dist - ring_r).abs() / (s * 0.08))).clamp(0.0, 1.0);
                        c = lerp3(c, glow_c, aura * aura * if pal.is_dark { 0.48 } else { 0.22 });
                        c = lerp3(c, gl_c, ring_a);
                        if let Some(gl) = &glow_buf {
                            c = lerp3(c, glow_c, gl[row + x] * 0.28);
                        }
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                    }
                    IconStyle::Glass => {
                        let glass_tint = if pal.is_dark { rgb_f(0xDDD6FE) } else { rgb_f(pal.glow) };
                        for (ox, oy, hw, hh) in [(-0.10, -0.09, 0.24, 0.22), (0.11, 0.10, 0.25, 0.23)] {
                            let pd = sdf_rounded_box(dx - ox * s, dy - oy * s, hw * s, hh * s, s * 0.08);
                            let pa = (0.5 - pd).clamp(0.0, 1.0);
                            c = lerp3(c, glass_tint, pa * if pal.is_dark { 0.20 } else { 0.18 });
                            let edge_a = (1.0 - pd.abs() / (s * 0.013).max(1.0)).clamp(0.0, 1.0);
                            let spec = if pal.is_dark { 0.58 } else { 0.45 };
                            c = lerp3(c, lerp3(glass_tint, rgb_f(0xFFFFFF), spec), edge_a * 0.52);
                        }
                        if g_a > 0.001 {
                            let bright = lerp3(gl_c, rgb_f(0xFFFFFF), if pal.is_dark { 0.25 } else { 0.0 });
                            c = lerp3(c, bright, g_a);
                        }
                    }
                    IconStyle::Hanko => {
                        // Carved square seal frame with subtle distressed grain.
                        let sd = sdf_rounded_box(dx, dy, half * 0.72, half * 0.72, s * 0.075);
                        let sw = (34.0 / 1024.0 * s).max(1.8);
                        let seal_a = ((sw * 0.5 + 0.5) - sd.abs()).clamp(0.0, 1.0);
                        let grain = (((x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) & 0xFF) as f32) / 255.0;
                        let weathered = if grain > 0.86 { 0.72 } else { 1.0 };
                        let inner_fill = (0.5 - sd).clamp(0.0, 1.0);
                        c = lerp3(c, glow_c, inner_fill * if pal.is_dark { 0.18 } else { 0.14 });
                        c = lerp3(c, gl_c, seal_a * weathered);
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a * (0.94 + 0.06 * grain));
                        }
                    }
                    IconStyle::Cyber => {
                        // Subtle HUD scanlines + inner chamfered frame + corner bracket ticks.
                        if (y % 4) == 0 && pal.is_dark {
                            c = lerp3(c, rgb_f(0x000000), 0.18);
                        }
                        let id = sdf_rounded_box(dx, dy, half * 0.76, half * 0.76, s * 0.09);
                        let fw = (12.0 / 1024.0 * s).max(1.0);
                        let frame = ((fw * 0.5 + 0.5) - id.abs()).clamp(0.0, 1.0);
                        let corner = (vx < 0.28 || vx > 0.72) && (vy < 0.28 || vy > 0.72);
                        c = lerp3(c, bdr_c, frame * if corner { 0.95 } else { 0.35 });
                        // Small diagonal circuit tick bars.
                        let tick = (vy - 0.12).abs() < 0.012 && vx > 0.38 && vx < 0.62
                            || (vy - 0.88).abs() < 0.012 && vx > 0.38 && vx < 0.62;
                        if tick {
                            c = lerp3(c, gl_c, 0.75);
                        }
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                    }
                    IconStyle::Peel => {
                        // Top-right corner curled page peel reveal.
                        let fold = vx + (1.0 - vy);
                        if fold > 1.56 {
                            // Exposed deep violet underside corner with gentle crease shading.
                            let under = tri_grad(rgb_f(pal.glow), rgb_f(pal.filled_top), rgb_f(pal.filled_bot), vx);
                            let depth = ((fold - 1.56) / 0.18).clamp(0.0, 1.0);
                            c = lerp3(under, rgb_f(0x140E26), depth * 0.30);
                        } else if fold > 1.49 {
                            // Soft cast shadow beside fold crease.
                            let sh = ((fold - 1.49) / 0.07).clamp(0.0, 1.0);
                            c = lerp3(c, rgb_f(0x000000), sh * 0.50);
                        }
                        if g_a > 0.001 {
                            c = lerp3(c, gl_c, g_a);
                        }
                        // Specular highlight lip along the peel fold.
                        let crease = (fold - 1.56).abs();
                        if crease < 0.014 {
                            let lip = if pal.is_dark { rgb_f(0xEDE9FE) } else { rgb_f(0xFFFFFF) };
                            c = lerp3(c, lip, (1.0 - crease / 0.014) * 0.88);
                        }
                    }
                    IconStyle::GlyphOnly => unreachable!(),
                }

                // Crisp outer squircle rim bevel (neutral graphite unless `Bordered`).
                if rim_w > 0.0 {
                    let bdr_a = (dist + rim_w + 0.5).clamp(0.0, 1.0);
                    c = lerp3(c, rim_c, bdr_a);
                }
                (c, shape_a)
            };

            let idx = (row + x) * 4;
            out[idx] = rgb[2].round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = rgb[1].round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = rgb[0].round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Returns a cached GPUI `RenderImage` (straight BGRA) for any `(size, mode, style, glyph_index, accent)` combo.
pub fn preview_image(
    size: u32,
    mode: IconMode,
    style: IconStyle,
    glyph_index: usize,
    accent_override: Option<u32>,
) -> Arc<RenderImage> {
    preview_image_ex(size, mode, style, glyph_index, accent_override, size > 48)
}

pub(crate) fn preview_image_ex(
    size: u32,
    mode: IconMode,
    style: IconStyle,
    glyph_index: usize,
    accent_override: Option<u32>,
    allow_brush: bool,
) -> Arc<RenderImage> {
    let eff = match mode {
        IconMode::Auto => {
            if theme::is_light() {
                IconMode::Light
            } else {
                IconMode::Obsidian
            }
        }
        other => other,
    };
    let g = glyph_index.min(GLYPHS.len() - 1);
    let eff_brush = allow_brush && g == 0 && style == IconStyle::GlyphOnly;
    let key = (size, eff.as_u8() | if eff_brush { 0x80 } else { 0 }, style, g, accent_override);
    if let Some(img) = IMG_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return img;
    }
    let bytes = render_bgra_ex(size, eff, style, g, accent_override, allow_brush);
    let Some(buf) = image::RgbaImage::from_raw(size.max(8), size.max(8), bytes) else {
        let fallback = image::RgbaImage::new(8, 8);
        return Arc::new(RenderImage::new(vec![image::Frame::new(fallback)]));
    };
    let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    let evicted = IMG_CACHE.lock().unwrap_or_else(|e| e.into_inner()).insert(key, img.clone(), IMG_CACHE_CAP);
    if !evicted.is_empty() {
        PENDING_DROPS.lock().unwrap_or_else(|e| e.into_inner()).extend(evicted);
    }
    img
}

/// Premultiplies straight BGRA pixels in place for Win32 32-bpp `HICON` alpha blending.
fn premultiply_bgra(pixels: &mut [u8]) {
    let (chunks, _) = pixels.as_chunks_mut::<4>();
    for px in chunks {
        let a = px[3] as u32;
        if a == 255 {
            continue;
        }
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            continue;
        }
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
}

/// Returns the cached GPUI `RenderImage` for the currently active app icon setting.
pub fn active_image(size: u32) -> Arc<RenderImage> {
    preview_image(
        size,
        resolved_mode(),
        active_style(),
        active_glyph_index(),
        active_accent_override(),
    )
}

/// Borderless glyph image for the sidebar header: always uses the smooth clean mask
/// regardless of physical DPI scale so HiDPI/zoomed sidebars never show splatter speckles.
pub fn sidebar_image(size: u32) -> Arc<RenderImage> {
    let mode = if theme::is_light() { IconMode::Light } else { IconMode::Obsidian };
    preview_image_ex(size, mode, IconStyle::GlyphOnly, active_glyph_index(), active_accent_override(), false)
}

#[cfg(windows)]
struct IconReq {
    raw_hwnd: isize,
    mode: IconMode,
    style: IconStyle,
    glyph: usize,
    accent: Option<u32>,
    stealth: bool,
}

#[cfg(windows)]
fn icon_worker_tx() -> Option<&'static std::sync::mpsc::Sender<IconReq>> {
    static TX: OnceLock<Option<std::sync::mpsc::Sender<IconReq>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<IconReq>();
        std::thread::Builder::new()
            .name("app-icon".into())
            .spawn(move || {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
                use windows::Win32::UI::WindowsAndMessaging::{
                    DestroyIcon, HICON, ICON_BIG, ICON_SMALL, IsWindow, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
                };
                // Serialized single worker eliminates cross-thread DestroyIcon races and skips rapid intermediate clicks.
                let mut live: HashMap<isize, (isize, isize)> = HashMap::new();
                while let Ok(mut req) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        if newer.raw_hwnd == req.raw_hwnd {
                            req = newer;
                        } else {
                            apply_icon_serial(&mut live, newer);
                        }
                    }
                    apply_icon_serial(&mut live, req);
                    live.retain(|&h, (ob, os)| unsafe {
                        if IsWindow(Some(HWND(h as *mut _))).as_bool() {
                            true
                        } else {
                            if *ob != 0 {
                                let _ = DestroyIcon(HICON(*ob as *mut _));
                            }
                            if *os != 0 {
                                let _ = DestroyIcon(HICON(*os as *mut _));
                            }
                            false
                        }
                    });
                }
                fn apply_icon_serial(live: &mut HashMap<isize, (isize, isize)>, req: IconReq) {
                    unsafe {
                        let hwnd = HWND(req.raw_hwnd as *mut _);
                        if !IsWindow(Some(hwnd)).as_bool() {
                            return;
                        }
                        let dpi = GetDpiForWindow(hwnd).max(96);
                        let big_px = (GetSystemMetricsForDpi(SM_CXICON, dpi).max(32) as u32).clamp(32, 256);
                        let small_px = (GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as u32).clamp(16, 64);
                        let big = if req.stealth {
                            make_neutral_hicon(big_px)
                        } else {
                            make_hicon(big_px, req.mode, req.style, req.glyph, req.accent)
                        };
                        let small = if req.stealth {
                            make_neutral_hicon(small_px)
                        } else {
                            make_hicon(small_px, req.mode, req.style, req.glyph, req.accent)
                        };
                        if !IsWindow(Some(hwnd)).as_bool() {
                            if let Some(h) = big { let _ = DestroyIcon(h); }
                            if let Some(h) = small { let _ = DestroyIcon(h); }
                            return;
                        }
                        if let Some(h) = big {
                            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(h.0 as isize)));
                        }
                        if let Some(h) = small {
                            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(h.0 as isize)));
                        }
                        let entry = live.entry(req.raw_hwnd).or_insert((0, 0));
                        if let Some(h) = big {
                            let old = std::mem::replace(&mut entry.0, h.0 as isize);
                            if old != 0 { let _ = DestroyIcon(HICON(old as *mut _)); }
                        }
                        if let Some(h) = small {
                            let old = std::mem::replace(&mut entry.1, h.0 as isize);
                            if old != 0 { let _ = DestroyIcon(HICON(old as *mut _)); }
                        }
                    }
                }
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

/// Updates the live Win32 window titlebar, Alt+Tab, and taskbar button icon (`WM_SETICON`) off the UI thread.
pub fn apply_to_window(window: &gpui::Window) {
    #[cfg(windows)]
    {
        let Some(raw_hwnd) = crate::security::window_hwnd(window) else { return };
        if let Some(tx) = icon_worker_tx() {
            let _ = tx.send(IconReq {
                raw_hwnd,
                mode: resolved_mode(),
                style: active_style(),
                glyph: active_glyph_index(),
                accent: active_accent_override(),
                stealth: false,
            });
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// Replaces the live taskbar/Alt+Tab/titlebar icon with a neutral unbranded padlock icon during Stealth App Lock.
pub fn apply_neutral_to_window(window: &gpui::Window) {
    #[cfg(windows)]
    {
        let Some(raw_hwnd) = crate::security::window_hwnd(window) else { return };
        if let Some(tx) = icon_worker_tx() {
            let _ = tx.send(IconReq {
                raw_hwnd,
                mode: IconMode::Obsidian,
                style: IconStyle::GlyphOnly,
                glyph: 0,
                accent: None,
                stealth: true,
            });
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
fn render_neutral_bgra(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let pad = s * 0.1;
    let r = s * 0.22;
    let half = s * 0.5;
    let box_half = half - pad;
    let body_top = s * 0.46;
    let body_bot = s * 0.78;
    let body_l = s * 0.28;
    let body_r = s * 0.72;
    let body_rad = s * 0.06;
    let shackle_cy = s * 0.44;
    let shackle_ro = s * 0.155;
    let shackle_ri = s * 0.095;
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let qx = (fx - half).abs() - (box_half - r);
            let qy = (fy - half).abs() - (box_half - r);
            let outside = (qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.)) - r;
            let bg_a = (0.5 - outside).clamp(0., 1.);
            if bg_a <= 0. {
                continue;
            }
            let b_qx = (fx - half).abs() - ((body_r - body_l) * 0.5 - body_rad);
            let b_qy = (fy - (body_top + body_bot) * 0.5).abs() - ((body_bot - body_top) * 0.5 - body_rad);
            let body_d = (b_qx.max(0.).hypot(b_qy.max(0.)) + b_qx.max(b_qy).min(0.)) - body_rad;
            let in_body = (0.5 - body_d).clamp(0., 1.);
            let in_shackle = if fy <= body_top + s * 0.04 {
                let d = (fx - half).hypot(fy - shackle_cy);
                let ring = (d - shackle_ri).min(shackle_ro - d);
                (ring + 0.5).clamp(0., 1.)
            } else {
                0.
            };
            let fg = in_body.max(in_shackle);
            // Neutral slate square with muted light-gray padlock glyph (no brand kanji or accent).
            let (br, bg, bb) = (44.0f32, 46.0f32, 51.0f32);
            let (fr, f_g, fb) = (176.0f32, 180.0f32, 188.0f32);
            let cr = br + (fr - br) * fg;
            let cg = bg + (f_g - bg) * fg;
            let cb = bb + (fb - bb) * fg;
            let i = ((y * size + x) * 4) as usize;
            px[i] = cb.round() as u8;
            px[i + 1] = cg.round() as u8;
            px[i + 2] = cr.round() as u8;
            px[i + 3] = (bg_a * 255.).round() as u8;
        }
    }
    px
}

#[cfg(windows)]
fn make_neutral_hicon(size: u32) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    let pixels = render_neutral_bgra(size);
    hicon_from_bgra(size, pixels)
}

#[cfg(windows)]
fn make_hicon(
    size: u32,
    mode: IconMode,
    style: IconStyle,
    glyph: usize,
    accent: Option<u32>,
) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    let pixels = render_bgra(size, mode, style, glyph, accent);
    hicon_from_bgra(size, pixels)
}

#[cfg(windows)]
fn hicon_from_bgra(
    size: u32,
    mut pixels: Vec<u8>,
) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

    premultiply_bgra(&mut pixels);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(hbm_color.into());
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
        let mask_stride = (size.div_ceil(16) * 2) as usize;
        let zeros = vec![0u8; mask_stride * size as usize];
        let hbm_mask = CreateBitmap(size as i32, size as i32, 1, 1, Some(zeros.as_ptr() as *const _));
        if hbm_mask.0.is_null() {
            let _ = DeleteObject(hbm_color.into());
            return None;
        }
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon: Result<HICON, _> = CreateIconIndirect(&info);
        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteObject(hbm_mask.into());
        hicon.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_twelve_styles_and_24_glyphs_decode_and_render() {
        assert_eq!(GLYPHS.len(), 24);
        assert_eq!(GLYPHS[0].kanji, "玄");
        for style in IconStyle::ALL {
            let buf = render_bgra(64, IconMode::Obsidian, *style, 0, None);
            assert_eq!(buf.len(), 64 * 64 * 4);
            assert_eq!(buf[3], 0, "corner alpha should be 0 for {:?}", style);
            assert!(buf.as_chunks::<4>().0.iter().any(|p| p[3] > 200), "style {:?} drew nothing", style);
        }
        for (i, glyph) in GLYPHS.iter().enumerate() {
            let buf = render_bgra(32, IconMode::Obsidian, IconStyle::Borderless, i, None);
            assert!(buf.as_chunks::<4>().0.iter().any(|p| p[3] == 255 && p[0] > 100), "glyph {} ({}) drew no ink", i, glyph.kanji);
        }
    }

    #[test]
    fn prefs_round_trip_and_legacy_values_fall_back_safely() {
        assert_eq!(IconStyle::from_pref(""), IconStyle::GlyphOnly);
        assert_eq!(IconStyle::from_pref("round"), IconStyle::Brush);
        assert_eq!(IconStyle::from_pref("glyph_flat"), IconStyle::GlyphOnly);
        assert_eq!(IconStyle::from_pref("brush"), IconStyle::Brush);
        assert_eq!(IconMode::from_pref("amoled"), IconMode::TrueBlack);
        assert_eq!(glyph_index_from_pref("yomi"), 21);
        assert_eq!(glyph_index_from_pref("黒"), 1);
        assert_eq!(glyph_index_from_pref("missing"), 0);

        configure("amoled", "neon", "sumi", false);
        assert_eq!(active_mode(), IconMode::TrueBlack);
        assert_eq!(active_style(), IconStyle::Neon);
        assert_eq!(active_glyph().kanji, "墨");
        assert!(!uses_fixed_accent());
        configure("", "", "", true);
        assert_eq!(active_style(), IconStyle::GlyphOnly);
    }

    #[test]
    fn icon_style_indices_match_all_order() {
        for (i, &style) in IconStyle::ALL.iter().enumerate() {
            assert_eq!(style.as_u8() as usize, i, "IconStyle::ALL[{i}] ({style:?}) index mismatch");
            assert_eq!(IconStyle::from_u8(i as u8), style);
        }
    }

    #[test]
    fn premultiply_bgra_zeros_transparent_and_scales_edges() {
        let mut px = vec![200u8, 100, 50, 0, 200, 100, 50, 128, 200, 100, 50, 255];
        premultiply_bgra(&mut px);
        assert_eq!(&px[0..4], &[0, 0, 0, 0]);
        assert_eq!(&px[4..8], &[100, 50, 25, 128]);
        assert_eq!(&px[8..12], &[200, 100, 50, 255]);
    }

    #[test]
    fn lru_evicts_oldest_without_clearing_map() {
        let mut lru = IconLru::new();
        let mk = || Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]));
        let k1 = (16, 1, IconStyle::GlyphOnly, 0, None);
        let k2 = (16, 1, IconStyle::GlyphOnly, 1, None);
        let k3 = (16, 1, IconStyle::GlyphOnly, 2, None);
        assert!(lru.insert(k1, mk(), 2).is_empty());
        assert!(lru.insert(k2, mk(), 2).is_empty());
        assert!(lru.get(&k1).is_some()); // touch k1 so k2 becomes oldest
        let evicted = lru.insert(k3, mk(), 2);
        assert_eq!(evicted.len(), 1);
        assert!(lru.map.contains_key(&k1));
        assert!(!lru.map.contains_key(&k2));
        assert!(lru.map.contains_key(&k3));
    }

    #[test]
    #[ignore]
    fn dump_logo_studio_sheet() {
        let out_path = std::env::var("KUROYOMI_SHEET_OUT").unwrap();
        let tile = 160u32;
        let pad = 20u32;
        let cols = 6u32;
        let rows = 5u32; // 2 rows Obsidian 12 styles + 1 row Light 6 styles + 2 rows mixed kanji/modes
        let w = cols * (tile + pad) + pad;
        let h = rows * (tile + pad) + pad;
        let mut canvas = image::RgbaImage::from_pixel(w, h, image::Rgba([16, 15, 22, 255]));
        let blit = |canvas: &mut image::RgbaImage, ox: u32, oy: u32, bgra: &[u8], sz: u32, light_bg: bool| {
            if light_bg {
                for y in 0..sz {
                    for x in 0..sz {
                        canvas.put_pixel(ox + x, oy + y, image::Rgba([243, 240, 250, 255]));
                    }
                }
            }
            for y in 0..sz {
                for x in 0..sz {
                    let i = ((y * sz + x) * 4) as usize;
                    let (b, g, r, a) = (bgra[i], bgra[i + 1], bgra[i + 2], bgra[i + 3]);
                    if a == 0 {
                        continue;
                    }
                    let af = a as f32 / 255.0;
                    let dst = canvas.get_pixel_mut(ox + x, oy + y);
                    dst[0] = (dst[0] as f32 * (1.0 - af) + r as f32 * af).round() as u8;
                    dst[1] = (dst[1] as f32 * (1.0 - af) + g as f32 * af).round() as u8;
                    dst[2] = (dst[2] as f32 * (1.0 - af) + b as f32 * af).round() as u8;
                    dst[3] = 255;
                }
            }
        };

        // Rows 0..1: All 12 styles on Obsidian with 玄
        for (i, &st) in IconStyle::ALL.iter().enumerate() {
            let col = (i as u32) % cols;
            let row = (i as u32) / cols;
            let bgra = render_bgra(tile, IconMode::Obsidian, st, 0, None);
            blit(&mut canvas, pad + col * (tile + pad), pad + row * (tile + pad), &bgra, tile, false);
        }
        // Row 2: 6 styles on Crisp Pearl light mode (Brush, Neon, Panel, Eclipse, Peel, Glass)
        for (i, &st) in [IconStyle::Brush, IconStyle::Neon, IconStyle::Panel, IconStyle::Eclipse, IconStyle::Peel, IconStyle::Glass].iter().enumerate() {
            let bgra = render_bgra(tile, IconMode::Light, st, 0, None);
            blit(&mut canvas, pad + (i as u32) * (tile + pad), pad + 2 * (tile + pad), &bgra, tile, true);
        }
        // Rows 3..4: 12 varied kanji across varied styles (matching user's concept sheet!)
        let showcase: &[(usize, IconStyle, IconMode)] = &[
            (1, IconStyle::Borderless, IconMode::Obsidian), // 黒
            (2, IconStyle::Neon, IconMode::TrueBlack),      // 墨
            (3, IconStyle::Brush, IconMode::Obsidian),      // 夜
            (4, IconStyle::Eclipse, IconMode::TrueBlack),   // 冥
            (8, IconStyle::Panel, IconMode::Obsidian),      // 画
            (9, IconStyle::Glass, IconMode::Obsidian),      // 巻
            (10, IconStyle::Cyber, IconMode::Obsidian),     // 連
            (11, IconStyle::Hanko, IconMode::Obsidian),     // 枠
            (16, IconStyle::Peel, IconMode::Obsidian),      // 頁
            (19, IconStyle::Filled, IconMode::Obsidian),    // 栞
            (20, IconStyle::Bordered, IconMode::Obsidian),  // 本
            (21, IconStyle::GlyphOnly, IconMode::Obsidian), // 読
        ];
        for (i, &(gi, st, md)) in showcase.iter().enumerate() {
            let col = (i as u32) % cols;
            let row = 3 + (i as u32) / cols;
            let bgra = render_bgra(tile, md, st, gi, None);
            blit(&mut canvas, pad + col * (tile + pad), pad + row * (tile + pad), &bgra, tile, false);
        }
        canvas.save(out_path).unwrap();
    }
}

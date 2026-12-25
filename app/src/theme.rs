//! Runtime colour themes and accents, stored in atomics so helpers can read them without passing App.

use gpui::Rgba;
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_light: bool,
    pub bg: u32,
    pub panel_bg: u32,
    pub surface: u32,
    pub hover: u32,
    pub border: u32,
    pub rule: u32,
    pub line: u32,
    pub text: u32,
    pub body: u32,
    pub muted: u32,
    pub faint: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub wash: u32,
}

impl CustomTheme {
    pub fn from_palette(id: String, name: String, is_light: bool, bg: u32, surface: u32, accent: u32) -> Self {
        let panel_bg = if is_light { darken(bg, 0.04) } else { lighten(bg, 0.03) };
        let hover = if is_light { darken(surface, 0.07) } else { lighten(surface, 0.06) };
        let border = if is_light { darken(bg, 0.1) } else { hover };
        let rule = if is_light { darken(bg, 0.07) } else { mix(bg, surface, 0.65) };
        let line = if is_light { darken(bg, 0.18) } else { lighten(surface, 0.14) };
        let text = if is_light { 0x1F1C18 } else { 0xEDE8E0 };
        let body = if is_light { 0x3D372F } else { 0xC9C2B6 };
        let muted = if is_light { 0x625A4F } else { 0xA09A90 };
        let faint = if is_light { 0x7D7468 } else { 0x7D776E };
        let accent_text = accent_text_for(accent, is_light);
        let wash = mix(surface, accent, if is_light { 0.16 } else { 0.22 });
        CustomTheme { id, name, is_light, bg, panel_bg, surface, hover, border, rule, line, text, body, muted, faint, accent, accent_text, wash }
    }
}

static CUSTOM_THEMES: LazyLock<RwLock<Vec<CustomTheme>>> = LazyLock::new(|| RwLock::new(vec![]));

pub fn set_custom_themes(json: &str) {
    let parsed: Vec<CustomTheme> = if json.trim().is_empty() {
        vec![]
    } else {
        serde_json::from_str(json).unwrap_or_default()
    };
    *CUSTOM_THEMES.write().unwrap_or_else(|e| e.into_inner()) = parsed;
}

pub fn custom_themes() -> Vec<CustomTheme> {
    CUSTOM_THEMES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn parse_hex_color(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

pub fn export_current_json(name: &str) -> String {
    let t = CustomTheme {
        id: format!("custom-{}", name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>()),
        name: name.to_string(),
        is_light: is_light(),
        bg: bg(),
        panel_bg: panel_bg(),
        surface: surface(),
        hover: hover(),
        border: border(),
        rule: rule(),
        line: line(),
        text: text(),
        body: body(),
        muted: muted(),
        faint: faint(),
        accent: accent(),
        accent_text: accent_text(),
        wash: wash(),
    };
    serde_json::to_string_pretty(&t).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub is_light: bool,
    pub bg: u32,
    pub panel_bg: u32,
    pub surface: u32,
    pub hover: u32,
    pub border: u32,
    pub rule: u32,
    pub line: u32,
    pub text: u32,
    pub body: u32,
    pub muted: u32,
    pub faint: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub wash: u32,
}

pub const THEMES: &[Theme] = &[
    Theme {
        id: "kuro",
        name: "Kuro",
        is_light: false,
        bg: 0x0D0C0B,
        panel_bg: 0x11100E,
        surface: 0x1A1816,
        hover: 0x24211D,
        border: 0x24211D,
        rule: 0x1E1B18,
        line: 0x3A352F,
        text: 0xEDE6D8,
        body: 0xC9C1B3,
        muted: 0xA39C90,
        faint: 0x857E73,
        accent: 0x9D54F6,
        accent_text: 0xB983FF,
        wash: 0x24163A,
    },
    Theme {
        id: "yomi",
        name: "Yomi",
        is_light: false,
        bg: 0x0D0C12,
        panel_bg: 0x13111A,
        surface: 0x1A1822,
        hover: 0x242030,
        border: 0x262233,
        rule: 0x1D1A28,
        line: 0x363146,
        text: 0xF1EEFA,
        body: 0xCBC5DC,
        muted: 0x9E96B5,
        faint: 0x7A7291,
        accent: 0x9D54F6,
        accent_text: 0xB983FF,
        wash: 0x24163A,
    },
    Theme {
        id: "amoled",
        name: "AMOLED",
        is_light: false,
        bg: 0x000000,
        panel_bg: 0x080808,
        surface: 0x121212,
        hover: 0x1E1E1E,
        border: 0x1F1F1F,
        rule: 0x191919,
        line: 0x303030,
        text: 0xF5F2EC,
        body: 0xD0CBC2,
        muted: 0xA6A097,
        faint: 0x807A72,
        accent: 0xFF4A2B,
        accent_text: 0xFF6E54,
        wash: 0x29110D,
    },
    Theme {
        id: "paper",
        name: "Paper",
        is_light: true,
        bg: 0xF6F2EA,
        panel_bg: 0xEDE7DC,
        surface: 0xFFFFFF,
        hover: 0xE5DDD0,
        border: 0xDDD4C6,
        rule: 0xE2DACE,
        line: 0xC8BEB0,
        text: 0x1F1C18,
        body: 0x3D372F,
        muted: 0x625A4F,
        faint: 0x7D7468,
        accent: 0xD93B20,
        accent_text: 0xB82E16,
        wash: 0xF7DFD9,
    },
    Theme {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        is_light: false,
        bg: 0x1E1E2E,
        panel_bg: 0x181825,
        surface: 0x252638,
        hover: 0x313244,
        border: 0x313244,
        rule: 0x2A2B3D,
        line: 0x45475A,
        text: 0xCDD6F4,
        body: 0xBAC2DE,
        muted: 0xA6ADC8,
        faint: 0x7F849C,
        accent: 0xCBA6F7,
        accent_text: 0xD7BAFA,
        wash: 0x2E2440,
    },
    Theme {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        is_light: true,
        bg: 0xEFF1F5,
        panel_bg: 0xE6E9EF,
        surface: 0xFFFFFF,
        hover: 0xDCE0E8,
        border: 0xCCD0DA,
        rule: 0xD8DCE5,
        line: 0xBCC0CC,
        text: 0x4C4F69,
        body: 0x5C5F77,
        muted: 0x6C6F85,
        faint: 0x8C8FA1,
        accent: 0x8839EF,
        accent_text: 0x7225D6,
        wash: 0xEAE0FA,
    },
    Theme {
        id: "nord",
        name: "Nord",
        is_light: false,
        bg: 0x2E3440,
        panel_bg: 0x242933,
        surface: 0x343B48,
        hover: 0x3B4252,
        border: 0x3B4252,
        rule: 0x373E4C,
        line: 0x4C566A,
        text: 0xECEFF4,
        body: 0xD8DEE9,
        muted: 0xAEBACD,
        faint: 0x8B98AD,
        accent: 0x88C0D0,
        accent_text: 0x9BD0DF,
        wash: 0x263A44,
    },
    Theme {
        id: "mihon",
        name: "Mihon",
        is_light: false,
        bg: 0x111318,
        panel_bg: 0x161921,
        surface: 0x1E222D,
        hover: 0x282D3B,
        border: 0x282D3B,
        rule: 0x222633,
        line: 0x3A4154,
        text: 0xE4E8F1,
        body: 0xC6CDDB,
        muted: 0x9DA6B8,
        faint: 0x7A8396,
        accent: 0x6CA6FF,
        accent_text: 0x89B8FF,
        wash: 0x19253B,
    },
    Theme {
        id: "green-apple",
        name: "Green Apple",
        is_light: false,
        bg: 0x0F1412,
        panel_bg: 0x131A17,
        surface: 0x1A2420,
        hover: 0x222F2A,
        border: 0x222F2A,
        rule: 0x1D2824,
        line: 0x33453E,
        text: 0xE6F1EC,
        body: 0xC2D4CC,
        muted: 0x98AFA5,
        faint: 0x778E84,
        accent: 0x3CCF8E,
        accent_text: 0x5DDA9E,
        wash: 0x152B21,
    },
    Theme {
        id: "strawberry",
        name: "Strawberry",
        is_light: false,
        bg: 0x160F12,
        panel_bg: 0x1C1317,
        surface: 0x25191E,
        hover: 0x302127,
        border: 0x302127,
        rule: 0x291C22,
        line: 0x45313A,
        text: 0xF5E9ED,
        body: 0xD4C0C8,
        muted: 0xAE97A0,
        faint: 0x8B747E,
        accent: 0xFF6B93,
        accent_text: 0xFF8AAA,
        wash: 0x331823,
    },
    Theme {
        id: "tokyo-night",
        name: "Tokyo Night",
        is_light: false,
        bg: 0x1A1B26,
        panel_bg: 0x16161E,
        surface: 0x24283B,
        hover: 0x2F354D,
        border: 0x2F354D,
        rule: 0x24273A,
        line: 0x414868,
        text: 0xC0CAF5,
        body: 0xA9B1D6,
        muted: 0x8F9BB3,
        faint: 0x6F7A99,
        accent: 0x7AA2F7,
        accent_text: 0x99B8FF,
        wash: 0x232B45,
    },
    Theme {
        id: "cotton-candy",
        name: "Cotton Candy",
        is_light: true,
        bg: 0xFFF5F8,
        panel_bg: 0xFCEBF1,
        surface: 0xFFFFFF,
        hover: 0xF7DFEA,
        border: 0xEED0DF,
        rule: 0xF0DCE5,
        line: 0xDFBDCE,
        text: 0x3B2335,
        body: 0x56394E,
        muted: 0x785B70,
        faint: 0x967A8E,
        accent: 0xEC4899,
        accent_text: 0xBE185D,
        wash: 0xFDE2F0,
    },
    Theme {
        id: "lavender",
        name: "Lavender",
        is_light: false,
        bg: 0x181523,
        panel_bg: 0x13101D,
        surface: 0x211D30,
        hover: 0x2B253E,
        border: 0x2B253E,
        rule: 0x241F35,
        line: 0x3D3559,
        text: 0xEFEAFE,
        body: 0xD2C8F0,
        muted: 0xA99DC9,
        faint: 0x8578A6,
        accent: 0xB388FF,
        accent_text: 0xC9A8FF,
        wash: 0x2A2044,
    },
];

pub const ACCENTS: &[(&str, &str, u32)] = &[
    ("", "Theme", 0),
    ("vermilion", "Vermilion", 0xFF4A2B),
    ("blue", "Blue", 0x4C9BFF),
    ("violet", "Violet", 0xA78BFA),
    ("emerald", "Emerald", 0x34D399),
    ("amber", "Amber", 0xF59E0B),
    ("rose", "Rose", 0xFB7185),
    ("cyan", "Cyan", 0x22D3EE),
];

static BG: AtomicU32 = AtomicU32::new(THEMES[0].bg);
static PANEL_BG: AtomicU32 = AtomicU32::new(THEMES[0].panel_bg);
static SURFACE: AtomicU32 = AtomicU32::new(THEMES[0].surface);
static HOVER: AtomicU32 = AtomicU32::new(THEMES[0].hover);
static BORDER: AtomicU32 = AtomicU32::new(THEMES[0].border);
static RULE: AtomicU32 = AtomicU32::new(THEMES[0].rule);
static LINE: AtomicU32 = AtomicU32::new(THEMES[0].line);
static TEXT: AtomicU32 = AtomicU32::new(THEMES[0].text);
static BODY: AtomicU32 = AtomicU32::new(THEMES[0].body);
static MUTED: AtomicU32 = AtomicU32::new(THEMES[0].muted);
static FAINT: AtomicU32 = AtomicU32::new(THEMES[0].faint);
static ACCENT: AtomicU32 = AtomicU32::new(THEMES[0].accent);
static ACCENT_TEXT: AtomicU32 = AtomicU32::new(THEMES[0].accent_text);
static WASH: AtomicU32 = AtomicU32::new(THEMES[0].wash);
static IS_LIGHT: AtomicBool = AtomicBool::new(THEMES[0].is_light);
static PURE_BLACK: AtomicBool = AtomicBool::new(false);

pub fn find(id: &str) -> &'static Theme {
    let key = if id.is_empty() || id == "nano" { "kuro" } else { id };
    THEMES.iter().find(|t| t.id == key).unwrap_or(&THEMES[0])
}

pub fn set_pure_black(on: bool) {
    PURE_BLACK.store(on, Ordering::Relaxed);
}

pub fn apply(theme_id: &str, accent_id: &str) {
    let custom = CUSTOM_THEMES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.id == theme_id).cloned();
    let (is_l, mut bg_c, mut panel_c, mut surf_c, mut hov_c, mut bdr_c, mut rule_c, mut line_c, txt_c, body_c, mut_c, fnt_c, acc_c, acct_c, wash_c) = if let Some(c) = custom {
        (c.is_light, c.bg, c.panel_bg, c.surface, c.hover, c.border, c.rule, c.line, c.text, c.body, c.muted, c.faint, c.accent, c.accent_text, c.wash)
    } else {
        let t = find(theme_id);
        (t.is_light, t.bg, t.panel_bg, t.surface, t.hover, t.border, t.rule, t.line, t.text, t.body, t.muted, t.faint, t.accent, t.accent_text, t.wash)
    };
    if !is_l && PURE_BLACK.load(Ordering::Relaxed) {
        // Shift every dark theme onto true black surfaces while keeping its accent and text.
        bg_c = 0x000000;
        panel_c = 0x050505;
        surf_c = 0x0C0C0E;
        hov_c = 0x17171A;
        bdr_c = 0x1A1A1E;
        rule_c = 0x141417;
        line_c = mix(line_c, 0x000000, 0.35);
    }
    BG.store(bg_c, Ordering::Relaxed);
    PANEL_BG.store(panel_c, Ordering::Relaxed);
    SURFACE.store(surf_c, Ordering::Relaxed);
    HOVER.store(hov_c, Ordering::Relaxed);
    BORDER.store(bdr_c, Ordering::Relaxed);
    RULE.store(rule_c, Ordering::Relaxed);
    LINE.store(line_c, Ordering::Relaxed);
    TEXT.store(txt_c, Ordering::Relaxed);
    BODY.store(body_c, Ordering::Relaxed);
    MUTED.store(mut_c, Ordering::Relaxed);
    FAINT.store(fnt_c, Ordering::Relaxed);
    IS_LIGHT.store(is_l, Ordering::Relaxed);
    let override_accent = ACCENTS.iter().find(|(id, _, c)| !id.is_empty() && *id == accent_id && *c != 0).map(|(_, _, c)| *c);
    match override_accent {
        Some(a) => {
            let accent = if is_l { darken(a, 0.15) } else { a };
            let accent_text = accent_text_for(accent, is_l);
            let wash = mix(surf_c, accent, if is_l { 0.16 } else { 0.22 });
            ACCENT.store(accent, Ordering::Relaxed);
            ACCENT_TEXT.store(accent_text, Ordering::Relaxed);
            WASH.store(wash, Ordering::Relaxed);
        }
        None => {
            ACCENT.store(acc_c, Ordering::Relaxed);
            ACCENT_TEXT.store(acct_c, Ordering::Relaxed);
            WASH.store(wash_c, Ordering::Relaxed);
        }
    }
}

pub fn bg() -> u32 { BG.load(Ordering::Relaxed) }
pub fn panel_bg() -> u32 { PANEL_BG.load(Ordering::Relaxed) }
pub fn surface() -> u32 { SURFACE.load(Ordering::Relaxed) }
pub fn hover() -> u32 { HOVER.load(Ordering::Relaxed) }
pub fn border() -> u32 { BORDER.load(Ordering::Relaxed) }
pub fn rule() -> u32 { RULE.load(Ordering::Relaxed) }
pub fn line() -> u32 { LINE.load(Ordering::Relaxed) }
pub fn text() -> u32 { TEXT.load(Ordering::Relaxed) }
pub fn body() -> u32 { BODY.load(Ordering::Relaxed) }
pub fn muted() -> u32 { MUTED.load(Ordering::Relaxed) }
pub fn faint() -> u32 { FAINT.load(Ordering::Relaxed) }
pub fn accent() -> u32 { ACCENT.load(Ordering::Relaxed) }
pub fn accent_text() -> u32 { ACCENT_TEXT.load(Ordering::Relaxed) }
pub fn wash() -> u32 { WASH.load(Ordering::Relaxed) }
pub fn is_light() -> bool { IS_LIGHT.load(Ordering::Relaxed) }

/// High-contrast foreground colour for pills and badges filled with `fill`.
pub fn on(fill: u32) -> u32 {
    if luminance(fill) > 0.52 { 0x11100E } else { 0xFAF7F2 }
}

pub fn with_alpha(color: u32, alpha: u8) -> Rgba {
    gpui::rgba((color << 8) | u32::from(alpha))
}

pub fn scrim(alpha: u8) -> Rgba {
    if is_light() { with_alpha(0x1C1915, alpha) } else { with_alpha(0x000000, alpha) }
}

pub fn luminance(rgb: u32) -> f32 {
    let ch = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.;
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let blend = |shift: u32| {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        ((ca + (cb - ca) * t).round() as u32).min(255)
    };
    (blend(16) << 16) | (blend(8) << 8) | blend(0)
}

pub fn lighten(rgb: u32, t: f32) -> u32 {
    mix(rgb, 0xFFFFFF, t)
}

pub fn darken(rgb: u32, t: f32) -> u32 {
    mix(rgb, 0x000000, t)
}

pub fn accent_text_for(accent: u32, light: bool) -> u32 {
    if light {
        if luminance(accent) > 0.45 { darken(accent, 0.3) } else { darken(accent, 0.14) }
    } else if luminance(accent) < 0.45 {
        lighten(accent, 0.24)
    } else {
        lighten(accent, 0.12)
    }
}

/// Samples the outer border of a BGRA RenderImage for Komikku-style dynamic reader backgrounds.
pub fn edge_color(image: &gpui::RenderImage) -> Option<u32> {
    let bytes = image.as_bytes(0)?;
    let size = image.size(0);
    let (w, h) = (u32::from(size.width) as usize, u32::from(size.height) as usize);
    if w == 0 || h == 0 || bytes.len() < w * h * 4 {
        return None;
    }
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);
    let mut sample = |x: usize, y: usize| {
        let idx = (y * w + x) * 4;
        if bytes[idx + 3] > 200 {
            // RenderImage frames are stored in BGRA order.
            b += u64::from(bytes[idx]);
            g += u64::from(bytes[idx + 1]);
            r += u64::from(bytes[idx + 2]);
            n += 1;
        }
    };
    for x in (0..w).step_by(step_x) {
        sample(x, 0);
        sample(x, h - 1);
    }
    for y in (0..h).step_by(step_y) {
        sample(0, y);
        sample(w - 1, y);
    }
    if n == 0 {
        return None;
    }
    Some((((r / n) as u32) << 16) | (((g / n) as u32) << 8) | ((b / n) as u32))
}

/// Picks a vivid, readable accent colour from a cover thumbnail (used for cover-adaptive series headers).
pub fn cover_accent(image: &gpui::RenderImage, light_theme: bool) -> Option<u32> {
    let bytes = image.as_bytes(0)?;
    let size = image.size(0);
    let (w, h) = (u32::from(size.width) as usize, u32::from(size.height) as usize);
    if w == 0 || h == 0 || bytes.len() < w * h * 4 {
        return None;
    }
    let mut buckets: [(u64, u64, u64, u64); 12] = [(0, 0, 0, 0); 12];
    let step_x = (w / 28).max(1);
    let step_y = (h / 28).max(1);
    for y in (0..h).step_by(step_y) {
        for x in (0..w).step_by(step_x) {
            let i = (y * w + x) * 4;
            if bytes[i + 3] < 200 {
                continue;
            }
            let (bf, gf, rf) = (bytes[i] as f32 / 255., bytes[i + 1] as f32 / 255., bytes[i + 2] as f32 / 255.);
            let max = rf.max(gf).max(bf);
            let min = rf.min(gf).min(bf);
            let delta = max - min;
            if max < 0.2 || delta < 0.22 {
                continue;
            }
            let hue = if max == rf {
                ((gf - bf) / delta).rem_euclid(6.) * 60.
            } else if max == gf {
                ((bf - rf) / delta + 2.) * 60.
            } else {
                ((rf - gf) / delta + 4.) * 60.
            };
            let b = ((hue / 30.).floor() as usize).min(11);
            buckets[b].0 += u64::from(bytes[i + 2]);
            buckets[b].1 += u64::from(bytes[i + 1]);
            buckets[b].2 += u64::from(bytes[i]);
            buckets[b].3 += 1;
        }
    }
    let best = buckets.into_iter().filter(|b| b.3 > 0).max_by_key(|b| b.3)?;
    let raw = (((best.0 / best.3) as u32) << 16) | (((best.1 / best.3) as u32) << 8) | ((best.2 / best.3) as u32);
    let lum = luminance(raw);
    Some(if light_theme {
        if lum > 0.52 { darken(raw, 0.35) } else { raw }
    } else if lum < 0.32 {
        lighten(raw, 0.35)
    } else {
        raw
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_themes_and_falls_back_to_kuro() {
        assert_eq!(find("kuro").id, "kuro");
        assert_eq!(find("kuro").name, "Kuro");
        assert_eq!(find("yomi").id, "yomi");
        assert_eq!(find("yomi").name, "Yomi");
        assert_eq!(find("nano").id, "kuro");
        assert_eq!(find("catppuccin-mocha").name, "Catppuccin Mocha");
        assert!(find("paper").is_light);
        assert!(find("catppuccin-latte").is_light);
        assert!(!find("amoled").is_light);
        assert_eq!(find("tokyo-night").name, "Tokyo Night");
        assert!(find("cotton-candy").is_light);
        assert_eq!(find("lavender").name, "Lavender");
        assert_eq!(find("unknown").id, "kuro");
    }

    #[test]
    fn apply_updates_palette_and_accent_override() {
        apply("paper", "");
        assert!(is_light());
        assert_eq!(bg(), 0xF6F2EA);
        assert_eq!(accent(), 0xD93B20);

        apply("amoled", "blue");
        assert!(!is_light());
        assert_eq!(bg(), 0x000000);
        assert_eq!(accent(), 0x4C9BFF);
        assert_ne!(accent_text(), 0x4C9BFF);

        apply("kuro", "");
        assert_eq!(bg(), 0x0D0C0B);
        assert_eq!(accent(), 0x9D54F6);

        apply("yomi", "");
        assert_eq!(bg(), 0x0D0C12);
        assert_eq!(accent(), 0x9D54F6);

        set_pure_black(true);
        apply("nano", "");
        assert_eq!(bg(), 0x000000);
        assert_eq!(accent(), 0x9D54F6);
        apply("paper", "");
        assert!(is_light());
        assert_ne!(bg(), 0x000000);
        set_pure_black(false);
    }

    #[test]
    fn color_helpers_stay_in_bounds_and_contrast_is_readable() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.5), 0x808080);
        assert_eq!(on(0xFFFFFF), 0x11100E);
        assert_eq!(on(0x000000), 0xFAF7F2);
        assert!(luminance(accent_text_for(0x223344, false)) > luminance(0x223344));
        assert!(luminance(accent_text_for(0xF5D042, true)) < luminance(0xF5D042));
    }

    #[test]
    fn extracts_edge_and_cover_accent_from_bgra_images() {
        let mut white = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 255, 255, 255]));
        // Draw a saturated blue patch in the center (BGRA: B=240, G=120, R=40).
        for y in 4..12 {
            for x in 4..12 {
                white.put_pixel(x, y, image::Rgba([240, 120, 40, 255]));
            }
        }
        let img = gpui::RenderImage::new(vec![image::Frame::new(white)]);
        assert_eq!(edge_color(&img), Some(0xFFFFFF));
        let accent = cover_accent(&img, false).unwrap();
        let (r, b) = ((accent >> 16) & 0xFF, accent & 0xFF);
        assert!(b > r, "expected blue-dominant accent, got {accent:#08x}");
    }
}

//! Runtime colour themes and accents, stored in an immutable `Arc<ThemeSnapshot>` behind an `RwLock`.

use gpui::Rgba;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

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
        let raw_faint = if is_light { 0x70685D } else { 0x868077 };
        let faint = ensure_contrast(raw_faint, &[bg, panel_bg, surface], 4.5, is_light);
        let accent_text = accent_text_for(accent, is_light);
        let wash = mix(surface, accent, if is_light { 0.14 } else { 0.18 });
        CustomTheme { id, name, is_light, bg, panel_bg, surface, hover, border, rule, line, text, body, muted, faint, accent, accent_text, wash }
    }

    pub fn colors_valid(&self) -> bool {
        [
            self.bg, self.panel_bg, self.surface, self.hover, self.border,
            self.rule, self.line, self.text, self.body, self.muted,
            self.faint, self.accent, self.accent_text, self.wash,
        ]
        .iter()
        .all(|&c| c <= 0xFF_FFFF)
    }
}

static CUSTOM_THEMES: LazyLock<RwLock<Vec<CustomTheme>>> = LazyLock::new(|| RwLock::new(vec![]));
static LAST_CUSTOM_THEME_ERROR: LazyLock<RwLock<Option<String>>> = LazyLock::new(|| RwLock::new(None));

/// Returns true when `id` is empty or matches a built-in theme ID (including legacy `"nano"`).
pub fn is_reserved_theme_id(id: &str) -> bool {
    let key = id.trim().to_ascii_lowercase();
    key.is_empty() || key == "nano" || THEMES.iter().any(|t| t.id.eq_ignore_ascii_case(&key))
}

/// Collapses a theme name into a lowercase ASCII slug matching `[a-z0-9-]`.
pub fn slugify_theme_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = true;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_matches('-').chars().take(57).collect::<String>().trim_matches('-').to_string()
}

/// Validates and trims a custom theme ID, enforcing a bounded ASCII slug and blocking reserved built-ins.
pub fn validate_custom_theme_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("Theme ID must not be empty.".into());
    }
    if trimmed.len() > 64 {
        return Err("Theme ID must be 64 characters or fewer.".into());
    }
    if trimmed.starts_with('-') || trimmed.ends_with('-') || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Theme ID may only contain ASCII letters, digits, '-' or '_' (no leading/trailing '-').".into());
    }
    if is_reserved_theme_id(trimmed) {
        return Err(format!("Theme ID \"{trimmed}\" is reserved by a built-in theme."));
    }
    Ok(trimmed.to_string())
}

/// Parses and installs custom themes. On invalid JSON, keeps the previously loaded list intact
/// and stores the error for display via `custom_themes_error()`.
pub fn set_custom_themes(json: &str) -> Result<usize, String> {
    if json.trim().is_empty() {
        *CUSTOM_THEMES.write().unwrap_or_else(|e| e.into_inner()) = Vec::new();
        *LAST_CUSTOM_THEME_ERROR.write().unwrap_or_else(|e| e.into_inner()) = None;
        return Ok(0);
    }
    let parsed: Vec<CustomTheme> = match serde_json::from_str(json) {
        Ok(list) => list,
        Err(e) => {
            let msg = format!("Could not parse custom themes JSON: {e}");
            tracing::warn!(target: "theme", "{msg}");
            *LAST_CUSTOM_THEME_ERROR.write().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            return Err(msg);
        }
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut valid = Vec::with_capacity(parsed.len());
    let mut warnings = Vec::new();
    for mut t in parsed {
        let id = match validate_custom_theme_id(&t.id) {
            Ok(id) => id,
            Err(e) => {
                warnings.push(e);
                continue;
            }
        };
        if t.name.trim().is_empty() {
            warnings.push(format!("Skipped custom theme \"{id}\" with empty name."));
            continue;
        }
        if !t.colors_valid() {
            warnings.push(format!("Skipped custom theme \"{id}\" with out-of-range RGB values."));
            continue;
        }
        let key = id.to_ascii_lowercase();
        if !seen.insert(key) {
            warnings.push(format!("Skipped duplicate custom theme ID \"{id}\"."));
            continue;
        }
        t.id = id;
        t.name = t.name.trim().to_string();
        valid.push(t);
    }
    let count = valid.len();
    if count == 0 && !warnings.is_empty() {
        let msg = warnings.join(" ");
        tracing::warn!(target: "theme", "{msg}");
        *LAST_CUSTOM_THEME_ERROR.write().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
        return Err(msg);
    }
    *CUSTOM_THEMES.write().unwrap_or_else(|e| e.into_inner()) = valid;
    let err_note = if warnings.is_empty() {
        None
    } else {
        let msg = warnings.join(" ");
        tracing::warn!(target: "theme", "{msg}");
        Some(msg)
    };
    *LAST_CUSTOM_THEME_ERROR.write().unwrap_or_else(|e| e.into_inner()) = err_note;
    Ok(count)
}

pub fn custom_themes_error() -> Option<String> {
    LAST_CUSTOM_THEME_ERROR.read().unwrap_or_else(|e| e.into_inner()).clone()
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

/// Validates custom themes JSON without mutating global state. Returns `Ok(())` if empty or valid with >= 1 theme.
pub fn validate_custom_themes_json(json: &str) -> Result<(), String> {
    if json.trim().is_empty() {
        return Ok(());
    }
    let parsed: Vec<CustomTheme> = serde_json::from_str(json).map_err(|e| format!("Could not parse custom themes JSON: {e}"))?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut valid_count = 0usize;
    let mut warnings = Vec::new();
    for t in parsed {
        let id = match validate_custom_theme_id(&t.id) {
            Ok(id) => id,
            Err(e) => {
                warnings.push(e);
                continue;
            }
        };
        if t.name.trim().is_empty() {
            warnings.push(format!("Skipped custom theme \"{id}\" with empty name."));
            continue;
        }
        if !t.colors_valid() {
            warnings.push(format!("Skipped custom theme \"{id}\" with out-of-range RGB values."));
            continue;
        }
        if !seen.insert(id.to_ascii_lowercase()) {
            warnings.push(format!("Skipped duplicate custom theme ID \"{id}\"."));
            continue;
        }
        valid_count += 1;
    }
    if valid_count == 0 && !warnings.is_empty() {
        return Err(warnings.join(" "));
    }
    Ok(())
}

pub fn export_current_json(name: &str) -> String {
    let slug = slugify_theme_id(name);
    let slug = if slug.is_empty() { "theme" } else { &slug };
    let t = CustomTheme {
        id: format!("custom-{slug}"),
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
        faint: 0x898277,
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
        faint: 0x867F9B,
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
        faint: 0x847E76,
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
        faint: 0x6D655A,
        accent: 0xC83319,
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
        faint: 0x8B8FA5,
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
        text: 0x474A63,
        body: 0x51546B,
        muted: 0x5B5E73,
        faint: 0x656774,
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
        faint: 0x9CA7B9,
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
        faint: 0x838C9D,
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
        faint: 0x788F85,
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
        faint: 0x95818A,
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
        faint: 0x8791AA,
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
        faint: 0x7B6474,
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
        faint: 0x8F83AD,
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

/// Immutable snapshot of all resolved theme & semantic tokens for tear-free reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeSnapshot {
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
    pub success: u32,
    pub success_wash: u32,
    pub warning: u32,
    pub warning_wash: u32,
    pub danger: u32,
    pub danger_text: u32,
    pub danger_wash: u32,
    pub info: u32,
    pub info_wash: u32,
}

impl ThemeSnapshot {
    pub fn rim(&self) -> Rgba {
        with_alpha(self.text, 0x14)
    }

    pub fn rim_strong(&self) -> Rgba {
        with_alpha(self.text, 0x29)
    }
}

fn build_snapshot(t: &Theme, custom: Option<&CustomTheme>, accent_id: &str, pure_black: bool) -> ThemeSnapshot {
    let (is_l, mut bg_c, mut panel_c, mut surf_c, mut hov_c, mut bdr_c, mut rule_c, mut line_c, txt_c, body_c, mut_c, mut fnt_c, mut acc_c, mut acct_c, mut wash_c) =
        if let Some(c) = custom {
            (c.is_light, c.bg, c.panel_bg, c.surface, c.hover, c.border, c.rule, c.line, c.text, c.body, c.muted, c.faint, c.accent, c.accent_text, c.wash)
        } else {
            (t.is_light, t.bg, t.panel_bg, t.surface, t.hover, t.border, t.rule, t.line, t.text, t.body, t.muted, t.faint, t.accent, t.accent_text, t.wash)
        };
    if !is_l && pure_black {
        // Shift dark themes onto true black without double-darkening already-black themes (AMOLED).
        let was_black = bg_c == 0x000000;
        bg_c = 0x000000;
        panel_c = 0x050505;
        surf_c = 0x0C0C0E;
        hov_c = 0x17171A;
        bdr_c = 0x1A1A1E;
        rule_c = 0x141417;
        if !was_black {
            line_c = mix(line_c, 0x000000, 0.35);
        }
        line_c = ensure_contrast(line_c, &[bg_c], 1.55, false);
        fnt_c = ensure_contrast(fnt_c, &[bg_c, panel_c, surf_c], 4.5, false);
        wash_c = mix(surf_c, acc_c, 0.18);
    }
    let override_accent = ACCENTS.iter().find(|(id, _, c)| !id.is_empty() && *id == accent_id && *c != 0).map(|(_, _, c)| *c);
    if let Some(a) = override_accent {
        acc_c = if is_l {
            let mut c = darken(a, 0.15);
            for step in 1..=25 {
                if contrast_ratio(on(c), c) >= 4.5 {
                    break;
                }
                c = darken(a, 0.15 + step as f32 * 0.02);
            }
            c
        } else {
            a
        };
        acct_c = accent_text_for(acc_c, is_l);
        wash_c = mix(surf_c, acc_c, if is_l { 0.14 } else { 0.18 });
    }
    let wash_t = if is_l { 0.14 } else { 0.16 };
    let wash_bgs = |fill: u32, surf_wash: u32| {
        [
            bg_c,
            panel_c,
            surf_c,
            hov_c,
            surf_wash,
            mix(bg_c, fill, wash_t),
            mix(panel_c, fill, wash_t),
            mix(hov_c, fill, wash_t),
        ]
    };
    let mut_c = ensure_contrast(mut_c, &[bg_c, panel_c, surf_c, hov_c], 4.5, is_l);
    fnt_c = ensure_contrast(fnt_c, &[bg_c, panel_c, surf_c, hov_c], 4.5, is_l);
    acct_c = ensure_contrast(acct_c, &wash_bgs(acc_c, wash_c), 4.5, is_l);
    let (raw_ok, raw_warn, danger, raw_danger_text, raw_info) = if is_l {
        (0x166534, 0x92400E, 0xDC2626, 0xB91C1C, 0x1D4ED8)
    } else {
        (0x4ADE80, 0xFBBF24, 0xDC2626, 0xFCA5A5, 0x89BEFF)
    };
    let success_wash = mix(surf_c, raw_ok, wash_t);
    let warning_wash = mix(surf_c, raw_warn, wash_t);
    let danger_wash = mix(surf_c, danger, wash_t);
    let raw_info_wash = mix(surf_c, raw_info, wash_t);
    let success = ensure_contrast(raw_ok, &wash_bgs(raw_ok, success_wash), 4.5, is_l);
    let warning = ensure_contrast(raw_warn, &wash_bgs(raw_warn, warning_wash), 4.5, is_l);
    let danger_text = ensure_contrast(raw_danger_text, &wash_bgs(danger, danger_wash), 4.5, is_l);
    let raw_info_fg = ensure_contrast(raw_info, &wash_bgs(raw_info, raw_info_wash), 4.5, is_l);
    let info_wash = mix(surf_c, raw_info_fg, wash_t);
    let info = ensure_contrast(raw_info_fg, &wash_bgs(raw_info_fg, info_wash), 4.6, is_l);

    ThemeSnapshot {
        is_light: is_l,
        bg: bg_c,
        panel_bg: panel_c,
        surface: surf_c,
        hover: hov_c,
        border: bdr_c,
        rule: rule_c,
        line: line_c,
        text: txt_c,
        body: body_c,
        muted: mut_c,
        faint: fnt_c,
        accent: acc_c,
        accent_text: acct_c,
        wash: wash_c,
        success,
        success_wash,
        warning,
        warning_wash,
        danger,
        danger_text,
        danger_wash,
        info,
        info_wash,
    }
}

static SNAPSHOT: LazyLock<RwLock<Arc<ThemeSnapshot>>> = LazyLock::new(|| RwLock::new(Arc::new(build_snapshot(&THEMES[0], None, "", false))));
static PURE_BLACK: AtomicBool = AtomicBool::new(false);

pub fn find(id: &str) -> &'static Theme {
    let key = if id.is_empty() || id.eq_ignore_ascii_case("nano") { "kuro" } else { id };
    THEMES.iter().find(|t| t.id.eq_ignore_ascii_case(key)).unwrap_or(&THEMES[0])
}

pub fn set_pure_black(on: bool) {
    PURE_BLACK.store(on, Ordering::Relaxed);
}

pub fn apply(theme_id: &str, accent_id: &str) {
    let custom = CUSTOM_THEMES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.id.eq_ignore_ascii_case(theme_id)).cloned();
    let snap = build_snapshot(find(theme_id), custom.as_ref(), accent_id, PURE_BLACK.load(Ordering::Relaxed));
    *SNAPSHOT.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(snap);
}

/// Builds a read-only `ThemeSnapshot` for live previews without mutating the active app theme.
pub fn preview_snapshot(theme_id: &str, accent_id: &str, pure_black: bool) -> ThemeSnapshot {
    let custom = CUSTOM_THEMES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.id.eq_ignore_ascii_case(theme_id)).cloned();
    build_snapshot(find(theme_id), custom.as_ref(), accent_id, pure_black)
}

pub fn snapshot() -> Arc<ThemeSnapshot> {
    Arc::clone(&SNAPSHOT.read().unwrap_or_else(|e| e.into_inner()))
}

pub fn bg() -> u32 { snapshot().bg }
pub fn panel_bg() -> u32 { snapshot().panel_bg }
pub fn surface() -> u32 { snapshot().surface }
pub fn hover() -> u32 { snapshot().hover }
pub fn border() -> u32 { snapshot().border }
pub fn rule() -> u32 { snapshot().rule }
pub fn line() -> u32 { snapshot().line }
pub fn text() -> u32 { snapshot().text }
pub fn body() -> u32 { snapshot().body }
pub fn muted() -> u32 { snapshot().muted }
pub fn faint() -> u32 { snapshot().faint }
pub fn accent() -> u32 { snapshot().accent }
pub fn accent_text() -> u32 { snapshot().accent_text }
pub fn wash() -> u32 { snapshot().wash }
pub fn is_light() -> bool { snapshot().is_light }
pub fn success() -> u32 { snapshot().success }
pub fn success_wash() -> u32 { snapshot().success_wash }
pub fn warning() -> u32 { snapshot().warning }
pub fn warning_wash() -> u32 { snapshot().warning_wash }
pub fn danger() -> u32 { snapshot().danger }
pub fn danger_text() -> u32 { snapshot().danger_text }
pub fn danger_wash() -> u32 { snapshot().danger_wash }
pub fn info() -> u32 { snapshot().info }
pub fn info_wash() -> u32 { snapshot().info_wash }
/// Neutral 8% foreground hairline (`V1` Pure Tinted Wash structural separator).
pub fn rim() -> Rgba { snapshot().rim() }
/// Neutral 16% foreground hairline (`V1` Pure Tinted Wash emphasized rim).
pub fn rim_strong() -> Rgba { snapshot().rim_strong() }

/// Translucent `V1` tinted wash fill (14% light / 16% dark).
pub fn wash_rgba(color: u32) -> Rgba {
    with_alpha(color, if is_light() { 0x24 } else { 0x29 })
}

/// High-contrast foreground colour for pills and badges filled with `fill`.
pub fn on(fill: u32) -> u32 {
    const DARK: u32 = 0x11100E;
    const LIGHT: u32 = 0xFAF7F2;
    if contrast_ratio(DARK, fill) >= contrast_ratio(LIGHT, fill) { DARK } else { LIGHT }
}

pub fn with_alpha(color: u32, alpha: u8) -> Rgba {
    gpui::rgba((color << 8) | u32::from(alpha))
}

pub fn scrim(alpha: u8) -> Rgba {
    if is_light() { with_alpha(0x1C1915, alpha) } else { with_alpha(0x000000, alpha) }
}

fn linearize_channel(v: u8) -> f32 {
    let c = v as f32 / 255.;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// WCAG 2.1 linearized sRGB relative luminance (`0.0` black .. `1.0` white).
pub fn luminance(rgb: u32) -> f32 {
    0.2126 * linearize_channel(((rgb >> 16) & 0xFF) as u8)
        + 0.7152 * linearize_channel(((rgb >> 8) & 0xFF) as u8)
        + 0.0722 * linearize_channel((rgb & 0xFF) as u8)
}

/// WCAG 2.1 contrast ratio (`1.0` .. `21.0`).
pub fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn ensure_contrast(fg: u32, bgs: &[u32], target: f32, light: bool) -> u32 {
    if bgs.iter().all(|&b| contrast_ratio(fg, b) >= target) {
        return fg;
    }
    let pole = if light { 0x000000 } else { 0xFFFFFF };
    for step in 1..=100 {
        let cand = mix(fg, pole, step as f32 / 100.);
        if bgs.iter().all(|&b| contrast_ratio(cand, b) >= target) {
            return cand;
        }
    }
    pole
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
        if luminance(accent) > 0.18 { darken(accent, 0.3) } else { darken(accent, 0.14) }
    } else if luminance(accent) < 0.18 {
        lighten(accent, 0.24)
    } else {
        lighten(accent, 0.12)
    }
}

/// Derives an accent foreground guaranteed >= 4.5:1 against the active theme's surfaces.
pub fn accent_text_on_surfaces(accent: u32) -> u32 {
    let s = snapshot();
    let raw = accent_text_for(accent, s.is_light);
    ensure_contrast(raw, &[s.bg, s.panel_bg, s.surface], 4.5, s.is_light)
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
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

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
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        apply("paper", "");
        assert!(is_light());
        assert_eq!(bg(), 0xF6F2EA);
        assert_eq!(accent(), 0xC83319);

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
    fn wcag_contrast_holds_across_all_builtin_themes_and_pure_black() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for pure in [false, true] {
            set_pure_black(pure);
            for t in THEMES {
                apply(t.id, "");
                let s = snapshot();
                for (name, bg_c) in [("bg", s.bg), ("panel", s.panel_bg), ("surface", s.surface)] {
                    let f = contrast_ratio(s.faint, bg_c);
                    assert!(f >= 4.5, "{} (pure={pure}) faint/{name} = {f:.2}", t.id);
                    let m = contrast_ratio(s.muted, bg_c);
                    assert!(m >= 4.5, "{} (pure={pure}) muted/{name} = {m:.2}", t.id);
                    let bd = contrast_ratio(s.body, bg_c);
                    assert!(bd >= 4.5, "{} (pure={pure}) body/{name} = {bd:.2}", t.id);
                    let tx = contrast_ratio(s.text, bg_c);
                    assert!(tx >= 7.0, "{} (pure={pure}) text/{name} = {tx:.2}", t.id);
                }
                for (sem, fg, w, fill) in [
                    ("accent_text", s.accent_text, s.wash, s.accent),
                    ("success", s.success, s.success_wash, s.success),
                    ("warning", s.warning, s.warning_wash, s.warning),
                    ("danger_text", s.danger_text, s.danger_wash, s.danger),
                    ("info", s.info, s.info_wash, s.info),
                ] {
                    let wt = if s.is_light { 0.14 } else { 0.16 };
                    assert!(contrast_ratio(fg, s.bg) >= 4.5, "{} (pure={pure}) {sem}/bg", t.id);
                    assert!(contrast_ratio(fg, s.panel_bg) >= 4.5, "{} (pure={pure}) {sem}/panel", t.id);
                    assert!(contrast_ratio(fg, s.surface) >= 4.5, "{} (pure={pure}) {sem}/surface", t.id);
                    assert!(contrast_ratio(fg, w) >= 4.5, "{} (pure={pure}) {sem}/wash", t.id);
                    assert!(contrast_ratio(fg, mix(s.panel_bg, fill, wt)) >= 4.5, "{} (pure={pure}) {sem}/wash_on_panel", t.id);
                    assert!(contrast_ratio(fg, mix(s.bg, fill, wt)) >= 4.5, "{} (pure={pure}) {sem}/wash_on_bg", t.id);
                    assert!(contrast_ratio(fg, mix(s.surface, fill, wt)) >= 4.5, "{} (pure={pure}) {sem}/wash_on_surface", t.id);
                }
                assert!(contrast_ratio(on(s.danger), s.danger) >= 4.5, "{} on(danger)", t.id);
                assert!(contrast_ratio(s.line, s.bg) >= 1.5, "{} (pure={pure}) line/bg = {:.2}", t.id, contrast_ratio(s.line, s.bg));
                if pure && t.id == "amoled" {
                    assert_eq!(s.line, 0x303030, "pure_black must not double-darken AMOLED line");
                }
            }
        }
        // Also assert every theme × accent override keeps accent_text >= 4.5:1 on bg/panel/surface/wash.
        set_pure_black(false);
        for t in THEMES {
            for &(aid, _, _) in ACCENTS {
                apply(t.id, aid);
                let s = snapshot();
                for (name, bg_c) in [("bg", s.bg), ("panel", s.panel_bg), ("surface", s.surface), ("wash", s.wash)] {
                    let r = contrast_ratio(s.accent_text, bg_c);
                    assert!(r >= 4.5, "{} + {aid} accent_text/{name} = {r:.2}", t.id);
                }
                let on_r = contrast_ratio(on(s.accent), s.accent);
                assert!(on_r >= 4.5, "{} + {aid} on(accent)/accent = {on_r:.2}", t.id);
            }
        }
        apply("kuro", "");
    }

    #[test]
    fn linearized_on_color_fixes_kuro_amoled_and_cotton_candy() {
        assert_eq!(on(0x9D54F6), 0x11100E);
        assert!(contrast_ratio(on(0x9D54F6), 0x9D54F6) >= 4.5);
        assert!(contrast_ratio(on(0xFF4A2B), 0xFF4A2B) >= 5.0);
        assert!(contrast_ratio(on(0xEC4899), 0xEC4899) >= 5.0);
    }

    #[test]
    fn custom_themes_keep_previous_on_parse_error_and_block_shadowing_or_collisions() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let valid = serde_json::to_string(&vec![
            CustomTheme::from_palette("custom-test".into(), "Test".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
        ])
        .unwrap();
        assert_eq!(set_custom_themes(&valid).unwrap(), 1);
        assert!(custom_themes_error().is_none());

        assert!(set_custom_themes("{not json").is_err());
        assert_eq!(custom_themes().len(), 1, "parse error must not wipe saved custom themes");
        assert!(custom_themes_error().is_some());

        let tricky = serde_json::to_string(&vec![
            CustomTheme::from_palette("kuro".into(), "Fake Kuro".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
            CustomTheme::from_palette("yomi".into(), "Fake Yomi".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
            CustomTheme::from_palette("nano".into(), "Fake Nano".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
            CustomTheme::from_palette("custom-dup".into(), "First".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
            CustomTheme::from_palette("CUSTOM-DUP".into(), "Second".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
        ])
        .unwrap();
        assert_eq!(set_custom_themes(&tricky).unwrap(), 1);
        assert_eq!(custom_themes()[0].name, "First");
        assert!(custom_themes_error().is_some());

        let all_bad = serde_json::to_string(&vec![
            CustomTheme::from_palette("kuro".into(), "Fake Kuro".into(), false, 0x101018, 0x1A1A26, 0x6CA6FF),
        ])
        .unwrap();
        assert!(set_custom_themes(&all_bad).is_err(), "all-rejected array must keep previous valid custom themes");
        assert_eq!(custom_themes().len(), 1);
        assert_eq!(custom_themes()[0].name, "First");

        let _ = set_custom_themes("");
        assert!(custom_themes().is_empty());
        assert!(custom_themes_error().is_none());

        assert!(validate_custom_theme_id("custom-bad/path").is_err());
        assert!(validate_custom_theme_id("custom bad").is_err());
        assert!(validate_custom_theme_id("-leading").is_err());
        assert!(validate_custom_theme_id("trailing-").is_err());
        assert!(validate_custom_theme_id(&"a".repeat(65)).is_err());
        assert_eq!(slugify_theme_id("A / B!"), "a-b");
        assert_eq!(slugify_theme_id("!!!"), "");
        assert!(validate_custom_themes_json("{bad").is_err());
        assert!(validate_custom_themes_json(&all_bad).is_err());
        assert!(validate_custom_themes_json(&valid).is_ok());
        assert!(validate_custom_themes_json("").is_ok());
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

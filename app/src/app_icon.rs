//! Dynamic Nano+ app icon renderer (`Borderless`, `Bordered`, `Glyph Only`, and `Violet Bloom`).
//!
//! Renders crisp BGRA bitmaps from a single embedded `読` alpha mask (ink-normalized to `92%` fill)
//! so the sidebar brand mark, About hero card, App Lock emblem, Appearance preview cards, and
//! live Windows window/taskbar icon (`WM_SETICON`) stay pixel-accurate and switch instantaneously.

use crate::theme;
use gpui::RenderImage;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

const GLYPH_MASK_PNG: &[u8] = include_bytes!("../assets/icons/yomi_glyph_mask.png");

/// Default signature Violet palettes for dark, light, and bonus filled icons.
pub const VIOLET_DARK_BORDER: u32 = 0x7256C4;
pub const VIOLET_DARK_GLYPH_TOP: u32 = 0xC4B5FD;
pub const VIOLET_DARK_GLYPH_BOT: u32 = 0x7C3AED;
pub const VIOLET_LIGHT_BORDER: u32 = 0xA78BFA;
pub const VIOLET_LIGHT_GLYPH_TOP: u32 = 0x6D28D9;
pub const VIOLET_LIGHT_GLYPH_BOT: u32 = 0x3B0764;
pub const VIOLET_FILLED_TOP: u32 = 0x7C3AED;
pub const VIOLET_FILLED_BOT: u32 = 0x4C1D95;
pub const VIOLET_ACCENT_ID: &str = "violet";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconMode {
    Auto,
    Dark,
    Light,
}

impl IconMode {
    pub fn from_pref(s: &str) -> Self {
        match s {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::Auto,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Auto => "",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Dark => 1,
            Self::Light => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Dark,
            2 => Self::Light,
            _ => Self::Auto,
        }
    }
}

/// Icon presentation style. Stored in the existing `app_icon_shape` pref for zero DB migration.
/// Legacy `"round"` falls back to `Borderless`; legacy `"glyph_flat"` maps to `GlyphOnly`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    Borderless,
    Bordered,
    GlyphOnly,
    Filled,
}

impl IconStyle {
    pub fn from_pref(s: &str) -> Self {
        match s {
            "bordered" => Self::Bordered,
            "glyph" | "glyph_flat" => Self::GlyphOnly,
            "filled" => Self::Filled,
            _ => Self::Borderless,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Borderless => "",
            Self::Bordered => "bordered",
            Self::GlyphOnly => "glyph",
            Self::Filled => "filled",
        }
    }

    pub fn is_universal(self) -> bool {
        matches!(self, Self::GlyphOnly | Self::Filled)
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Borderless => 0,
            Self::Bordered => 1,
            Self::GlyphOnly => 2,
            Self::Filled => 3,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Bordered,
            2 => Self::GlyphOnly,
            3 => Self::Filled,
            _ => Self::Borderless,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconPalette {
    pub bg_top: u32,
    pub bg_bot: u32,
    pub border: u32,
    pub glyph_top: u32,
    pub glyph_bot: u32,
    pub filled_top: u32,
    pub filled_bot: u32,
}

/// The 6 distinct icon presets arranged in a 3×2 grid in Settings -> Appearance -> App icon:
/// - Row 1: `True Black` (borderless dark), `Crisp Pearl` (borderless light), `Glyph Only` (no bg)
/// - Row 2: `True Black Rim` (bordered dark), `Crisp Pearl Rim` (bordered light), `Violet Bloom` (bonus filled)
pub const PRESETS: &[(IconMode, IconStyle, &str, &str)] = &[
    (IconMode::Dark, IconStyle::Borderless, "True Black", "Borderless"),
    (IconMode::Light, IconStyle::Borderless, "Crisp Pearl", "Borderless"),
    (IconMode::Auto, IconStyle::GlyphOnly, "Glyph Only", "No bg · Text"),
    (IconMode::Dark, IconStyle::Bordered, "True Black Rim", "Bordered"),
    (IconMode::Light, IconStyle::Bordered, "Crisp Pearl Rim", "Bordered"),
    (IconMode::Auto, IconStyle::Filled, "Violet Bloom", "Bonus · Filled"),
];

static MODE: AtomicU8 = AtomicU8::new(0);
static STYLE: AtomicU8 = AtomicU8::new(0);
static FIXED_ACCENT: AtomicBool = AtomicBool::new(false);

static GLYPH_MASK: OnceLock<(u32, u32, Vec<u8>)> = OnceLock::new();
type CacheKey = (u32, bool, IconStyle, Option<u32>);
static IMG_CACHE: LazyLock<Mutex<HashMap<CacheKey, Arc<RenderImage>>>> = LazyLock::new(Mutex::default);

pub fn configure(mode: &str, style: &str, fixed_accent: bool) {
    MODE.store(IconMode::from_pref(mode).as_u8(), Ordering::Relaxed);
    STYLE.store(IconStyle::from_pref(style).as_u8(), Ordering::Relaxed);
    FIXED_ACCENT.store(fixed_accent, Ordering::Relaxed);
}

pub fn active_mode() -> IconMode {
    IconMode::from_u8(MODE.load(Ordering::Relaxed))
}

pub fn active_style() -> IconStyle {
    IconStyle::from_u8(STYLE.load(Ordering::Relaxed))
}

pub fn uses_fixed_accent() -> bool {
    FIXED_ACCENT.load(Ordering::Relaxed)
}

pub fn resolved_is_dark() -> bool {
    match active_mode() {
        IconMode::Dark => true,
        IconMode::Light => false,
        IconMode::Auto => !theme::is_light(),
    }
}

pub fn active_accent_override() -> Option<u32> {
    if uses_fixed_accent() {
        None
    } else {
        Some(theme::accent())
    }
}

pub fn palette(is_dark: bool, accent_override: Option<u32>) -> IconPalette {
    match (is_dark, accent_override) {
        (true, None) => IconPalette {
            bg_top: 0x09070F,
            bg_bot: 0x020204,
            border: VIOLET_DARK_BORDER,
            glyph_top: VIOLET_DARK_GLYPH_TOP,
            glyph_bot: VIOLET_DARK_GLYPH_BOT,
            filled_top: VIOLET_FILLED_TOP,
            filled_bot: VIOLET_FILLED_BOT,
        },
        (false, None) => IconPalette {
            bg_top: 0xFFFFFF,
            bg_bot: 0xF3EFFF,
            border: VIOLET_LIGHT_BORDER,
            glyph_top: VIOLET_LIGHT_GLYPH_TOP,
            glyph_bot: VIOLET_LIGHT_GLYPH_BOT,
            filled_top: VIOLET_FILLED_TOP,
            filled_bot: VIOLET_FILLED_BOT,
        },
        (true, Some(accent)) => IconPalette {
            bg_top: theme::mix(0x09080B, accent, 0.04),
            bg_bot: 0x020204,
            border: theme::darken(accent, 0.25),
            glyph_top: theme::lighten(accent, 0.28),
            glyph_bot: theme::darken(accent, 0.26),
            filled_top: theme::darken(accent, 0.14),
            filled_bot: theme::darken(accent, 0.44),
        },
        (false, Some(accent)) => IconPalette {
            bg_top: 0xFFFFFF,
            bg_bot: theme::mix(0xFFFFFF, accent, 0.08),
            border: theme::lighten(accent, 0.20),
            glyph_top: theme::darken(accent, 0.20),
            glyph_bot: theme::darken(accent, 0.52),
            filled_top: theme::darken(accent, 0.14),
            filled_bot: theme::darken(accent, 0.44),
        },
    }
}

fn glyph_mask() -> &'static (u32, u32, Vec<u8>) {
    GLYPH_MASK.get_or_init(|| {
        let img = image::load_from_memory(GLYPH_MASK_PNG)
            .expect("embedded yomi_glyph_mask.png must decode")
            .into_luma8();
        let (w, h) = img.dimensions();
        (w, h, img.into_raw())
    })
}

fn sample_mask(mask: &(u32, u32, Vec<u8>), u: f32, v: f32) -> f32 {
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

fn sdf_rounded_box(px: f32, py: f32, half: f32, radius: f32) -> f32 {
    let qx = px.abs() - (half - radius);
    let qy = py.abs() - (half - radius);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - radius
}

/// Renders an anti-aliased BGRA image (native order for both GPUI `RenderImage` and Win32 `HICON`).
/// Uses an extra-bold glyph scale (`0.86`) at small sizes (`<= 48px`) so Windows taskbar hover
/// previews and title bars stay bold and legible.
pub fn render_bgra(size: u32, is_dark: bool, style: IconStyle, accent_override: Option<u32>) -> Vec<u8> {
    let size = size.max(8);
    let pal = palette(is_dark, accent_override);
    let (bg_t, bg_b, gl_t, gl_b, has_border) = match style {
        IconStyle::Borderless => (rgb_f(pal.bg_top), rgb_f(pal.bg_bot), rgb_f(pal.glyph_top), rgb_f(pal.glyph_bot), false),
        IconStyle::Bordered => (rgb_f(pal.bg_top), rgb_f(pal.bg_bot), rgb_f(pal.glyph_top), rgb_f(pal.glyph_bot), true),
        IconStyle::GlyphOnly => (rgb_f(0), rgb_f(0), rgb_f(pal.glyph_top), rgb_f(pal.glyph_bot), false),
        IconStyle::Filled => (rgb_f(pal.filled_top), rgb_f(pal.filled_bot), rgb_f(0xFFFFFF), rgb_f(0xFFFFFF), false),
    };
    let bdr = rgb_f(pal.border);
    let mask = glyph_mask();

    let s = size as f32;
    let half = s * 0.5;
    let radius = 236.0 / 1024.0 * s;
    let border_w = if has_border {
        (30.0 / 1024.0 * s).max(1.5)
    } else {
        0.0
    };
    let glyph_scale = match style {
        IconStyle::GlyphOnly => 1.0,
        IconStyle::Borderless | IconStyle::Filled => {
            if size <= 48 { 0.86 } else { 0.76 }
        }
        IconStyle::Bordered => {
            if size <= 48 { 0.80 } else { 0.71 }
        }
    };

    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let vy = (y as f32 + 0.5) / s;
        let bg_c = lerp3(bg_t, bg_b, vy);
        let gl_c = lerp3(gl_t, gl_b, vy);
        let dy = (y as f32 + 0.5) - half;
        let mv = (vy - 0.5) / glyph_scale + 0.5;
        for x in 0..size {
            let vx = (x as f32 + 0.5) / s;
            let mu = (vx - 0.5) / glyph_scale + 0.5;
            let g_a = sample_mask(mask, mu, mv);

            let (rgb, alpha) = if style == IconStyle::GlyphOnly {
                if g_a <= 0.001 {
                    continue;
                }
                (gl_c, g_a)
            } else {
                let dx = (x as f32 + 0.5) - half;
                let dist = sdf_rounded_box(dx, dy, half - 0.5, radius);
                let shape_a = (0.5 - dist).clamp(0.0, 1.0);
                if shape_a <= 0.001 {
                    continue;
                }
                let mut c = bg_c;
                if has_border {
                    let bdr_a = (dist + border_w + 0.5).clamp(0.0, 1.0);
                    c = lerp3(c, bdr, bdr_a);
                }
                if g_a > 0.001 {
                    c = lerp3(c, gl_c, g_a);
                }
                (c, shape_a)
            };

            let idx = ((y * size + x) * 4) as usize;
            out[idx] = rgb[2].round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = rgb[1].round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = rgb[0].round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Returns a cached GPUI `RenderImage` for a specific icon variant and size.
pub fn preview_image(size: u32, is_dark: bool, style: IconStyle, accent_override: Option<u32>) -> Arc<RenderImage> {
    let key = (size, is_dark, style, accent_override);
    if let Ok(map) = IMG_CACHE.lock()
        && let Some(img) = map.get(&key)
    {
        return img.clone();
    }
    let bytes = render_bgra(size, is_dark, style, accent_override);
    let buf = image::RgbaImage::from_raw(size, size, bytes).expect("exact BGRA buffer length");
    let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    if let Ok(mut map) = IMG_CACHE.lock() {
        if map.len() > 64 {
            map.clear();
        }
        map.insert(key, img.clone());
    }
    img
}

/// Returns the cached GPUI `RenderImage` for the currently active app icon setting.
pub fn active_image(size: u32) -> Arc<RenderImage> {
    preview_image(size, resolved_is_dark(), active_style(), active_accent_override())
}

/// Borderless glyph image for the sidebar top header: always transparent and high-contrast
/// against the live UI theme (dark or light).
pub fn sidebar_image(size: u32) -> Arc<RenderImage> {
    preview_image(size, !theme::is_light(), IconStyle::GlyphOnly, active_accent_override())
}

#[cfg(windows)]
static LIVE_ICONS: LazyLock<Mutex<(isize, isize)>> = LazyLock::new(Mutex::default);

/// Updates the live Win32 window titlebar, Alt+Tab, and taskbar button icon (`WM_SETICON`).
pub fn apply_to_window(window: &gpui::Window) {
    #[cfg(windows)]
    {
        let Some(raw_hwnd) = crate::security::window_hwnd(window) else { return };
        let is_dark = resolved_is_dark();
        let style = active_style();
        let accent = active_accent_override();
        let big = make_hicon(256, is_dark, style, accent);
        let small = make_hicon(32, is_dark, style, accent);
        unsafe {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON};
            let hwnd = HWND(raw_hwnd as *mut _);
            let mut prev = LIVE_ICONS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(h) = big {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(h.0 as isize)));
                if prev.0 != 0 {
                    let _ = DestroyIcon(HICON(prev.0 as *mut _));
                }
                prev.0 = h.0 as isize;
            }
            if let Some(h) = small {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(h.0 as isize)));
                if prev.1 != 0 {
                    let _ = DestroyIcon(HICON(prev.1 as *mut _));
                }
                prev.1 = h.0 as isize;
            }
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
fn make_hicon(size: u32, is_dark: bool, style: IconStyle, accent: Option<u32>) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

    let pixels = render_bgra(size, is_dark, style, accent);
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
    fn all_four_styles_render_expected_edges_and_alpha() {
        for style in [IconStyle::Borderless, IconStyle::Bordered, IconStyle::GlyphOnly, IconStyle::Filled] {
            let buf = render_bgra(128, true, style, None);
            assert_eq!(buf.len(), 128 * 128 * 4);
            // Outer top-left corner must always be transparent.
            assert_eq!(buf[3], 0, "corner alpha should be 0 for {:?}", style);
        }
        // Borderless edge stays dark black; Bordered edge carries the violet rim.
        let edge = ((64 * 128 + 1) * 4) as usize;
        let bl = render_bgra(128, true, IconStyle::Borderless, None);
        assert_eq!(bl[edge + 3], 255);
        assert!(bl[edge] < 32 && bl[edge + 1] < 32 && bl[edge + 2] < 32);

        let bd = render_bgra(128, true, IconStyle::Bordered, None);
        assert_eq!(bd[edge + 3], 255);
        assert!(bd[edge] > 120, "bordered edge should show violet rim, got B={}", bd[edge]);

        // Glyph-only stays transparent in margin and opaque in ink.
        let gl = render_bgra(128, true, IconStyle::GlyphOnly, None);
        assert_eq!(gl[edge + 3], 0);
        assert!(gl.chunks_exact(4).any(|p| p[3] == 255 && p[0] > 100));

        // Filled Violet Bloom renders opaque purple with white glyph pixels.
        let fl = render_bgra(128, true, IconStyle::Filled, None);
        assert_eq!(fl[edge + 3], 255);
        assert!(fl.chunks_exact(4).any(|p| p[3] == 255 && p[0] > 240 && p[1] > 240 && p[2] > 240));
    }

    #[test]
    fn fixed_and_accent_palettes_differ_cleanly() {
        let violet_dark = palette(true, None);
        assert_eq!(violet_dark.border, VIOLET_DARK_BORDER);
        assert_eq!(violet_dark.filled_top, VIOLET_FILLED_TOP);
        let emerald = palette(true, Some(0x34D399));
        assert_ne!(emerald.border, violet_dark.border);
        assert_ne!(emerald.filled_top, violet_dark.filled_top);
    }

    #[test]
    fn presets_and_legacy_prefs_map_cleanly() {
        assert_eq!(PRESETS.len(), 6);
        assert_eq!(IconStyle::from_pref("round"), IconStyle::Borderless);
        assert_eq!(IconStyle::from_pref("glyph_flat"), IconStyle::GlyphOnly);
        configure("", "bordered", false);
        assert_eq!(active_mode(), IconMode::Auto);
        assert_eq!(active_style(), IconStyle::Bordered);
        configure("", "filled", true);
        assert_eq!(active_style(), IconStyle::Filled);
        assert!(uses_fixed_accent());
    }
}

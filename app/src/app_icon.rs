//! Dynamic Nano+ app icon renderer (`True Black` dark & `Crisp Pearl` light, borderless square & full-size transparent glyphs).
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

/// Default signature Violet palettes matching `#27B` (True Black), `#34B` (Crisp Pearl), and `G1`–`G4`.
pub const VIOLET_DARK_GLYPH_TOP: u32 = 0xC4B5FD;
pub const VIOLET_DARK_GLYPH_BOT: u32 = 0x7C3AED;
pub const VIOLET_DARK_FLAT: u32 = 0xA78BFA;
pub const VIOLET_LIGHT_GLYPH_TOP: u32 = 0x6D28D9;
pub const VIOLET_LIGHT_GLYPH_BOT: u32 = 0x3B0764;
pub const VIOLET_LIGHT_FLAT: u32 = 0x6D28D9;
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

/// Icon presentation style (circle/round variants removed).
/// Stored in the existing `app_icon_shape` pref; any legacy `"round"` value falls back to `Square`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    Square,
    GlyphGrad,
    GlyphFlat,
}

impl IconStyle {
    pub fn from_pref(s: &str) -> Self {
        match s {
            "glyph" => Self::GlyphGrad,
            "glyph_flat" => Self::GlyphFlat,
            _ => Self::Square,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Square => "",
            Self::GlyphGrad => "glyph",
            Self::GlyphFlat => "glyph_flat",
        }
    }

    pub fn is_glyph(self) -> bool {
        !matches!(self, Self::Square)
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Square => 0,
            Self::GlyphGrad => 1,
            Self::GlyphFlat => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::GlyphGrad,
            2 => Self::GlyphFlat,
            _ => Self::Square,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconPalette {
    pub bg_top: u32,
    pub bg_bot: u32,
    pub glyph_top: u32,
    pub glyph_bot: u32,
    pub glyph_flat: u32,
}

/// The 6 user-selected icon presets shown in Settings -> Appearance -> App icon (3 dark, 3 light).
pub const PRESETS: &[(IconMode, IconStyle, &str, &str)] = &[
    (IconMode::Dark, IconStyle::Square, "True Black", "Borderless"),
    (IconMode::Dark, IconStyle::GlyphGrad, "Dark Gradient", "No bg · Grad"),
    (IconMode::Dark, IconStyle::GlyphFlat, "Dark Flat", "No bg · Flat"),
    (IconMode::Light, IconStyle::Square, "Crisp Pearl", "Borderless"),
    (IconMode::Light, IconStyle::GlyphGrad, "Deep Gradient", "No bg · Grad"),
    (IconMode::Light, IconStyle::GlyphFlat, "Deep Flat", "No bg · Flat"),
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

/// Returns a subtle contrasting backing colour when a transparent glyph's polarity clashes
/// with the active UI theme (so e.g. Deep Glyph never disappears on a dark About/Lock card).
pub fn mismatch_backing() -> Option<u32> {
    if !active_style().is_glyph() {
        return None;
    }
    let ui_light = theme::is_light();
    let icon_dark = resolved_is_dark();
    if icon_dark && ui_light {
        Some(0x14121C)
    } else if !icon_dark && !ui_light {
        Some(0xF4F1FA)
    } else {
        None
    }
}

pub fn palette(is_dark: bool, accent_override: Option<u32>) -> IconPalette {
    match (is_dark, accent_override) {
        (true, None) => IconPalette {
            bg_top: 0x09070F,
            bg_bot: 0x020204,
            glyph_top: VIOLET_DARK_GLYPH_TOP,
            glyph_bot: VIOLET_DARK_GLYPH_BOT,
            glyph_flat: VIOLET_DARK_FLAT,
        },
        (false, None) => IconPalette {
            bg_top: 0xFFFFFF,
            bg_bot: 0xF3EFFF,
            glyph_top: VIOLET_LIGHT_GLYPH_TOP,
            glyph_bot: VIOLET_LIGHT_GLYPH_BOT,
            glyph_flat: VIOLET_LIGHT_FLAT,
        },
        (true, Some(accent)) => IconPalette {
            // True-black AMOLED surface with a whisper of the active accent.
            bg_top: theme::mix(0x09080B, accent, 0.04),
            bg_bot: 0x020204,
            glyph_top: theme::lighten(accent, 0.28),
            glyph_bot: theme::darken(accent, 0.26),
            glyph_flat: accent,
        },
        (false, Some(accent)) => IconPalette {
            // Airy Crisp Pearl light surface with a high-contrast glyph.
            bg_top: 0xFFFFFF,
            bg_bot: theme::mix(0xFFFFFF, accent, 0.08),
            glyph_top: theme::darken(accent, 0.20),
            glyph_bot: theme::darken(accent, 0.52),
            glyph_flat: theme::darken(accent, 0.20),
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
/// Mask is ink-normalized to `92%` of the canvas so transparent glyphs match Windows 11 taskbar
/// icon height, while borderless squares downscale cleanly to `~70%` ink fill (`0.76`).
pub fn render_bgra(size: u32, is_dark: bool, style: IconStyle, accent_override: Option<u32>) -> Vec<u8> {
    let size = size.max(8);
    let pal = palette(is_dark, accent_override);
    let bg_t = rgb_f(pal.bg_top);
    let bg_b = rgb_f(pal.bg_bot);
    let (gl_t, gl_b) = match style {
        IconStyle::GlyphFlat => {
            let flat = rgb_f(pal.glyph_flat);
            (flat, flat)
        }
        IconStyle::Square | IconStyle::GlyphGrad => (rgb_f(pal.glyph_top), rgb_f(pal.glyph_bot)),
    };
    let mask = glyph_mask();

    let s = size as f32;
    let half = s * 0.5;
    let radius = 236.0 / 1024.0 * s;
    let glyph_scale = match style {
        IconStyle::Square => 0.76,
        IconStyle::GlyphGrad | IconStyle::GlyphFlat => 1.0,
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

            let (rgb, alpha) = match style {
                IconStyle::Square => {
                    let dx = (x as f32 + 0.5) - half;
                    let dist = sdf_rounded_box(dx, dy, half - 0.5, radius);
                    let shape_a = (0.5 - dist).clamp(0.0, 1.0);
                    if shape_a <= 0.001 {
                        continue;
                    }
                    let c = if g_a > 0.001 { lerp3(bg_c, gl_c, g_a) } else { bg_c };
                    (c, shape_a)
                }
                IconStyle::GlyphGrad | IconStyle::GlyphFlat => {
                    if g_a <= 0.001 {
                        continue;
                    }
                    (gl_c, g_a)
                }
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

/// Borderless glyph image for the sidebar top header: matches the active flat/gradient glyph feel
/// while always staying high-contrast against the live UI theme (dark or light).
pub fn sidebar_image(size: u32) -> Arc<RenderImage> {
    let style = match active_style() {
        IconStyle::GlyphFlat => IconStyle::GlyphFlat,
        IconStyle::Square | IconStyle::GlyphGrad => IconStyle::GlyphGrad,
    };
    preview_image(size, !theme::is_light(), style, active_accent_override())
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
            // Negative height creates a top-down DIB so row 0 matches our pixel buffer.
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
        // Zeroed 1-bpp AND mask lets Windows DWM composite strictly using the 32-bit alpha channel.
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
    fn borderless_square_and_glyphs_render_expected_alpha() {
        for style in [IconStyle::Square, IconStyle::GlyphGrad, IconStyle::GlyphFlat] {
            let buf = render_bgra(64, true, style, None);
            assert_eq!(buf.len(), 64 * 64 * 4);
            // Outer top-left corner must be transparent for every style.
            assert_eq!(buf[3], 0, "corner alpha should be 0 for {:?}", style);
            // Center of canvas should hit either the solid glyph or opaque card fill.
            let c = ((32 * 64 + 32) * 4) as usize;
            if style == IconStyle::Square {
                assert_eq!(buf[c + 3], 255);
            }
        }
        // Borderless square must not have a bright violet border pixel near its left middle edge.
        let sq = render_bgra(128, true, IconStyle::Square, None);
        let edge = ((64 * 128 + 2) * 4) as usize;
        assert_eq!(sq[edge + 3], 255);
        assert!(sq[edge] < 32 && sq[edge + 1] < 32 && sq[edge + 2] < 32, "square edge should be borderless black");
        // Glyph-only must have transparent background inside the rounded box margin too.
        let gl = render_bgra(128, true, IconStyle::GlyphGrad, None);
        assert_eq!(gl[edge + 3], 0, "glyph-only margin must stay transparent");
        // At least one pixel in the glyph must be opaque violet.
        assert!(gl.chunks_exact(4).any(|p| p[3] == 255 && p[0] > 100));
    }

    #[test]
    fn fixed_and_accent_palettes_differ_cleanly() {
        let violet_dark = palette(true, None);
        assert_eq!(violet_dark.bg_top, 0x09070F);
        assert_eq!(violet_dark.glyph_flat, VIOLET_DARK_FLAT);
        let emerald_dark = palette(true, Some(0x34D399));
        assert_ne!(emerald_dark.glyph_flat, violet_dark.glyph_flat);
        let violet_light = palette(false, None);
        assert_eq!(violet_light.bg_top, 0xFFFFFF);
        assert_eq!(violet_light.glyph_flat, VIOLET_LIGHT_FLAT);
    }

    #[test]
    fn presets_and_legacy_round_pref_map_cleanly() {
        assert_eq!(PRESETS.len(), 6);
        assert_eq!(IconStyle::from_pref("round"), IconStyle::Square);
        configure("", "round", false);
        assert_eq!(active_mode(), IconMode::Auto);
        assert_eq!(active_style(), IconStyle::Square);
        assert!(!uses_fixed_accent());
        configure("light", "glyph_flat", true);
        assert_eq!(active_mode(), IconMode::Light);
        assert_eq!(active_style(), IconStyle::GlyphFlat);
        assert!(uses_fixed_accent());
        assert!(!resolved_is_dark());
        configure("dark", "glyph", true);
        assert_eq!(active_style(), IconStyle::GlyphGrad);
        assert!(resolved_is_dark());
    }
}

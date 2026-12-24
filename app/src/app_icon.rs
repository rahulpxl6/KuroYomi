//! Dynamic Nano+ app icon renderer (`True Black` dark & `Crisp Pearl` light, `Square` & `Round`).
//!
//! Renders crisp BGRA bitmaps from a single embedded `読` alpha mask so the sidebar brand mark,
//! About hero card, App Lock emblem, Appearance preview cards, and the live Windows window/taskbar
//! icon (`WM_SETICON`) all stay pixel-accurate and switch instantaneously without restarting.

use crate::theme;
use gpui::RenderImage;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

const GLYPH_MASK_PNG: &[u8] = include_bytes!("../assets/icons/yomi_glyph_mask.png");

/// Default signature Violet palette matching `#27`/`#31` (True Black) and `#34`/`#38` (Crisp Pearl).
pub const VIOLET_DARK_BORDER: u32 = 0x7256C4;
pub const VIOLET_DARK_GLYPH_TOP: u32 = 0xC4B5FD;
pub const VIOLET_DARK_GLYPH_BOT: u32 = 0x7C3AED;
pub const VIOLET_LIGHT_BORDER: u32 = 0xA78BFA;
pub const VIOLET_LIGHT_GLYPH_TOP: u32 = 0x6D28D9;
pub const VIOLET_LIGHT_GLYPH_BOT: u32 = 0x3B0764;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconShape {
    Square,
    Round,
}

impl IconShape {
    pub fn from_pref(s: &str) -> Self {
        match s {
            "round" => Self::Round,
            _ => Self::Square,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Square => "",
            Self::Round => "round",
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Square => 0,
            Self::Round => 1,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Round,
            _ => Self::Square,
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
}

/// The 4 user-selected icon presets shown in Settings -> Appearance -> App icon.
pub const PRESETS: &[(IconMode, IconShape, &str, &str)] = &[
    (IconMode::Dark, IconShape::Square, "True Black", "Dark · Square"),
    (IconMode::Dark, IconShape::Round, "True Black", "Dark · Round"),
    (IconMode::Light, IconShape::Square, "Crisp Pearl", "Light · Square"),
    (IconMode::Light, IconShape::Round, "Crisp Pearl", "Light · Round"),
];

static MODE: AtomicU8 = AtomicU8::new(0);
static SHAPE: AtomicU8 = AtomicU8::new(0);
static FIXED_ACCENT: AtomicBool = AtomicBool::new(false);

static GLYPH_MASK: OnceLock<(u32, u32, Vec<u8>)> = OnceLock::new();
type CacheKey = (u32, bool, IconShape, Option<u32>);
static IMG_CACHE: LazyLock<Mutex<HashMap<CacheKey, Arc<RenderImage>>>> = LazyLock::new(Mutex::default);

pub fn configure(mode: &str, shape: &str, fixed_accent: bool) {
    MODE.store(IconMode::from_pref(mode).as_u8(), Ordering::Relaxed);
    SHAPE.store(IconShape::from_pref(shape).as_u8(), Ordering::Relaxed);
    FIXED_ACCENT.store(fixed_accent, Ordering::Relaxed);
}

pub fn active_mode() -> IconMode {
    IconMode::from_u8(MODE.load(Ordering::Relaxed))
}

pub fn active_shape() -> IconShape {
    IconShape::from_u8(SHAPE.load(Ordering::Relaxed))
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
        },
        (false, None) => IconPalette {
            bg_top: 0xFFFFFF,
            bg_bot: 0xF3EFFF,
            border: VIOLET_LIGHT_BORDER,
            glyph_top: VIOLET_LIGHT_GLYPH_TOP,
            glyph_bot: VIOLET_LIGHT_GLYPH_BOT,
        },
        (true, Some(accent)) => {
            // Preserve true-black AMOLED richness with a whisper of the active accent.
            let border = theme::darken(accent, 0.25);
            IconPalette {
                bg_top: theme::mix(0x09080B, accent, 0.04),
                bg_bot: 0x020204,
                border,
                glyph_top: theme::lighten(accent, 0.28),
                glyph_bot: theme::darken(accent, 0.26),
            }
        }
        (false, Some(accent)) => {
            // Preserve airy Crisp Pearl light surface with a vivid rim and high-contrast glyph.
            IconPalette {
                bg_top: 0xFFFFFF,
                bg_bot: theme::mix(0xFFFFFF, accent, 0.08),
                border: theme::lighten(accent, 0.20),
                glyph_top: theme::darken(accent, 0.20),
                glyph_bot: theme::darken(accent, 0.52),
            }
        }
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
pub fn render_bgra(size: u32, is_dark: bool, shape: IconShape, accent_override: Option<u32>) -> Vec<u8> {
    let size = size.max(8);
    let pal = palette(is_dark, accent_override);
    let bg_t = rgb_f(pal.bg_top);
    let bg_b = rgb_f(pal.bg_bot);
    let bdr = rgb_f(pal.border);
    let gl_t = rgb_f(pal.glyph_top);
    let gl_b = rgb_f(pal.glyph_bot);
    let mask = glyph_mask();

    let s = size as f32;
    let half = s * 0.5;
    let border_w = match shape {
        IconShape::Square => (24.0 / 1024.0 * s).max(1.25),
        IconShape::Round => (26.0 / 1024.0 * s).max(1.25),
    };
    let radius = 236.0 / 1024.0 * s;
    let glyph_scale = match shape {
        IconShape::Square => 1.0,
        IconShape::Round => 510.0 / 600.0,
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
            let dx = (x as f32 + 0.5) - half;
            let dist = match shape {
                IconShape::Square => sdf_rounded_box(dx, dy, half - 0.5, radius),
                IconShape::Round => (dx * dx + dy * dy).sqrt() - (half - 0.5),
            };
            let shape_a = (0.5 - dist).clamp(0.0, 1.0);
            if shape_a <= 0.001 {
                continue;
            }
            // Crisp border hugging the inside edge of the outer SDF.
            let bdr_a = (dist + border_w + 0.5).clamp(0.0, 1.0);
            let mut rgb = lerp3(bg_c, bdr, bdr_a);

            let mu = (vx - 0.5) / glyph_scale + 0.5;
            let g_a = sample_mask(mask, mu, mv);
            if g_a > 0.001 {
                rgb = lerp3(rgb, gl_c, g_a);
            }

            let idx = ((y * size + x) * 4) as usize;
            out[idx] = rgb[2].round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = rgb[1].round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = rgb[0].round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (shape_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Returns a cached GPUI `RenderImage` for a specific icon variant and size.
pub fn preview_image(size: u32, is_dark: bool, shape: IconShape, accent_override: Option<u32>) -> Arc<RenderImage> {
    let key = (size, is_dark, shape, accent_override);
    if let Ok(map) = IMG_CACHE.lock()
        && let Some(img) = map.get(&key)
    {
        return img.clone();
    }
    let bytes = render_bgra(size, is_dark, shape, accent_override);
    let buf = image::RgbaImage::from_raw(size, size, bytes).expect("exact BGRA buffer length");
    let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    if let Ok(mut map) = IMG_CACHE.lock() {
        if map.len() > 48 {
            map.clear();
        }
        map.insert(key, img.clone());
    }
    img
}

/// Returns the cached GPUI `RenderImage` for the currently active app icon setting.
pub fn active_image(size: u32) -> Arc<RenderImage> {
    preview_image(size, resolved_is_dark(), active_shape(), active_accent_override())
}

#[cfg(windows)]
static LIVE_ICONS: LazyLock<Mutex<(isize, isize)>> = LazyLock::new(Mutex::default);

/// Updates the live Win32 window titlebar, Alt+Tab, and taskbar button icon (`WM_SETICON`).
pub fn apply_to_window(window: &gpui::Window) {
    #[cfg(windows)]
    {
        let Some(raw_hwnd) = crate::security::window_hwnd(window) else { return };
        let is_dark = resolved_is_dark();
        let shape = active_shape();
        let accent = active_accent_override();
        let big = make_hicon(256, is_dark, shape, accent);
        let small = make_hicon(32, is_dark, shape, accent);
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
fn make_hicon(size: u32, is_dark: bool, shape: IconShape, accent: Option<u32>) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

    let pixels = render_bgra(size, is_dark, shape, accent);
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
    fn round_and_square_render_transparent_corners_and_opaque_center() {
        for shape in [IconShape::Square, IconShape::Round] {
            let buf = render_bgra(64, true, shape, None);
            assert_eq!(buf.len(), 64 * 64 * 4);
            // Outer top-left corner must be transparent.
            assert_eq!(buf[3], 0, "corner alpha should be 0 for {:?}", shape);
            // Center pixel must be opaque and non-black (glyph).
            let c = ((32 * 64 + 32) * 4) as usize;
            assert_eq!(buf[c + 3], 255);
            assert!(buf[c] > 0 || buf[c + 1] > 0 || buf[c + 2] > 0);
        }
    }

    #[test]
    fn fixed_and_accent_palettes_differ_cleanly() {
        let violet_dark = palette(true, None);
        assert_eq!(violet_dark.bg_top, 0x09070F);
        assert_eq!(violet_dark.border, VIOLET_DARK_BORDER);
        let emerald_dark = palette(true, Some(0x34D399));
        assert_ne!(emerald_dark.border, violet_dark.border);
        let violet_light = palette(false, None);
        assert_eq!(violet_light.bg_top, 0xFFFFFF);
        assert_eq!(violet_light.border, VIOLET_LIGHT_BORDER);
    }

    #[test]
    fn presets_cover_all_four_selected_icons() {
        assert_eq!(PRESETS.len(), 4);
        configure("", "round", false);
        assert_eq!(active_mode(), IconMode::Auto);
        assert_eq!(active_shape(), IconShape::Round);
        assert!(!uses_fixed_accent());
        configure("light", "", true);
        assert_eq!(active_mode(), IconMode::Light);
        assert_eq!(active_shape(), IconShape::Square);
        assert!(uses_fixed_accent());
        assert!(!resolved_is_dark());
    }
}

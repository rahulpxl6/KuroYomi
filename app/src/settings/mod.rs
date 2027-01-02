use crate::input::{InputEvent, TextInput};
use crate::sidebar::{grip, ja};
use crate::store::{Store, SyncStatus};
use crate::ui::{self, ButtonTone};
use crate::{fonts, theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Context, DragMoveEvent, Entity, EventEmitter,
    FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Task, Window, div, img, prelude::FluentBuilder, rgb,
    uniform_list,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod pages;
mod primitives;
pub(crate) mod schema;
mod storage;

use primitives::*;
pub(crate) use primitives::{NoteTone, classify_note_tone};

pub enum SettingsEvent {
    ClearCovers,
    ApplyNetwork,
    OpenExtensions,
    OpenShortcuts,
    ApplyAppIcon,
    ResetBrowserOnly,
    LockApp,
    ClearHostCookies,
    Toast { message: String, is_error: bool },
}

impl EventEmitter<SettingsEvent> for Settings {}

const PAD: f32 = ui::PAGE_PAD;
const RAIL_W: f32 = 256.;
const ROW_H: f32 = 44.;
const SLIDE_MS: u64 = 220;
const INPUT_DEBOUNCE: Duration = Duration::from_millis(450);
const CLEARED_RESET: Duration = Duration::from_secs(3);
const CAT_UNDO_FOR: Duration = Duration::from_secs(8);
const HIGHLIGHT_FOR: Duration = Duration::from_millis(2100);

static FALLBACK_RNG_SEQ: AtomicU32 = AtomicU32::new(1);

fn normalize_zoom_start(pref: &str) -> &str {
    if pref == "fit" { "" } else { pref }
}

fn is_violet_accent(theme_id: &str, accent_id: &str) -> bool {
    accent_id == crate::app_icon::VIOLET_ACCENT_ID
        || (accent_id.is_empty() && matches!(theme_id, "" | "nano" | "kuro" | "yomi"))
}

fn pick_different_combo(
    cur_style: usize,
    cur_glyph: usize,
    styles: usize,
    glyphs: usize,
    seed: u32,
) -> (usize, usize) {
    let total = styles.saturating_mul(glyphs);
    if total <= 1 {
        return (0, 0);
    }
    let cur = (cur_style.min(styles - 1)) * glyphs + cur_glyph.min(glyphs - 1);
    let step = (seed as usize) % (total - 1);
    let next = if step >= cur { step + 1 } else { step };
    (next / glyphs, next % glyphs)
}

fn fallback_random_seed(cur_style: usize, cur_glyph: usize) -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let seq = FALLBACK_RNG_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ std::process::id().rotate_left(11) ^ seq.wrapping_mul(0x9E37_79B9);
    x ^= ((cur_style as u32) << 8) ^ (cur_glyph as u32);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^ (x >> 15)
}

fn doh_provider_label(key: &str) -> &'static str {
    match key {
        "cloudflare" => "Cloudflare",
        "google" => "Google",
        "quad9" => "Quad9",
        "adguard" => "AdGuard",
        "custom" => "Custom",
        _ => "Off",
    }
}

fn custom_doh_note(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        "Enter a custom DoH endpoint URL (e.g. https://dns.example.com/dns-query).".into()
    } else if trimmed.len() < 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        "Custom DoH requires https:// — non-HTTPS URLs are ignored and fall back to the OS resolver.".into()
    } else {
        "DoH set to Custom (applied live).".into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::settings) enum PendingSecurityAction {
    SetPin(String),
    RemovePin,
    SetAppLockEnabled(bool),
    SetAppLockHello(bool),
}

impl PendingSecurityAction {
    fn label(&self) -> &'static str {
        match self {
            Self::SetPin(_) => "update your Privacy PIN",
            Self::RemovePin => "remove your Privacy PIN",
            Self::SetAppLockEnabled(false) => "disable App Lock on launch",
            Self::SetAppLockEnabled(true) => "enable App Lock on launch",
            Self::SetAppLockHello(false) => "disable Windows Hello unlock",
            Self::SetAppLockHello(true) => "enable Windows Hello unlock",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings) enum RestoreOrigin {
    Local,
    WebDav,
    GoogleDrive,
}

#[derive(Default)]
struct PendingInputs {
    sync_host: bool,
    sync_key: bool,
    solver: bool,
    ua: bool,
    discord_id: bool,
    tag_sort: bool,
    webdav_url: bool,
    webdav_user: bool,
    webdav_pass: bool,
    cbz_pw: bool,
    gdrive_token: bool,
    sh_url: bool,
    sh_user: bool,
    sh_key: bool,
    doh_url: bool,
    proxy: bool,
    ds_proxy: bool,
    md_rt: bool,
}

impl PendingInputs {
    fn any(&self) -> bool {
        self.sync_host
            || self.sync_key
            || self.solver
            || self.ua
            || self.discord_id
            || self.tag_sort
            || self.webdav_url
            || self.webdav_user
            || self.webdav_pass
            || self.cbz_pw
            || self.gdrive_token
            || self.sh_url
            || self.sh_user
            || self.sh_key
            || self.doh_url
            || self.proxy
            || self.ds_proxy
            || self.md_rt
    }
}

struct CancelFlagOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CancelFlagOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Komikku-aligned 11-category Settings IA adapted for KuroYomi on Windows desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    Appearance,
    Library,
    Reader,
    Downloads,
    Tracking,
    Connections,
    Browse,
    DataStorage,
    Security,
    Advanced,
    About,
}

impl SettingsPage {
    #[cfg(test)]
    pub const ALL: [SettingsPage; 11] = [
        Self::Appearance,
        Self::Library,
        Self::Reader,
        Self::Downloads,
        Self::Tracking,
        Self::Connections,
        Self::Browse,
        Self::DataStorage,
        Self::Security,
        Self::Advanced,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Library => "Library",
            Self::Reader => "Reader",
            Self::Downloads => "Downloads",
            Self::Tracking => "Tracking",
            Self::Connections => "Connections",
            Self::Browse => "Browse",
            Self::DataStorage => "Data & storage",
            Self::Security => "Security & privacy",
            Self::Advanced => "Advanced",
            Self::About => "About",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Theme, accents, dates, fonts",
            Self::Library => "Startup, categories, updates",
            Self::Reader => "Reading mode, display, controls",
            Self::Downloads => "Folder, format, auto-download",
            Self::Tracking => "Trackers, sync, self-hosted",
            Self::Connections => "Discord RPC, SyncYomi",
            Self::Browse => "Local source, extensions, NSFW",
            Self::DataStorage => "Backups, cloud sync, caches",
            Self::Security => "App lock, Windows Hello, privacy",
            Self::Advanced => "Network, DoH, logs, repair",
            Self::About => "Version, updates, shortcuts",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Appearance => "Themes, accent colors, series page layout, timestamps, and fonts.",
            Self::Library => "Startup view, cover badges, categories and global update rules.",
            Self::Reader => "Default reading mode, image scaling, tap zones, controls and OCR.",
            Self::Downloads => "Download location, CBZ format, concurrency and automatic cleanup.",
            Self::Tracking => "External manga trackers, self-hosted connection test preview and source auth.",
            Self::Connections => "Local Discord Rich Presence and SyncYomi cross-device sync.",
            Self::Browse => "Local source folder, extension memory, sideload trust and NSFW filters.",
            Self::DataStorage => "Disk usage, caches, local/cloud backups and library exports.",
            Self::Security => "App Lock, Privacy PIN, Windows Hello, Incognito and cookie cleanup.",
            Self::Advanced => "Cloudflare solver, DoH, Data Saver, diagnostics and repair tools.",
            Self::About => "Build details, automatic updates, open-source license and shortcuts.",
        }
    }

    pub fn kanji(self) -> &'static str {
        match self {
            Self::Appearance => "外観",
            Self::Library => "書庫",
            Self::Reader => "読書",
            Self::Downloads => "保存",
            Self::Tracking => "記録",
            Self::Connections => "連携",
            Self::Browse => "探索",
            Self::DataStorage => "記憶",
            Self::Security => "保護",
            Self::Advanced => "詳細",
            Self::About => "情報",
        }
    }

    fn key(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeFilter {
    All,
    Dark,
    Light,
}

fn version_subtitle() -> String {
    match crate::update::current() {
        Some(v) => format!("{} {v}", ui::APP_NAME),
        None => format!("{} dev · v{}", ui::APP_NAME, env!("CARGO_PKG_VERSION")),
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings) enum DesignNoteTone {
    Info,
    Warn,
    Error,
}

struct DraggedCategory(i64);

struct CategoryDragPreview(SharedString, Rc<Cell<f32>>);

impl Render for CategoryDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let w = self.1.get();
        let d = crate::design::resolved();
        ui::apply_overlay_rim_stateful(
            div()
                .w(if w > 0. { gpui::px(w) } else { u(480.) })
                .h(u(ROW_H))
                .px(u(12.))
                .flex()
                .items_center()
                .gap(u(12.))
                .rounded(u(d.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .font_family(fonts::sans())
                .text_size(u(14.))
                .text_color(rgb(theme::text()))
                .child(grip(1.))
                .child(self.0.clone()),
            &d,
        )
        .with_animation(
            "category-lift",
            Animation::new(Duration::from_millis(140)).with_easing(gpui::ease_out_quint()),
            |d, t| d.opacity(0.6 + 0.4 * t),
        )
    }
}

struct CatDrag {
    from: usize,
    over: usize,
    slots: Vec<(f32, f32)>,
    since: Instant,
}

/// Where every row should sit, in rows from its resting place, while `from` is held over `over`.
fn slide_targets(n: usize, from: usize, over: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            if i == from {
                over as f32 - from as f32
            } else if from < over && i > from && i <= over {
                -1.
            } else if from > over && i >= over && i < from {
                1.
            } else {
                0.
            }
        })
        .collect()
}

pub struct Settings {
    store: Entity<Store>,
    page: SettingsPage,
    last_page: Option<SettingsPage>,
    theme_filter: ThemeFilter,
    search: Entity<TextInput>,
    search_query: String,
    covers_cleared: bool,
    pages_cleared: bool,
    sync_host: Entity<TextInput>,
    sync_key: Entity<TextInput>,
    solver: Entity<TextInput>,
    ua_input: Entity<TextInput>,
    discord_id_input: Entity<TextInput>,
    tag_sort_input: Entity<TextInput>,
    webdav_url: Entity<TextInput>,
    webdav_user: Entity<TextInput>,
    webdav_pass: Entity<TextInput>,
    webdav_note: String,
    export_note: String,
    diag_note: String,
    maint_note: String,
    confirm_maint: Option<&'static str>,
    confirm_del_cat: Option<i64>,
    confirm_del_theme: Option<String>,
    confirm_design_reset: bool,
    confirm_design_presets_reset: bool,
    confirm_secret: Option<String>,
    confirm_bucket: Option<storage::StorageBucket>,
    confirm_task: Option<Task<()>>,
    revoke_armed: Option<String>,
    cat_undo: Option<crate::store::CategoryUndo>,
    cat_undo_seq: u64,
    cat_undo_task: Option<Task<()>>,
    new_category: Entity<TextInput>,
    editing_cat: Option<i64>,
    rename_cat: Entity<TextInput>,
    disk_usage: Option<storage::StorageSnapshot>,
    disk_loading: bool,
    disk_dir: String,
    disk_note: String,
    signing_in: Option<i64>,
    signin_cancel: Option<CancelFlagOnDrop>,
    track_note: String,
    login_open: Option<i64>,
    login_user: Entity<TextInput>,
    login_pass: Entity<TextInput>,
    confirm_sign_out: Option<i64>,
    confirm_md_clear: bool,
    backup_note: String,
    font_open: Option<usize>,
    font_files: Vec<String>,
    font_matches: Vec<&'static str>,
    font_search: Entity<TextInput>,
    downloading: Vec<&'static str>,
    font_failed: Option<(usize, &'static str, String)>,
    cat_drag: Option<CatDrag>,
    cat_moves: usize,
    cat_w: Rc<Cell<f32>>,
    custom_open: bool,
    custom_name: Entity<TextInput>,
    custom_bg: Entity<TextInput>,
    custom_surface: Entity<TextInput>,
    custom_accent: Entity<TextInput>,
    custom_import: Entity<TextInput>,
    custom_light: bool,
    custom_note: String,
    design_studio_open: bool,
    design_group: crate::design::FamilyGroup,
    design_show_all: bool,
    design_expanded_families: std::collections::HashSet<crate::design::Family>,
    start_on_open: bool,
    start_on_search: Entity<TextInput>,
    start_on_scroll: gpui::ScrollHandle,
    design_undo_spec: Option<crate::design::DesignSpec>,
    design_undo_presets: Option<String>,
    design_preview_palette: &'static str,
    design_search: Entity<TextInput>,
    design_search_query: String,
    design_import_open: bool,
    design_coming_soon_open: bool,
    design_import: Entity<TextInput>,
    design_preset_name: Entity<TextInput>,
    design_preset_rename_id: Option<String>,
    design_preset_rename_input: Entity<TextInput>,
    confirm_design_preset_delete: Option<String>,
    design_note: String,
    design_note_tone: DesignNoteTone,
    design_note_is_import: bool,
    pin_input: Entity<TextInput>,
    pin_note: String,
    reauth_action: Option<PendingSecurityAction>,
    reauth_pin: Entity<TextInput>,
    reauth_note: String,
    reauth_busy: bool,
    reauth_gen: u64,
    pre_restore_backup: Option<(std::path::PathBuf, RestoreOrigin)>,
    restore_undo_task: Option<Task<()>>,
    hello_status: Option<crate::security::HelloAvailability>,
    hello_note: String,
    cbz_pw_input: Entity<TextInput>,
    dl_note: String,
    gdrive_token_input: Entity<TextInput>,
    gdrive_note: String,
    sh_url_input: Entity<TextInput>,
    sh_user_input: Entity<TextInput>,
    sh_key_input: Entity<TextInput>,
    sh_note: String,
    doh_url_input: Entity<TextInput>,
    proxy_input: Entity<TextInput>,
    ds_proxy_input: Entity<TextInput>,
    doh_note: String,
    ds_note: String,
    proxy_note: String,
    secret_note: String,
    json_note: String,
    md_rt_input: Entity<TextInput>,
    last_md_rt: String,
    md_note: String,
    cookie_note: String,
    clearing_cookies: bool,
    qr_open: bool,
    qr_import_input: Entity<TextInput>,
    qr_note: String,
    qr_copied: Option<&'static str>,
    qr_cache: Option<(String, std::sync::Arc<gpui::RenderImage>)>,
    auto_backup_note: String,
    update_installing: bool,
    update_install_note: String,
    pending: PendingInputs,
    debounce_task: Option<Task<()>>,
    covers_cleared_task: Option<Task<()>>,
    pages_cleared_task: Option<Task<()>>,
    disk_task: Option<Task<()>>,
    storage_clear_task: Option<Task<()>>,
    clearing_bucket: Option<storage::StorageBucket>,
    signin_task: Option<Task<()>>,
    backup_task: Option<Task<()>>,
    export_task: Option<Task<()>>,
    picker_task: Option<Task<()>>,
    font_tasks: HashMap<&'static str, Task<()>>,
    qr_copy_task: Option<Task<()>>,
    sh_test_task: Option<Task<()>>,
    md_renew_task: Option<Task<()>>,
    abk_task: Option<Task<()>>,
    webdav_task: Option<Task<()>>,
    gdrive_task: Option<Task<()>>,
    hello_check_task: Option<Task<()>>,
    hello_test_task: Option<Task<()>>,
    diag_task: Option<Task<()>>,
    update_task: Option<Task<()>>,
    quit_task: Option<Task<()>>,
    highlight_row: Option<(&'static str, u64)>,
    highlight_seq: u64,
    highlight_task: Option<Task<()>>,
    pending_scroll: Rc<Cell<Option<(&'static str, u8)>>>,
    scroll: gpui::ScrollHandle,
    rail_scroll: gpui::ScrollHandle,
    font_scroll: gpui::UniformListScrollHandle,
}

impl Settings {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this, store, cx| {
            let sync_if_idle = |input: &Entity<TextInput>, pending: bool, desired: &str, cx: &mut Context<Settings>| {
                if !pending && !input.read(cx).is_composing() && input.read(cx).text != desired {
                    let owned = desired.to_string();
                    input.update(cx, |i, cx| i.set_text(owned, cx));
                }
            };
            let (cfg_host, cfg_key, solver_url, p) = {
                let s = store.read(cx);
                let cfg = s.sync_config();
                (cfg.host.clone(), cfg.key.clone(), s.solver_url().to_string(), s.prefs().clone())
            };
            sync_if_idle(&this.sync_host, this.pending.sync_host, &cfg_host, cx);
            sync_if_idle(&this.sync_key, this.pending.sync_key, &cfg_key, cx);
            sync_if_idle(&this.solver, this.pending.solver, &solver_url, cx);
            sync_if_idle(&this.ua_input, this.pending.ua, &p.custom_user_agent, cx);
            sync_if_idle(&this.discord_id_input, this.pending.discord_id, &p.discord_client_id, cx);
            sync_if_idle(&this.tag_sort_input, this.pending.tag_sort, &p.tag_sort_tags, cx);
            sync_if_idle(&this.webdav_url, this.pending.webdav_url, &p.webdav_url, cx);
            sync_if_idle(&this.webdav_user, this.pending.webdav_user, &p.webdav_user, cx);
            sync_if_idle(&this.webdav_pass, this.pending.webdav_pass, &p.webdav_pass, cx);
            sync_if_idle(&this.cbz_pw_input, this.pending.cbz_pw, &p.cbz_password, cx);
            sync_if_idle(&this.gdrive_token_input, this.pending.gdrive_token, &p.gdrive_token, cx);
            sync_if_idle(&this.sh_url_input, this.pending.sh_url, &p.self_hosted_url, cx);
            sync_if_idle(&this.sh_user_input, this.pending.sh_user, &p.self_hosted_user, cx);
            sync_if_idle(&this.sh_key_input, this.pending.sh_key, &p.self_hosted_key, cx);
            sync_if_idle(&this.doh_url_input, this.pending.doh_url, &p.doh_url, cx);
            sync_if_idle(&this.proxy_input, this.pending.proxy, &p.proxy_url, cx);
            sync_if_idle(&this.ds_proxy_input, this.pending.ds_proxy, &p.data_saver_proxy, cx);
            if p.mangadex_refresh_token != this.last_md_rt && !this.pending.md_rt {
                if this.md_rt_input.read(cx).text == p.mangadex_refresh_token {
                    this.last_md_rt = p.mangadex_refresh_token;
                } else if !this.md_rt_input.read(cx).is_composing() {
                    this.last_md_rt = p.mangadex_refresh_token.clone();
                    this.md_rt_input.update(cx, |i, cx| i.set_text(p.mangadex_refresh_token, cx));
                }
            }
            cx.notify();
        }).detach();
        let plain = |placeholder: &str, text: &str, cx: &mut Context<Self>| {
            let (placeholder, text) = (placeholder.to_string(), text.to_string());
            cx.new(|cx| {
                let mut t = TextInput::new(placeholder, cx);
                t.text = text;
                t.icon = false;
                t
            })
        };
        let sync_field = |placeholder: &str, text: &str, cx: &mut Context<Self>| {
            let input = plain(placeholder, text, cx);
            cx.subscribe(&input, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Submit => this.sync_now(cx),
                InputEvent::Blur => this.flush_pending_inputs(cx),
            }).detach();
            input
        };
        let cfg = store.read(cx).sync_config().clone();
        let sync_host = sync_field("http://your-server:8282", &cfg.host, cx);
        let sync_key = sync_field("Enter API key", &cfg.key, cx);
        sync_key.update(cx, |i, _| i.secret = true);
        cx.observe(&sync_host, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.sync_host = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.observe(&sync_key, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.sync_key = true;
            this.schedule_input_flush(cx);
        }).detach();

        let url = store.read(cx).solver_url().to_string();
        let solver = plain("Optional, e.g. http://your-server:8191", &url, cx);
        cx.observe(&solver, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.solver = true;
            this.schedule_input_flush(cx);
        })
        .detach();
        cx.subscribe(&solver, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let p_init = store.read(cx).prefs().clone();
        let ua_input = plain("Optional custom User-Agent string", &p_init.custom_user_agent, cx);
        cx.observe(&ua_input, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.ua = true;
            this.schedule_input_flush(cx);
        })
        .detach();
        cx.subscribe(&ua_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let discord_id_input = plain("Optional Discord Application ID (no token)", &p_init.discord_client_id, cx);
        cx.observe(&discord_id_input, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.discord_id = true;
            this.schedule_input_flush(cx);
        })
        .detach();
        cx.subscribe(&discord_id_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let tag_sort_input = plain("e.g. Manhwa, Action, Fantasy", &p_init.tag_sort_tags, cx);
        cx.observe(&tag_sort_input, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            this.pending.tag_sort = true;
            this.schedule_input_flush(cx);
        })
        .detach();
        cx.subscribe(&tag_sort_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let webdav_url = plain("https://dav.example.com/backups/", &p_init.webdav_url, cx);
        let webdav_user = plain("Username (optional)", &p_init.webdav_user, cx);
        let webdav_pass = plain("Password (optional)", &p_init.webdav_pass, cx);
        webdav_pass.update(cx, |i, _| i.secret = true);
        cx.observe(&webdav_url, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.webdav_url = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.observe(&webdav_user, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.webdav_user = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.observe(&webdav_pass, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.webdav_pass = true;
            this.schedule_input_flush(cx);
        }).detach();
        for input in [&webdav_url, &webdav_user, &webdav_pass] {
            cx.subscribe(input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();
        }

        let new_category = plain("New category name", "", cx);
        cx.subscribe(&new_category, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.add_category(cx); }
        }).detach();
        let rename_cat = plain("Category name", "", cx);
        rename_cat.update(cx, |i, _| {
            i.compact = true;
            i.clear_on_escape = false;
        });
        cx.subscribe(&rename_cat, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.commit_rename_category(cx); }
        }).detach();

        let login_user = plain("Username", "", cx);
        let login_pass = plain("Password", "", cx);
        login_pass.update(cx, |i, _| i.secret = true);
        for input in [&login_user, &login_pass] {
            cx.subscribe(input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) { this.password_sign_in(cx); }
            }).detach();
        }

        let font_search = plain("Search Google Fonts", "", cx);
        cx.observe(&font_search, |this, _, cx| this.filter_fonts(cx)).detach();

        let custom_name = plain("Theme name", "Midnight", cx);
        let start_on_search = plain("Search startup page…", "", cx);
        start_on_search.update(cx, |i, _| i.compact = true);
        cx.observe(&start_on_search, |_, _, cx| cx.notify()).detach();
        let custom_bg = plain("#10141E", "#10141E", cx);
        let custom_surface = plain("#192030", "#192030", cx);
        let custom_accent = plain("#4C9BFF", "#4C9BFF", cx);
        let custom_import = plain("Paste theme JSON…", "", cx);
        for input in [&custom_name, &custom_bg, &custom_surface, &custom_accent] {
            cx.subscribe(input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) { this.create_custom_theme(cx); }
            }).detach();
            cx.observe(input, |_, _, cx| cx.notify()).detach();
        }
        cx.subscribe(&custom_import, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.import_custom_theme(cx); }
        }).detach();

        let design_search = cx.new(|cx| {
            let mut t = TextInput::new("Search styles, presets, edges, or options…", cx);
            t.compact = true;
            t
        });
        cx.observe(&design_search, |this, input, cx| {
            let q = input.read(cx).text.trim().to_lowercase();
            if q != this.design_search_query {
                this.design_search_query = q;
                this.clear_design_preset_rename(cx);
                cx.notify();
            }
        })
        .detach();
        let design_import = plain("Paste style code…", "", cx);
        cx.subscribe(&design_import, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                let raw = this.design_import.read(cx).text.clone();
                this.import_design_json(&raw, cx);
            }
        })
        .detach();
        let design_preset_name = plain("Preset name (e.g. Late Night)…", "", cx);
        design_preset_name.update(cx, |i, _| i.compact = true);
        cx.subscribe(&design_preset_name, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.save_current_design_preset(cx);
            }
        })
        .detach();
        let design_preset_rename_input = plain("Rename preset…", "", cx);
        design_preset_rename_input.update(cx, |i, _| {
            i.compact = true;
            i.clear_on_escape = false;
        });
        cx.subscribe(&design_preset_rename_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                this.commit_rename_design_preset(cx);
            }
        })
        .detach();

        let pin_input = plain("Enter PIN", "", cx);
        pin_input.update(cx, |i, _| {
            i.set_secret(true);
            i.set_sensitive(true);
        });
        cx.subscribe(&pin_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.set_pin(cx); }
        }).detach();

        let reauth_pin = plain("Current PIN", "", cx);
        reauth_pin.update(cx, |i, _| {
            i.set_secret(true);
            i.set_sensitive(true);
        });
        cx.subscribe(&reauth_pin, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.verify_reauth_with_pin(cx); }
        }).detach();

        let cbz_pw_input = plain("Optional CBZ AES-256 password", &p_init.cbz_password, cx);
        cbz_pw_input.update(cx, |i, _| i.secret = true);
        cx.observe(&cbz_pw_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.cbz_pw = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&cbz_pw_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let gdrive_token_input = plain("Google Drive access token (appData scope)", &p_init.gdrive_token, cx);
        gdrive_token_input.update(cx, |i, _| i.secret = true);
        cx.observe(&gdrive_token_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.gdrive_token = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&gdrive_token_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let sh_url_input = plain("https://komga.example.com", &p_init.self_hosted_url, cx);
        let sh_user_input = plain("Username (optional)", &p_init.self_hosted_user, cx);
        let sh_key_input = plain("API key / password / token", &p_init.self_hosted_key, cx);
        sh_key_input.update(cx, |i, _| i.secret = true);
        cx.observe(&sh_url_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.sh_url = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.observe(&sh_user_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.sh_user = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.observe(&sh_key_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.sh_key = true;
            this.schedule_input_flush(cx);
        }).detach();
        for input in [&sh_url_input, &sh_user_input, &sh_key_input] {
            cx.subscribe(input, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Submit => this.test_self_hosted(cx),
                InputEvent::Blur => this.flush_pending_inputs(cx),
            }).detach();
        }

        let doh_url_input = plain("https://dns.example.com/dns-query", &p_init.doh_url, cx);
        cx.observe(&doh_url_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.doh_url = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&doh_url_input, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submit => this.apply_doh_network(cx),
            InputEvent::Blur => this.flush_pending_inputs(cx),
        }).detach();

        let proxy_input = plain("http://host:8080 or socks5h://host:1080", &p_init.proxy_url, cx);
        proxy_input.update(cx, |i, _| i.secret = true);
        cx.observe(&proxy_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.proxy = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&proxy_input, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submit => this.apply_proxy_network(cx),
            InputEvent::Blur => this.flush_pending_inputs(cx),
        }).detach();

        let ds_proxy_input = plain("Optional proxy (e.g. https://wsrv.nl/)", &p_init.data_saver_proxy, cx);
        cx.observe(&ds_proxy_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.ds_proxy = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&ds_proxy_input, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submit => this.apply_ds_network(cx),
            InputEvent::Blur => this.flush_pending_inputs(cx),
        }).detach();

        let md_rt_input = plain("Optional MangaDex refresh token", &p_init.mangadex_refresh_token, cx);
        let last_md_rt = p_init.mangadex_refresh_token.clone();
        md_rt_input.update(cx, |i, _| i.secret = true);
        cx.observe(&md_rt_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            this.pending.md_rt = true;
            this.schedule_input_flush(cx);
        }).detach();
        cx.subscribe(&md_rt_input, |this, _, _: &InputEvent, cx| this.flush_pending_inputs(cx)).detach();

        let qr_import_input = plain("Paste pairing JSON or syncyomi:// URI…", "", cx);
        qr_import_input.update(cx, |i, _| i.secret = true);
        cx.subscribe(&qr_import_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) { this.import_sync_pairing(cx); }
        }).detach();

        let search = cx.new(|cx| {
            let mut t = TextInput::new("Search settings…", cx);
            t.compact = true;
            t
        });
        cx.observe(&search, |this, input, cx| {
            let q = input.read(cx).text.trim().to_lowercase();
            if q != this.search_query {
                this.search_query = q;
                this.clear_design_preset_rename(cx);
                cx.notify();
            }
        })
        .detach();

        Settings {
            store,
            page: SettingsPage::Appearance,
            last_page: None,
            theme_filter: ThemeFilter::All,
            search,
            search_query: String::new(),
            covers_cleared: false,
            pages_cleared: false,
            sync_host,
            sync_key,
            solver,
            ua_input,
            discord_id_input,
            tag_sort_input,
            webdav_url,
            webdav_user,
            webdav_pass,
            webdav_note: String::new(),
            export_note: String::new(),
            diag_note: String::new(),
            maint_note: String::new(),
            confirm_maint: None,
            confirm_del_cat: None,
            confirm_del_theme: None,
            confirm_design_reset: false,
            confirm_design_presets_reset: false,
            confirm_secret: None,
            confirm_bucket: None,
            confirm_task: None,
            revoke_armed: None,
            cat_undo: None,
            cat_undo_seq: 0,
            cat_undo_task: None,
            new_category,
            editing_cat: None,
            rename_cat,
            disk_usage: None,
            disk_loading: false,
            disk_dir: String::new(),
            disk_note: String::new(),
            signing_in: None,
            signin_cancel: None,
            track_note: String::new(),
            login_open: None,
            login_user,
            login_pass,
            confirm_sign_out: None,
            confirm_md_clear: false,
            backup_note: String::new(),
            font_open: None,
            font_files: vec![],
            font_matches: vec![],
            font_search,
            downloading: vec![],
            font_failed: None,
            cat_drag: None,
            cat_moves: 0,
            cat_w: Default::default(),
            custom_open: false,
            custom_name,
            custom_bg,
            custom_surface,
            custom_accent,
            custom_import,
            custom_light: false,
            custom_note: String::new(),
            design_studio_open: false,
            design_group: crate::design::FamilyGroup::Foundation,
            design_show_all: false,
            design_expanded_families: Default::default(),
            start_on_open: false,
            start_on_search,
            start_on_scroll: gpui::ScrollHandle::new(),
            design_undo_spec: None,
            design_undo_presets: None,
            design_preview_palette: "",
            design_search,
            design_search_query: String::new(),
            design_import_open: false,
            design_coming_soon_open: false,
            design_import,
            design_preset_name,
            design_preset_rename_id: None,
            design_preset_rename_input,
            confirm_design_preset_delete: None,
            design_note: String::new(),
            design_note_tone: DesignNoteTone::Info,
            design_note_is_import: false,
            pin_input,
            pin_note: String::new(),
            reauth_action: None,
            reauth_pin,
            reauth_note: String::new(),
            reauth_busy: false,
            reauth_gen: 0,
            pre_restore_backup: None,
            restore_undo_task: None,
            hello_status: None,
            hello_note: String::new(),
            cbz_pw_input,
            dl_note: String::new(),
            gdrive_token_input,
            gdrive_note: String::new(),
            sh_url_input,
            sh_user_input,
            sh_key_input,
            sh_note: String::new(),
            doh_url_input,
            proxy_input,
            ds_proxy_input,
            doh_note: String::new(),
            ds_note: String::new(),
            proxy_note: String::new(),
            secret_note: String::new(),
            json_note: String::new(),
            md_rt_input,
            last_md_rt,
            md_note: String::new(),
            cookie_note: String::new(),
            clearing_cookies: false,
            qr_open: false,
            qr_import_input,
            qr_note: String::new(),
            qr_copied: None,
            qr_cache: None,
            auto_backup_note: String::new(),
            update_installing: false,
            update_install_note: String::new(),
            pending: PendingInputs::default(),
            debounce_task: None,
            covers_cleared_task: None,
            pages_cleared_task: None,
            disk_task: None,
            storage_clear_task: None,
            clearing_bucket: None,
            signin_task: None,
            backup_task: None,
            export_task: None,
            picker_task: None,
            font_tasks: HashMap::new(),
            qr_copy_task: None,
            sh_test_task: None,
            md_renew_task: None,
            abk_task: None,
            webdav_task: None,
            gdrive_task: None,
            hello_check_task: None,
            hello_test_task: None,
            diag_task: None,
            update_task: None,
            quit_task: None,
            highlight_row: None,
            highlight_seq: 0,
            highlight_task: None,
            pending_scroll: Rc::new(Cell::new(None)),
            scroll: Default::default(),
            rail_scroll: Default::default(),
            font_scroll: Default::default(),
        }
    }

    fn schedule_input_flush(&mut self, cx: &mut Context<Self>) {
        self.debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INPUT_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                this.flush_pending_inputs(cx);
            });
        }));
    }

    pub fn flush_pending_inputs(&mut self, cx: &mut Context<Self>) {
        self.debounce_task = None;
        if !self.pending.any() {
            return;
        }
        let p = std::mem::take(&mut self.pending);
        let sync_vals = (p.sync_host || p.sync_key).then(|| {
            let cur = self.store.read(cx).sync_config();
            let host = if p.sync_host { self.sync_host.read(cx).text.clone() } else { cur.host.clone() };
            let key = if p.sync_key { self.sync_key.read(cx).text.clone() } else { cur.key.clone() };
            (host, key)
        });
        let solver_val = p.solver.then(|| self.solver.read(cx).text.clone());
        let ua_val = p.ua.then(|| self.ua_input.read(cx).text.clone());
        let discord_val = p.discord_id.then(|| self.discord_id_input.read(cx).text.clone());
        let tag_sort_val = p.tag_sort.then(|| self.tag_sort_input.read(cx).text.clone());
        let wd_url = p.webdav_url.then(|| self.webdav_url.read(cx).text.clone());
        let wd_user = p.webdav_user.then(|| self.webdav_user.read(cx).text.clone());
        let wd_pass = p.webdav_pass.then(|| self.webdav_pass.read(cx).text.clone());
        let cbz_pw = p.cbz_pw.then(|| self.cbz_pw_input.read(cx).text.clone());
        let gdrive_tok = p.gdrive_token.then(|| self.gdrive_token_input.read(cx).text.clone());
        let sh_url = p.sh_url.then(|| self.sh_url_input.read(cx).text.clone());
        let sh_user = p.sh_user.then(|| self.sh_user_input.read(cx).text.clone());
        let sh_key = p.sh_key.then(|| self.sh_key_input.read(cx).text.clone());
        let doh_url = p.doh_url.then(|| self.doh_url_input.read(cx).text.clone());
        let proxy_url = p.proxy.then(|| self.proxy_input.read(cx).text.clone());
        let ds_proxy = p.ds_proxy.then(|| self.ds_proxy_input.read(cx).text.clone());
        let md_rt = p.md_rt.then(|| self.md_rt_input.read(cx).text.clone());

        if let Some(ref ua) = ua_val {
            crate::set_custom_user_agent(ua);
        }
        let mut emit_network = false;
        let mut md_rt_updated = None;
        let has_pref_edits = ua_val.is_some()
            || discord_val.is_some()
            || tag_sort_val.is_some()
            || wd_url.is_some()
            || wd_user.is_some()
            || wd_pass.is_some()
            || cbz_pw.is_some()
            || gdrive_tok.is_some()
            || sh_url.is_some()
            || sh_user.is_some()
            || sh_key.is_some()
            || doh_url.is_some()
            || proxy_url.is_some()
            || ds_proxy.is_some()
            || md_rt.is_some();

        self.store.update(cx, |s, cx| {
            if let Some((host, key)) = sync_vals {
                s.set_sync_account(&host, &key, cx);
                if self.qr_open && !host.trim().is_empty() && !key.trim().is_empty() {
                    let _ = s.ensure_sync_device_id(cx);
                }
            }
            if let Some(url) = solver_val {
                s.set_solver_url(&url, cx);
            }
            if has_pref_edits {
                s.edit_prefs(cx, |pr| {
                    if let Some(v) = ua_val
                        && pr.custom_user_agent != v
                    {
                        pr.custom_user_agent = v;
                        emit_network = true;
                    }
                    if let Some(v) = discord_val {
                        pr.discord_client_id = v;
                    }
                    if let Some(v) = tag_sort_val {
                        pr.tag_sort_tags = v;
                    }
                    if let Some(v) = wd_url
                        && pr.webdav_url != v
                    {
                        pr.webdav_url = v;
                        pr.webdav_last_etag.clear();
                        pr.webdav_last_sync = 0;
                    }
                    if let Some(v) = wd_user
                        && pr.webdav_user != v
                    {
                        pr.webdav_user = v;
                        pr.webdav_last_etag.clear();
                    }
                    if let Some(v) = wd_pass
                        && pr.webdav_pass != v
                    {
                        pr.webdav_pass = v;
                        pr.webdav_last_etag.clear();
                    }
                    if let Some(v) = cbz_pw {
                        pr.cbz_password = v;
                    }
                    if let Some(v) = gdrive_tok {
                        pr.gdrive_token = v;
                    }
                    if let Some(v) = sh_url {
                        pr.self_hosted_url = v;
                    }
                    if let Some(v) = sh_user {
                        pr.self_hosted_user = v;
                    }
                    if let Some(v) = sh_key {
                        pr.self_hosted_key = v;
                    }
                    if let Some(v) = doh_url
                        && pr.doh_url != v
                    {
                        pr.doh_url = v;
                        emit_network = true;
                    }
                    if let Some(v) = proxy_url
                        && pr.proxy_url != v
                    {
                        pr.proxy_url = v;
                        emit_network = true;
                    }
                    if let Some(v) = ds_proxy
                        && pr.data_saver_proxy != v
                    {
                        pr.data_saver_proxy = v;
                        emit_network = true;
                    }
                    if let Some(v) = md_rt
                        && pr.mangadex_refresh_token != v
                    {
                        md_rt_updated = Some(v.clone());
                        pr.mangadex_refresh_token = v;
                        pr.mangadex_access_token.clear();
                        pr.mangadex_token_expires_at = 0;
                        emit_network = true;
                    }
                });
            }
        });
        if let Some(v) = md_rt_updated {
            self.last_md_rt = v;
        }
        if emit_network {
            let doh_p = self.store.read(cx).prefs().doh_provider.clone();
            if doh_p == "custom" && !self.doh_note.is_empty() {
                let u_txt = self.doh_url_input.read(cx).text.trim().to_string();
                self.doh_note = custom_doh_note(&u_txt);
            }
            if self.store.read(cx).prefs().data_saver && !self.ds_note.is_empty() {
                self.ds_note = "Data Saver settings updated (applied live).".into();
            }
            if !self.proxy_note.is_empty() {
                self.proxy_note = "Proxy setting updated (applied live).".into();
            }
            cx.emit(SettingsEvent::ApplyNetwork);
        }
    }

    fn arm_confirm_timer(&mut self, cx: &mut Context<Self>) {
        self.confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.clear_confirms();
                let is_armed_note = |s: &str| s.starts_with("Confirm ");
                if is_armed_note(&this.pin_note) {
                    this.pin_note.clear();
                }
                if is_armed_note(&this.disk_note) {
                    this.disk_note.clear();
                }
                if is_armed_note(&this.maint_note) {
                    this.maint_note.clear();
                }
                if is_armed_note(&this.webdav_note) {
                    this.webdav_note.clear();
                }
                if is_armed_note(&this.gdrive_note) {
                    this.gdrive_note.clear();
                }
                cx.notify();
            });
        }));
    }

    fn has_armed_confirm(&self) -> bool {
        self.confirm_maint.is_some()
            || self.confirm_del_cat.is_some()
            || self.confirm_del_theme.is_some()
            || self.confirm_design_reset
            || self.confirm_design_presets_reset
            || self.confirm_design_preset_delete.is_some()
            || self.confirm_secret.is_some()
            || self.confirm_bucket.is_some()
            || self.revoke_armed.is_some()
            || self.confirm_sign_out.is_some()
            || self.confirm_md_clear
    }

    fn has_armed_design_confirm(&self) -> bool {
        self.confirm_design_reset
            || self.confirm_design_presets_reset
            || self.confirm_design_preset_delete.is_some()
    }

    fn clear_confirms(&mut self) {
        self.confirm_maint = None;
        self.confirm_del_cat = None;
        self.confirm_del_theme = None;
        self.confirm_design_reset = false;
        self.confirm_design_presets_reset = false;
        self.confirm_design_preset_delete = None;
        self.confirm_secret = None;
        self.confirm_bucket = None;
        self.revoke_armed = None;
        self.confirm_sign_out = None;
        self.confirm_md_clear = false;
        self.confirm_task = None;
    }

    fn clear_covers(&mut self, note: Option<&'static str>, cx: &mut Context<Self>) {
        if self.storage_clear_task.is_some() || self.clearing_cookies {
            self.disk_note = "Wait for the active storage cleanup to finish.".into();
            return cx.notify();
        }
        self.clearing_bucket = Some(storage::StorageBucket::Covers);
        if note.is_some() {
            self.disk_note = "Clearing cached covers…".into();
        }
        self.invalidate_storage();
        self.storage_clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    crate::covers::clear_cache();
                    crate::local::release_cached_archives(None);
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.storage_clear_task = None;
                this.clearing_bucket = None;
                cx.emit(SettingsEvent::ClearCovers);
                this.covers_cleared = true;
                if let Some(msg) = note {
                    this.disk_note = msg.into();
                }
                this.invalidate_storage();
                this.covers_cleared_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(CLEARED_RESET).await;
                    let _ = this.update(cx, |this, cx| {
                        this.covers_cleared_task = None;
                        this.covers_cleared = false;
                        cx.notify();
                    });
                }));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear_pages(&mut self, note: Option<&'static str>, cx: &mut Context<Self>) {
        if self.storage_clear_task.is_some() || self.clearing_cookies {
            self.disk_note = "Wait for the active storage cleanup to finish.".into();
            return cx.notify();
        }
        self.clearing_bucket = Some(storage::StorageBucket::Pages);
        if note.is_some() {
            self.disk_note = "Clearing cached reader pages…".into();
        }
        self.invalidate_storage();
        self.storage_clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    crate::page_cache::clear();
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.storage_clear_task = None;
                this.clearing_bucket = None;
                this.pages_cleared = true;
                if let Some(msg) = note {
                    this.disk_note = msg.into();
                }
                this.invalidate_storage();
                this.pages_cleared_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(CLEARED_RESET).await;
                    let _ = this.update(cx, |this, cx| {
                        this.pages_cleared_task = None;
                        this.pages_cleared = false;
                        cx.notify();
                    });
                }));
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn set_cookie_note(&mut self, msg: String, clearing: bool, cx: &mut Context<Self>) {
        if clearing {
            self.invalidate_storage();
        } else {
            if self.disk_note.starts_with("Clearing WebView2") {
                self.disk_note = msg.clone();
            }
            self.invalidate_storage();
        }
        self.cookie_note = msg;
        self.clearing_cookies = clearing;
        cx.notify();
    }

    pub fn set_maint_note(&mut self, msg: String, cx: &mut Context<Self>) {
        self.maint_note = msg;
        cx.notify();
    }

    pub(in crate::settings) fn reset_design_studio_transient(&mut self, cx: &mut Context<Self>) {
        self.design_note.clear();
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = false;
        self.design_import_open = false;
        self.design_coming_soon_open = false;
        self.design_preview_palette = "";
        self.design_preset_rename_id = None;
        self.confirm_design_preset_delete = None;
        self.design_expanded_families.clear();
        self.design_undo_spec = None;
        self.design_undo_presets = None;
        self.design_import.update(cx, |i, cx| i.clear(cx));
        self.design_preset_name.update(cx, |i, cx| i.clear(cx));
        self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
        if !self.design_search_query.is_empty() {
            self.design_search_query.clear();
            self.design_search.update(cx, |i, cx| i.clear(cx));
        }
    }

    pub fn breadcrumb_label(&self) -> String {
        if self.page == SettingsPage::Appearance && self.design_studio_open {
            "Settings · Design Studio".into()
        } else {
            format!("Settings · {}", self.page.title())
        }
    }

    pub fn open_page(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.go_to(page, cx);
    }

    pub fn open_design_studio(&mut self, cx: &mut Context<Self>) {
        self.go_to(SettingsPage::Appearance, cx);
        self.design_studio_open = true;
        cx.notify();
    }

    pub fn open_tracking_page(&mut self, cx: &mut Context<Self>) {
        self.go_to(SettingsPage::Tracking, cx);
    }

    fn go_to(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        if self.page == SettingsPage::Tracking && page != SettingsPage::Tracking {
            self.clear_login_inputs(cx);
            if self.signing_in.is_none() {
                self.login_open = None;
            }
        }
        if self.page == SettingsPage::Security && page != SettingsPage::Security {
            self.cancel_reauth(cx);
            self.pin_input.update(cx, |i, cx| i.clear(cx));
        }
        self.page = page;
        self.start_on_open = false;
        self.design_studio_open = false;
        self.reset_design_studio_transient(cx);
        self.clear_confirms();
        self.highlight_row = None;
        self.highlight_task = None;
        self.pending_scroll.set(None);
        self.search_query.clear();
        self.search.update(cx, |s, cx| s.clear(cx));
        self.scroll = Default::default();
        cx.notify();
    }

    fn jump_to_setting(
        &mut self,
        entry: &'static schema::SettingEntry,
        enable_condition: bool,
        cx: &mut Context<Self>,
    ) {
        self.flush_pending_inputs(cx);
        let cond_met = entry.condition.is_met(self.store.read(cx).prefs());
        let mut target = entry.anchor;
        if !cond_met {
            if enable_condition {
                let mut apply_net = false;
                self.store.update(cx, |s, cx| {
                    s.edit_prefs(cx, |p| {
                        apply_net = entry.condition.apply(p);
                    });
                });
                if apply_net {
                    cx.emit(SettingsEvent::ApplyNetwork);
                }
            } else if let Some(controller) = entry.condition.controller_anchor(self.store.read(cx).prefs()) {
                target = controller;
                if let Some(badge) = entry.condition.badge_label() {
                    cx.emit(SettingsEvent::Toast {
                        message: format!(
                            "\"{}\" requires {badge}. Enable it here or use the mode pill in search.",
                            entry.title
                        ),
                        is_error: false,
                    });
                }
            }
        }
        self.page = entry.page;
        self.design_studio_open = matches!(
            target,
            schema::ids::APP_DESIGN_PRESETS
                | schema::ids::APP_DESIGN_EDGE
                | schema::ids::APP_DESIGN_FAMILIES
                | schema::ids::APP_DESIGN_OVERRIDES
                | schema::ids::APP_DESIGN_TITLEBAR
                | schema::ids::APP_DESIGN_COMING_SOON
                | schema::ids::APP_DESIGN_ADVANCED
        );
        if self.design_studio_open {
            self.reset_design_studio_transient(cx);
            if target == schema::ids::APP_DESIGN_COMING_SOON {
                self.design_coming_soon_open = true;
            } else if target == schema::ids::APP_DESIGN_ADVANCED {
                self.design_import_open = true;
            }
            if let Some(grp) = schema::design_group_for_entry(entry.id) {
                self.design_group = grp;
                self.design_show_all = false;
            }
        }
        self.clear_confirms();
        self.search_query.clear();
        self.search.update(cx, |s, cx| s.clear(cx));
        self.scroll = Default::default();
        self.highlight_seq = self.highlight_seq.wrapping_add(1);
        let seq = self.highlight_seq;
        self.highlight_row = Some((target, seq));
        self.pending_scroll.set(Some((target, 0)));
        self.highlight_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HIGHLIGHT_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.highlight_row.is_some_and(|(_, s)| s == seq) {
                    this.highlight_row = None;
                    this.highlight_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn tracked_row(&self, anchor: &'static str, inner: gpui::Div) -> gpui::Div {
        primitives::tracked_row(
            anchor,
            self.highlight_row,
            self.pending_scroll.clone(),
            self.scroll.clone(),
            inner,
        )
    }

    fn invalidate_storage(&mut self) {
        self.disk_task = None;
        self.disk_loading = false;
        self.disk_usage = None;
    }

    fn apply_doh_network(&mut self, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        let p = self.store.read(cx).prefs();
        let prov = p.doh_provider.clone();
        let url = p.doh_url.trim().to_string();
        cx.emit(SettingsEvent::ApplyNetwork);
        self.doh_note = if prov == "custom" {
            custom_doh_note(&url)
        } else if prov.is_empty() {
            "DoH disabled (applied live).".into()
        } else {
            format!("DoH set to {} (applied live).", doh_provider_label(&prov))
        };
        cx.notify();
    }

    fn apply_ds_network(&mut self, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        let p = self.store.read(cx).prefs();
        let on = p.data_saver;
        let q = if p.data_saver_quality == 0 { 65 } else { p.data_saver_quality };
        let proxy = p.data_saver_proxy.trim().to_string();
        cx.emit(SettingsEvent::ApplyNetwork);
        self.ds_note = if !on {
            "Data Saver disabled (applied live).".into()
        } else if proxy.is_empty() {
            format!("Data Saver enabled at {q}% quality (applied live).")
        } else {
            format!("Data Saver enabled at {q}% quality with proxy (applied live).")
        };
        cx.notify();
    }

    fn apply_proxy_network(&mut self, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        cx.emit(SettingsEvent::ApplyNetwork);
        self.proxy_note = crate::net::proxy_error()
            .unwrap_or_else(|| "Applied network settings live.".into());
        cx.notify();
    }

    fn cancel_self_hosted_test(&mut self, cx: &mut Context<Self>) {
        self.sh_test_task = None;
        self.sh_note = "Connection test canceled.".into();
        cx.notify();
    }

    fn test_self_hosted(&mut self, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        let p = self.store.read(cx).prefs().clone();
        let kind = crate::selfhosted::ServerKind::from_key(&p.self_hosted_kind);
        self.sh_note = "Testing…".into();
        cx.notify();
        self.sh_test_task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::selfhosted::test_connection(kind, &p.self_hosted_url, &p.self_hosted_user, &p.self_hosted_key)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sh_test_task = None;
                this.sh_note = res.unwrap_or_else(|e| e);
                cx.notify();
            });
        }));
    }

    fn insecure_http_banner(
        &self,
        id: &'static str,
        msg: &'static str,
        allowed: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(u(10.))
            .child(warn_line(msg))
            .child(
                ui::toggle_switch(id, allowed, Some("Allow plain http://".into())).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| {
                            s.edit_prefs(cx, |p| p.allow_insecure_http = !p.allow_insecure_http)
                        });
                        this.apply_proxy_network(cx);
                    }),
                ),
            )
    }

    fn add_category(&mut self, cx: &mut Context<Self>) {
        let name = self.new_category.read(cx).text.clone();
        self.store.update(cx, |s, cx| s.add_category(&name, cx));
        self.new_category.update(cx, |i, cx| i.clear(cx));
        crate::sync::run(self.store.clone(), cx);
    }

    pub(in crate::settings) fn clear_login_inputs(&mut self, cx: &mut Context<Self>) {
        for input in [&self.login_user, &self.login_pass] {
            input.update(cx, |i, cx| i.clear(cx));
        }
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.design_preset_rename_id.take().is_some() {
            cx.notify();
            return true;
        }
        if self.design_import_open {
            self.design_import_open = false;
            cx.notify();
            return true;
        }
        if self.design_coming_soon_open {
            self.design_coming_soon_open = false;
            cx.notify();
            return true;
        }
        if self.design_studio_open {
            if self.has_armed_design_confirm() {
                self.clear_confirms();
                cx.notify();
                return true;
            }
            self.design_studio_open = false;
            self.reset_design_studio_transient(cx);
            cx.notify();
            return true;
        }
        if self.qr_open {
            self.qr_open = false;
            cx.notify();
            return true;
        }
        if self.font_open.take().is_some() {
            cx.notify();
            return true;
        }
        if self.custom_open {
            self.custom_open = false;
            cx.notify();
            return true;
        }
        if self.start_on_open {
            self.start_on_open = false;
            cx.notify();
            return true;
        }
        if self.editing_cat.take().is_some() {
            cx.notify();
            return true;
        }
        if self.login_open.is_some() {
            if self.signing_in.is_some() {
                self.cancel_sign_in(cx);
            } else {
                self.login_open = None;
                self.clear_login_inputs(cx);
                cx.notify();
            }
            return true;
        }
        if self.confirm_sign_out.take().is_some() || self.confirm_md_clear {
            self.confirm_md_clear = false;
            self.confirm_task = None;
            cx.notify();
            return true;
        }
        if self.reauth_action.is_some() && !self.reauth_busy {
            self.cancel_reauth(cx);
            cx.notify();
            return true;
        }
        if self.has_armed_confirm() {
            self.clear_confirms();
            cx.notify();
            return true;
        }
        false
    }

    fn commit_rename_category(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing_cat else { return };
        let name = self.rename_cat.read(cx).text.trim().to_string();
        if name.is_empty() {
            cx.emit(SettingsEvent::Toast {
                message: "Category name cannot be empty.".into(),
                is_error: true,
            });
            cx.notify();
            return;
        }
        if self.store.read(cx).categories().iter().any(|c| c.id == id && c.name == name) {
            self.editing_cat = None;
            return cx.notify();
        }
        if self.store.update(cx, |s, cx| s.rename_category(id, &name, cx)) {
            self.editing_cat = None;
            crate::sync::run(self.store.clone(), cx);
        } else {
            cx.emit(SettingsEvent::Toast {
                message: format!("A category named \"{name}\" already exists."),
                is_error: true,
            });
        }
        cx.notify();
    }

    fn refresh_disk_usage(&mut self, dir_key: String, cx: &mut Context<Self>) {
        if self.disk_loading || self.storage_clear_task.is_some() || self.clearing_cookies {
            return;
        }
        self.disk_loading = true;
        self.disk_dir = dir_key;
        let paths = storage::StoragePaths {
            data_dir: self.store.read(cx).dir(),
            downloads_dir: crate::downloads::dir(),
            covers_dir: crate::covers::cache_dir().map(std::path::Path::to_path_buf),
            pages_dir: crate::page_cache::dir().map(std::path::Path::to_path_buf),
        };
        self.disk_task = Some(cx.spawn(async move |this, cx| {
            let snap = cx
                .background_executor()
                .spawn(async move { storage::scan_storage(&paths) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.disk_task = None;
                this.disk_loading = false;
                this.disk_usage = Some(snap);
                cx.notify();
            });
        }));
    }

    fn apply_theme(&mut self, theme_id: &str, accent_id: &str, cx: &mut Context<Self>) {
        let (theme_id, accent_id) = (theme_id.to_string(), accent_id.to_string());
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.theme = theme_id.clone();
                p.accent = accent_id.clone();
            })
        });
        theme::set_pure_black(self.store.read(cx).prefs().pure_black);
        theme::apply(&theme_id, &accent_id);
        cx.emit(SettingsEvent::ApplyAppIcon);
        cx.refresh_windows();
    }

    fn drag_category_to(&mut self, from: usize, over: usize, n: usize, cx: &mut Context<Self>) {
        let target = slide_targets(n, from, over);
        let drag = self.cat_drag.get_or_insert_with(|| CatDrag {
            from,
            over: from,
            slots: vec![(0., 0.); n],
            since: Instant::now(),
        });
        if drag.from == from && drag.over == over && drag.slots.len() == n {
            return;
        }
        let t = (drag.since.elapsed().as_millis() as f32 / SLIDE_MS as f32).min(1.);
        let eased = gpui::ease_out_quint()(t);
        let now: Vec<f32> = (0..n).map(|i| drag.slots.get(i).map_or(0., |&(a, b)| a + (b - a) * eased)).collect();
        drag.slots = now.into_iter().zip(target).collect();
        drag.from = from;
        drag.over = over;
        drag.since = Instant::now();
        self.cat_moves += 1;
        cx.notify();
    }

    fn password_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(tracker) = self.login_open.filter(|_| self.signing_in.is_none()) else { return };
        let is_token = crate::track::uses_token(tracker);
        let (user, pass) = (self.login_user.read(cx).text.trim().to_string(), self.login_pass.read(cx).text.clone());
        if is_token {
            if pass.trim().is_empty() {
                return;
            }
        } else if user.is_empty() || pass.is_empty() {
            return;
        }
        self.signing_in = Some(tracker);
        self.track_note = format!("Signing in to {}…", crate::track::name(tracker));
        cx.notify();
        self.signin_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if is_token {
                        crate::track::token_login(tracker, &pass)
                    } else {
                        crate::track::password_login(tracker, &user, &pass)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.signin_task = None;
                this.signing_in = None;
                this.track_note = match result {
                    Ok(login) => {
                        this.store.update(cx, |s, cx| s.set_login(tracker, Some(login), cx));
                        if this.login_open == Some(tracker) {
                            this.login_open = None;
                            this.clear_login_inputs(cx);
                        }
                        String::new()
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        }));
    }

    fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.signin_cancel = None;
        self.signin_task = None;
        self.signing_in = None;
        self.login_open = None;
        self.clear_login_inputs(cx);
        self.track_note.clear();
        cx.notify();
    }

    fn sign_in(&mut self, tracker: i64, cx: &mut Context<Self>) {
        self.cancel_sign_in(cx);
        let (url, state, verifier) = match crate::track::login_url(tracker) {
            Ok(x) => x,
            Err(e) => {
                self.track_note = e;
                return cx.notify();
            }
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::track::finish_login_cancellable(tracker, &state, &verifier, &cancel_bg));
        });
        cx.open_url(&url);
        self.signin_cancel = Some(CancelFlagOnDrop(cancel));
        self.signing_in = Some(tracker);
        self.track_note = format!("Finish signing in to {} in your browser…", crate::track::name(tracker));
        cx.notify();
        self.signin_task = Some(cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Signing in stopped.".into()));
            let _ = this.update(cx, |this, cx| {
                this.signin_cancel = None;
                this.signin_task = None;
                this.signing_in = None;
                this.track_note = match result {
                    Ok(login) => {
                        this.store.update(cx, |s, cx| s.set_login(tracker, Some(login), cx));
                        String::new()
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        }));
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        if self.backup_task.is_some() || self.restore_undo_task.is_some() {
            return;
        }
        let snap = self.store.read(cx).backup_snapshot();
        self.backup_note = "Preparing backup…".into();
        cx.notify();
        let home = std::env::home_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some("kuroyomi.tachibk"));
        self.backup_task = Some(cx.spawn(async move |this, cx| {
            let built = cx.background_executor().spawn(async move { snap.build_tachibk() }).await;
            let (bytes, count) = match built {
                Ok(x) => x,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.backup_task = None;
                        this.backup_note = e;
                        cx.notify();
                    });
                    return;
                }
            };
            let Ok(Ok(Some(path))) = rx.await else {
                let _ = this.update(cx, |this, cx| {
                    this.backup_task = None;
                    this.backup_note.clear();
                    cx.notify();
                });
                return;
            };
            let display = path.display().to_string();
            let write_res = cx
                .background_executor()
                .spawn(async move { crate::fs_util::atomic_write(&path, bytes) })
                .await;
            let note = match write_res {
                Ok(()) => format!("Saved {count} series to {display}"),
                Err(e) => format!("Couldn't save the backup: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.backup_task = None;
                this.backup_note = note;
                cx.notify();
            });
        }));
    }

    fn export_backup_json(&mut self, cx: &mut Context<Self>) {
        if self.backup_task.is_some() || self.restore_undo_task.is_some() {
            return;
        }
        let snap = self.store.read(cx).backup_json_snapshot();
        self.backup_note = "Preparing JSON backup…".into();
        cx.notify();
        let home = std::env::home_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some("kuroyomi-backup.json"));
        self.backup_task = Some(cx.spawn(async move |this, cx| {
            let built = cx.background_executor().spawn(async move { snap.build_json() }).await;
            let (bytes, count) = match built {
                Ok(x) => x,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.backup_task = None;
                        this.backup_note = e;
                        cx.notify();
                    });
                    return;
                }
            };
            let Ok(Ok(Some(path))) = rx.await else {
                let _ = this.update(cx, |this, cx| {
                    this.backup_task = None;
                    this.backup_note.clear();
                    cx.notify();
                });
                return;
            };
            let display = path.display().to_string();
            let write_res = cx
                .background_executor()
                .spawn(async move { crate::fs_util::atomic_write(&path, bytes) })
                .await;
            let note = match write_res {
                Ok(()) => format!("Saved {count} series (JSON v1, no secrets) to {display}"),
                Err(e) => format!("Couldn't save the backup: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.backup_task = None;
                this.backup_note = note;
                cx.notify();
            });
        }));
    }

    fn export_library_list(&mut self, markdown: bool, cx: &mut Context<Self>) {
        if self.export_task.is_some() {
            return;
        }
        let (default_name, label) = if markdown {
            ("kuroyomi-library.md", "Markdown")
        } else {
            ("kuroyomi-library.csv", "CSV")
        };
        let content = self.store.read(cx).format_library_export(markdown);
        let home = std::env::home_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some(default_name));
        self.export_note = format!("Exporting {label}…");
        cx.notify();
        self.export_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                let _ = this.update(cx, |this, cx| {
                    this.export_task = None;
                    this.export_note.clear();
                    cx.notify();
                });
                return;
            };
            let path_bg = path.clone();
            let note = cx
                .background_executor()
                .spawn(async move {
                    match crate::fs_util::atomic_write(&path_bg, content) {
                        Ok(()) => format!("Exported {label} to {}", path_bg.display()),
                        Err(e) => format!("Export failed: {e}"),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.export_task = None;
                this.export_note = note;
                cx.notify();
            });
        }));
    }

    fn import_backup(&mut self, cx: &mut Context<Self>) {
        if self.backup_task.is_some()
            || self.restore_undo_task.is_some()
            || self.webdav_task.is_some()
            || self.gdrive_task.is_some()
        {
            return;
        }
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        let (pre_snap, pre_dir, _) = self.store.read(cx).prepare_auto_backup_snapshot();
        self.backup_note = "Preparing import (safety backup will be saved first)…".into();
        cx.notify();
        self.backup_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                let _ = this.update(cx, |this, cx| {
                    this.backup_task = None;
                    this.backup_note.clear();
                    cx.notify();
                });
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                let _ = this.update(cx, |this, cx| {
                    this.backup_task = None;
                    this.backup_note.clear();
                    cx.notify();
                });
                return;
            };
            let read_res = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't open the file: {e}"))?;
                    let (pre_bytes, _) = pre_snap.build_tachibk()?;
                    let saved_path = crate::store::Store::write_pre_restore_backup(pre_bytes, pre_dir)?;
                    Ok::<_, String>((bytes, saved_path))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.backup_task = None;
                let restored = read_res.and_then(|(b, saved_path)| {
                    this.store
                        .update(cx, |s, cx| s.restore(b, cx))
                        .map(|n| (n, saved_path))
                });
                this.backup_note = match restored {
                    Ok((n, saved_path)) => {
                        let fname = saved_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("safety backup")
                            .to_string();
                        this.pre_restore_backup = Some((saved_path, RestoreOrigin::Local));
                        crate::sync::run(this.store.clone(), cx);
                        format!("Restored {n} series. Safety backup saved: {fname}.")
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        }));
    }

    fn pick_downloads(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        self.picker_task = Some(cx.spawn(async move |this, cx| {
            let picked = rx.await.ok().and_then(Result::ok).flatten().and_then(|p| p.into_iter().next());
            let _ = this.update(cx, |this, cx| {
                this.picker_task = None;
                if let Some(path) = picked {
                    set_downloads(&this.store, cx, |p| p.download_dir = crate::portable::stored(&path));
                }
            });
        }));
    }

    fn pick_local_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose local source folder".into()),
        });
        self.picker_task = Some(cx.spawn(async move |this, cx| {
            let picked = rx.await.ok().and_then(Result::ok).flatten().and_then(|p| p.into_iter().next());
            let _ = this.update(cx, |this, cx| {
                this.picker_task = None;
                if let Some(path) = picked {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.local_dir = crate::portable::stored(&path)));
                }
            });
        }));
    }

    fn pick_backup_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose backup folder".into()),
        });
        self.picker_task = Some(cx.spawn(async move |this, cx| {
            let picked = rx.await.ok().and_then(Result::ok).flatten().and_then(|p| p.into_iter().next());
            let _ = this.update(cx, |this, cx| {
                this.picker_task = None;
                if let Some(path) = picked {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_dir = crate::portable::stored(&path)));
                }
            });
        }));
    }

    fn scan_fonts(&mut self, cx: &mut Context<Self>) {
        fonts::load(cx);
        self.font_files = fonts::files();
        self.filter_fonts(cx);
    }

    fn filter_fonts(&mut self, cx: &mut Context<Self>) {
        let query = self.font_search.read(cx).text.trim().to_lowercase();
        self.font_matches = fonts::google()
            .iter()
            .copied()
            .filter(|n| n.to_lowercase().contains(&query))
            .collect();
        cx.notify();
    }

    fn download_font(&mut self, slot: usize, name: &'static str, cx: &mut Context<Self>) {
        if self.downloading.contains(&name) {
            return;
        }
        self.downloading.push(name);
        if self.font_failed.as_ref().is_some_and(|(s, _, _)| *s == slot) {
            self.font_failed = None;
        }
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { fonts::download(name) }).await;
            let _ = this.update(cx, |this, cx| {
                this.font_tasks.remove(&name);
                this.downloading.retain(|n| *n != name);
                match result {
                    Ok(_) => {
                        if this.font_failed.as_ref().is_some_and(|(s, _, _)| *s == slot) {
                            this.font_failed = None;
                        }
                        this.scan_fonts(cx);
                    }
                    Err(e) => this.font_failed = Some((slot, name, e)),
                }
                cx.notify();
            });
        });
        self.font_tasks.insert(name, task);
    }

    fn choose_font(&mut self, slot: usize, family: Option<&'static str>, cx: &mut Context<Self>) {
        let key = fonts::SLOTS[slot].0.to_string();
        self.font_open = None;
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| match family {
                Some(f) => drop(p.fonts.insert(key, f.to_string())),
                None => drop(p.fonts.remove(&key)),
            })
        });
        fonts::choose(&self.store.read(cx).prefs().fonts);
        cx.refresh_windows();
    }

    fn create_custom_theme(&mut self, cx: &mut Context<Self>) {
        let name = self.custom_name.read(cx).text.trim().to_string();
        if name.is_empty() {
            self.custom_note = "Enter a theme name.".into();
            return cx.notify();
        }
        let Some(bg) = theme::parse_hex_color(&self.custom_bg.read(cx).text) else {
            self.custom_note = "Background must be a 6-digit hex color like #10141E.".into();
            return cx.notify();
        };
        let Some(surface) = theme::parse_hex_color(&self.custom_surface.read(cx).text) else {
            self.custom_note = "Surface must be a 6-digit hex color like #192030.".into();
            return cx.notify();
        };
        let Some(accent) = theme::parse_hex_color(&self.custom_accent.read(cx).text) else {
            self.custom_note = "Accent must be a 6-digit hex color like #4C9BFF.".into();
            return cx.notify();
        };
        let slug = theme::slugify_theme_id(&name);
        if slug.is_empty() {
            self.custom_note = "Theme name must include at least one letter or digit.".into();
            return cx.notify();
        }
        let id = format!("custom-{slug}");
        if let Err(e) = theme::validate_custom_theme_id(&id) {
            self.custom_note = e;
            return cx.notify();
        }
        let mut list = theme::custom_themes();
        if list.iter().any(|t| t.id.eq_ignore_ascii_case(&id)) {
            self.custom_note = format!("A custom theme named \"{name}\" already exists.");
            return cx.notify();
        }
        list.push(theme::CustomTheme::from_palette(id.clone(), name, self.custom_light, bg, surface, accent));
        let json = serde_json::to_string(&list).unwrap_or_default();
        if let Err(e) = theme::set_custom_themes(&json) {
            self.custom_note = e;
            return cx.notify();
        }
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.custom_themes_json = json;
                p.theme = id.clone();
                p.accent.clear();
            })
        });
        theme::apply(&id, "");
        self.custom_note = "Custom theme created and applied.".into();
        cx.emit(SettingsEvent::ApplyAppIcon);
        cx.refresh_windows();
    }

    fn delete_custom_theme(&mut self, id: String, cx: &mut Context<Self>) {
        let mut list = theme::custom_themes();
        list.retain(|t| t.id != id);
        let json = serde_json::to_string(&list).unwrap_or_default();
        if let Err(e) = theme::set_custom_themes(&json) {
            tracing::warn!(target: "theme", "custom theme list warning after delete: {e}");
        }
        let (next_theme, next_accent) = {
            let p = self.store.read(cx).prefs();
            (if p.theme == id { "kuro".into() } else { p.theme.clone() }, p.accent.clone())
        };
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.custom_themes_json = json;
                p.theme = next_theme.clone();
            })
        });
        theme::apply(&next_theme, &next_accent);
        cx.emit(SettingsEvent::ApplyAppIcon);
        cx.refresh_windows();
    }

    fn import_custom_theme(&mut self, cx: &mut Context<Self>) {
        let raw = self.custom_import.read(cx).text.trim().to_string();
        let parsed: theme::CustomTheme = match serde_json::from_str(&raw) {
            Ok(t) => t,
            Err(e) => {
                self.custom_note = format!("Invalid theme JSON: {e}");
                return cx.notify();
            }
        };
        let id = match theme::validate_custom_theme_id(&parsed.id) {
            Ok(id) => id,
            Err(e) => {
                self.custom_note = e;
                return cx.notify();
            }
        };
        if parsed.name.trim().is_empty() {
            self.custom_note = "Theme JSON must include non-empty \"id\" and \"name\".".into();
            return cx.notify();
        }
        if !parsed.colors_valid() {
            self.custom_note = "Theme JSON colors must be 24-bit RGB values (0x000000–0xFFFFFF).".into();
            return cx.notify();
        }
        let mut parsed = parsed;
        parsed.id = id.clone();
        parsed.name = parsed.name.trim().to_string();
        let mut list = theme::custom_themes();
        if list.iter().any(|t| t.id.eq_ignore_ascii_case(&id)) {
            self.custom_note = format!("A custom theme with id \"{id}\" already exists.");
            return cx.notify();
        }
        list.push(parsed);
        let json = serde_json::to_string(&list).unwrap_or_default();
        if let Err(e) = theme::set_custom_themes(&json) {
            self.custom_note = e;
            return cx.notify();
        }
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.custom_themes_json = json;
                p.theme = id.clone();
                p.accent.clear();
            })
        });
        theme::apply(&id, "");
        self.custom_import.update(cx, |i, cx| i.clear(cx));
        self.custom_note = "Imported theme and applied.".into();
        cx.emit(SettingsEvent::ApplyAppIcon);
        cx.refresh_windows();
    }

    fn requires_security_reauth(&self, cx: &gpui::App) -> bool {
        let p = self.store.read(cx).prefs();
        !p.privacy_pin_hash.is_empty() || p.app_lock_hello
    }

    pub(in crate::settings) fn cancel_reauth(&mut self, cx: &mut Context<Self>) {
        self.reauth_gen = self.reauth_gen.wrapping_add(1);
        self.reauth_action = None;
        self.reauth_note.clear();
        self.reauth_busy = false;
        self.reauth_pin.update(cx, |i, cx| i.clear(cx));
    }

    pub(in crate::settings) fn request_security_action(
        &mut self,
        action: PendingSecurityAction,
        cx: &mut Context<Self>,
    ) {
        if self.reauth_busy {
            return;
        }
        let needs_reauth = match &action {
            PendingSecurityAction::SetPin(_) => self.requires_security_reauth(cx),
            PendingSecurityAction::RemovePin => self.requires_security_reauth(cx),
            PendingSecurityAction::SetAppLockEnabled(false) => self.requires_security_reauth(cx),
            PendingSecurityAction::SetAppLockHello(false) => self.requires_security_reauth(cx),
            PendingSecurityAction::SetAppLockEnabled(true)
            | PendingSecurityAction::SetAppLockHello(true) => false,
        };
        if !needs_reauth {
            self.apply_security_action(action, cx);
            return;
        }
        self.reauth_gen = self.reauth_gen.wrapping_add(1);
        self.reauth_pin.update(cx, |i, cx| i.clear(cx));
        self.reauth_note.clear();
        self.reauth_action = Some(action);
        self.pin_note.clear();
        cx.notify();
    }

    fn apply_security_action(&mut self, action: PendingSecurityAction, cx: &mut Context<Self>) {
        match action {
            PendingSecurityAction::SetPin(pin) => {
                let hash = match crate::security::try_pin_hash(&pin) {
                    Ok(h) => h,
                    Err(e) => {
                        self.pin_note = e.into();
                        return cx.notify();
                    }
                };
                self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash = hash));
                self.pin_input.update(cx, |i, cx| i.clear(cx));
                self.pin_note = "Privacy PIN saved.".into();
            }
            PendingSecurityAction::RemovePin => {
                let hello_on = self.store.read(cx).prefs().app_lock_hello;
                let was_armed = self.store.read(cx).prefs().app_lock_enabled;
                self.store.update(cx, |s, cx| {
                    s.edit_prefs(cx, |p| {
                        p.privacy_pin_hash.clear();
                        if !p.app_lock_hello {
                            p.app_lock_enabled = false;
                        }
                    })
                });
                self.pin_note = if was_armed && !hello_on {
                    "Privacy PIN removed. App Lock on launch was turned off because Windows Hello is disabled.".into()
                } else {
                    "Privacy PIN removed.".into()
                };
            }
            PendingSecurityAction::SetAppLockEnabled(val) => {
                self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_lock_enabled = val));
            }
            PendingSecurityAction::SetAppLockHello(val) => {
                let has_pin = !self.store.read(cx).prefs().privacy_pin_hash.is_empty();
                let was_armed = self.store.read(cx).prefs().app_lock_enabled;
                self.store.update(cx, |s, cx| {
                    s.edit_prefs(cx, |p| {
                        p.app_lock_hello = val;
                        if !val && p.privacy_pin_hash.is_empty() {
                            p.app_lock_enabled = false;
                        }
                    })
                });
                if !val && was_armed && !has_pin {
                    self.pin_note = "Windows Hello disabled. App Lock on launch was turned off because no PIN is set.".into();
                }
            }
        }
        cx.notify();
    }

    pub(in crate::settings) fn verify_reauth_with_pin(&mut self, cx: &mut Context<Self>) {
        if self.reauth_busy {
            return;
        }
        let Some(action) = self.reauth_action.clone() else { return };
        let expected = self.store.read(cx).prefs().privacy_pin_hash.clone();
        if expected.is_empty() {
            self.reauth_note = "Use Windows Hello to confirm this change.".into();
            return cx.notify();
        }
        let (cur_failures, retry_at_ms) = self.store.read(cx).lock_state();
        let now_ms = crate::store::now_ms();
        if retry_at_ms > now_ms {
            let rem_secs = ((retry_at_ms.saturating_sub(now_ms).min(300_000) + 999) / 1000).max(1);
            self.reauth_note = format!("Too many wrong attempts. Try again in {rem_secs}s.");
            return cx.notify();
        }
        let entered = self.reauth_pin.read(cx).text.clone();
        self.reauth_gen = self.reauth_gen.wrapping_add(1);
        let req_gen = self.reauth_gen;
        self.reauth_busy = true;
        self.reauth_note = "Verifying…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (ok, upgraded) = cx
                .background_executor()
                .spawn(async move {
                    let (ok, needs_rehash) = crate::store::verify_pin(&entered, &expected);
                    let upgraded = (ok && needs_rehash).then(|| crate::security::try_pin_hash(&entered).ok()).flatten();
                    (ok, upgraded)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.reauth_gen != req_gen || this.reauth_action.as_ref() != Some(&action) {
                    return;
                }
                this.reauth_busy = false;
                if ok {
                    this.store.update(cx, |s, cx| {
                        s.set_lock_state(0, 0);
                        if let Some(hash) = upgraded {
                            s.edit_prefs(cx, |p| p.privacy_pin_hash = hash);
                        }
                    });
                    this.cancel_reauth(cx);
                    this.apply_security_action(action, cx);
                } else {
                    let failures = cur_failures.saturating_add(1);
                    let wait = crate::app::lock_backoff_secs(failures);
                    let next_retry = if wait > 0 {
                        this.reauth_note = format!("Incorrect PIN. Try again in {wait}s.");
                        crate::store::now_ms().saturating_add((wait * 1000) as i64)
                    } else {
                        this.reauth_note = "Incorrect PIN.".into();
                        0
                    };
                    this.store.update(cx, |s, _| s.set_lock_state(failures, next_retry));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn verify_reauth_with_hello(&mut self, hwnd: Option<isize>, cx: &mut Context<Self>) {
        if self.reauth_busy || self.hello_test_task.is_some() {
            return;
        }
        let Some(action) = self.reauth_action.clone() else { return };
        self.reauth_gen = self.reauth_gen.wrapping_add(1);
        let req_gen = self.reauth_gen;
        self.reauth_busy = true;
        self.reauth_note = "Waiting for Windows Hello…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::security::verify_windows_hello("Confirm App Lock security change", hwnd)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.reauth_gen != req_gen || this.reauth_action.as_ref() != Some(&action) {
                    return;
                }
                this.reauth_busy = false;
                match res {
                    crate::security::HelloResult::Verified => {
                        this.store.update(cx, |s, _| s.set_lock_state(0, 0));
                        this.cancel_reauth(cx);
                        this.apply_security_action(action, cx);
                    }
                    crate::security::HelloResult::Cancelled => {
                        this.reauth_note.clear();
                        cx.notify();
                    }
                    crate::security::HelloResult::Failed(e) => {
                        this.reauth_note = e;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn undo_last_restore(&mut self, cx: &mut Context<Self>) {
        if self.restore_undo_task.is_some()
            || self.backup_task.is_some()
            || self.webdav_task.is_some()
            || self.gdrive_task.is_some()
        {
            return;
        }
        let Some((path, origin)) = self.pre_restore_backup.clone() else { return };
        match origin {
            RestoreOrigin::Local => self.backup_note = "Restoring safety backup…".into(),
            RestoreOrigin::WebDav => self.webdav_note = "Restoring safety backup…".into(),
            RestoreOrigin::GoogleDrive => self.gdrive_note = "Restoring safety backup…".into(),
        }
        cx.notify();
        self.restore_undo_task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { std::fs::read(&path).map_err(|e| e.to_string()) }).await;
            let _ = this.update(cx, |this, cx| {
                this.restore_undo_task = None;
                let msg = match res.and_then(|bytes| this.store.update(cx, |s, cx| s.restore(bytes, cx))) {
                    Ok(n) => {
                        this.pre_restore_backup = None;
                        format!("Reverted restore ({n} series restored from safety backup).")
                    }
                    Err(e) => format!("Couldn't restore safety backup: {e}"),
                };
                match origin {
                    RestoreOrigin::Local => this.backup_note = msg,
                    RestoreOrigin::WebDav => this.webdav_note = msg,
                    RestoreOrigin::GoogleDrive => this.gdrive_note = msg,
                }
                cx.notify();
            });
        }));
    }

    fn set_pin(&mut self, cx: &mut Context<Self>) {
        let pin = self.pin_input.read(cx).text.trim().to_string();
        if pin.chars().count() < 4 {
            self.pin_note = "Use at least 4 characters for the PIN.".into();
            return cx.notify();
        }
        self.request_security_action(PendingSecurityAction::SetPin(pin), cx);
    }

    fn sync_now(&mut self, cx: &mut Context<Self>) {
        self.flush_pending_inputs(cx);
        crate::sync::run(self.store.clone(), cx);
    }

    fn copy_qr_pairing(&mut self, text: String, kind: &'static str, note: &'static str, cx: &mut Context<Self>) {
        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(text));
        self.qr_copied = Some(kind);
        self.qr_note = note.into();
        cx.emit(SettingsEvent::Toast {
            message: note.into(),
            is_error: false,
        });
        cx.notify();
        self.qr_copy_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.qr_copy_task = None;
                if this.qr_copied == Some(kind) {
                    this.qr_copied = None;
                    cx.notify();
                }
            });
        }));
    }

    fn import_sync_pairing(&mut self, cx: &mut Context<Self>) {
        let raw = self.qr_import_input.read(cx).text.clone();
        match crate::qr::parse_pairing(&raw) {
            Ok(cfg) => {
                self.sync_host.update(cx, |i, cx| i.set_text(cfg.host.clone(), cx));
                self.sync_key.update(cx, |i, cx| i.set_text(cfg.key.clone(), cx));
                self.pending.sync_host = false;
                self.pending.sync_key = false;
                if !self.pending.any() {
                    self.debounce_task = None;
                }
                self.qr_import_input.update(cx, |i, cx| i.clear(cx));
                self.store.update(cx, |s, cx| {
                    let _ = s.ensure_sync_device_id(cx);
                    s.set_sync_account(&cfg.host, &cfg.key, cx);
                });
                self.qr_note = {
                    let peer: String = cfg.device_id.chars().filter(|c| !c.is_control()).take(64).collect();
                    if peer.is_empty() {
                        "Imported SyncYomi pairing config.".into()
                    } else {
                        format!("Imported SyncYomi pairing config (paired from {peer}).")
                    }
                };
                self.qr_copied = None;
                cx.notify();
            }
            Err(e) => {
                self.qr_note = e;
                self.qr_copied = None;
                cx.notify();
            }
        }
    }

    fn toggle_row(
        &self,
        id: impl Into<gpui::ElementId>,
        title: &'static str,
        note: impl Into<SharedString>,
        on: bool,
        edit: fn(&mut crate::store::Prefs, bool),
    ) -> gpui::Div {
        let store = self.store.clone();
        row(
            title,
            note,
            div().child(ui::toggle_switch(id, on, None).on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.edit_prefs(cx, |p| edit(p, !on)))
            })),
        )
    }

}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cat_drag.is_some() && !cx.has_active_drag() {
            self.cat_drag = None;
        }

        let folder = crate::downloads::dir().map(|d| d.display().to_string()).unwrap_or_default();
        let entered_storage = self.page == SettingsPage::DataStorage && self.last_page != Some(SettingsPage::DataStorage);
        self.last_page = Some(self.page);
        if self.page == SettingsPage::DataStorage
            && !self.disk_loading
            && self.storage_clear_task.is_none()
            && !self.clearing_cookies
            && (entered_storage || self.disk_usage.is_none() || self.disk_dir != folder)
        {
            self.refresh_disk_usage(folder, cx);
        }

        let version_sub = version_subtitle();
        let q = self.search_query.clone();
        let narrow = crate::content_width(window) / crate::zoom().max(0.5) < 780.;
        let rail_w = if narrow { 176. } else { RAIL_W };
        let pane_pl = if narrow { 14. } else { 28. };
        let pane_pr = if narrow { 14. } else { PAD };

        // Left category rail (`Lab v2` Tab 13 `Var B`: 3 logical groups for exact 11 items, top-pane search `<780px`).
        const RAIL_GROUPS: &[(&str, &[SettingsPage])] = &[
            ("GENERAL", &[
                SettingsPage::Appearance,
                SettingsPage::Library,
                SettingsPage::Reader,
            ]),
            ("SYNC & INTEGRATIONS", &[
                SettingsPage::Downloads,
                SettingsPage::Tracking,
                SettingsPage::Connections,
            ]),
            ("SYSTEM", &[
                SettingsPage::Browse,
                SettingsPage::DataStorage,
                SettingsPage::Security,
                SettingsPage::Advanced,
                SettingsPage::About,
            ]),
        ];
        let rail_item = |pg: SettingsPage, cx: &mut Context<Self>| {
            let on = q.is_empty() && pg == self.page;
            let sub: SharedString = if pg == SettingsPage::About {
                version_sub.clone().into()
            } else {
                pg.subtitle().into()
            };
            let rail_tip: SharedString = format!("{} — {}", pg.title(), sub).into();
            let r_rail = crate::design::resolved();
            let use_tick = matches!(r_rail.families.sidebar, crate::design::Variant::A | crate::design::Variant::D);
            let bordered_active = on && matches!(
                r_rail.sidebar_active_border,
                crate::design::SidebarActiveBorder::NeutralLine | crate::design::SidebarActiveBorder::SoftAccentRim
            );
            div()
                .id(("settings-page", pg.key()))
                .relative()
                .flex_none()
                .h(u(r_rail.sidebar_row_height_px.max(if narrow { 36. } else { 44. })))
                .px(u(if bordered_active { 9. } else { 10. }))
                .py(u(if narrow { 4. } else { 6. }))
                .rounded(u(r_rail.radii.ctrl))
                .flex()
                .items_center()
                .gap(u(if narrow { 8. } else { 10. }))
                .cursor_pointer()
                .when(on, |d| {
                    let d = d.bg(if use_tick {
                        theme::wash_rgba(theme::accent())
                    } else {
                        rgb(theme::surface())
                    });
                    match r_rail.sidebar_active_border {
                        crate::design::SidebarActiveBorder::NeutralLine => d.border_1().border_color(rgb(theme::line())),
                        crate::design::SidebarActiveBorder::SoftAccentRim => d.border_1().border_color(theme::with_alpha(
                            theme::accent(),
                            (r_rail.max_accent_border_alpha * 255.).round() as u8,
                        )),
                        crate::design::SidebarActiveBorder::None => d,
                    }
                })
                .when(!on, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
                .when(narrow, |d| {
                    d.tooltip(move |_, cx| cx.new(|_| crate::Tip(rail_tip.clone())).into())
                })
                .when(on && use_tick, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(u(0.))
                            .top(u(9.))
                            .bottom(u(9.))
                            .w(u(3.))
                            .when(r_rail.radius_scale > 0.0, |d| d.rounded_full())
                            .bg(rgb(theme::accent())),
                    )
                })
                .child(ja(pg.kanji(), on, false))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(u(1.))
                        .child(
                            div()
                                .truncate()
                                .text_size(u(if narrow { 13. } else { 13.5 }))
                                .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                .text_color(rgb(if on { theme::text() } else { theme::body() }))
                                .child(pg.title()),
                        )
                        .when(!narrow, |d| {
                            d.child(
                                div()
                                    .truncate()
                                    .text_size(u(11.5))
                                    .text_color(rgb(if on { theme::muted() } else { theme::faint() }))
                                    .child(sub),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.go_to(pg, cx)))
        };
        let mut group_els = Vec::with_capacity(RAIL_GROUPS.len());
        for (gi, (heading, pages)) in RAIL_GROUPS.iter().enumerate() {
            let mut g = div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(u(2.))
                .when(gi > 0, |d| d.pt(u(10.)))
                .child(
                    div()
                        .px(u(10.))
                        .pb(u(3.))
                        .font_family(fonts::mono())
                        .text_size(u(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::faint()))
                        .child(*heading),
                );
            for &pg in *pages {
                g = g.child(rail_item(pg, cx));
            }
            group_els.push(g);
        }
        let menu = div()
            .flex_none()
            .w(u(rail_w))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(theme::rule()))
            .pr(u(if narrow { 10. } else { 16. }))
            .pt(u(26.))
            .pb(u(20.))
            .gap(u(12.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .w_full()
                            .px(u(10.))
                            .pb(u(2.))
                            .font_family(crate::fonts::sans())
                            .text_size(u(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::muted()))
                            .child("Settings"),
                    )
                    .when(!narrow, |d| {
                        d.child(div().w_full().min_w_0().child(self.search.clone()))
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("settings-rail-list")
                            .track_scroll(&self.rail_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(u(ui::dynamic_scroll_gutter(f32::from(self.rail_scroll.max_offset().y))))
                            .flex()
                            .flex_col()
                            .children(group_els),
                    )
                    .child(crate::scrollbar("settings-rail", self.rail_scroll.clone())),
            );

        // Right detail pane: only build the active page or search results.
        let content = if !q.is_empty() {
            let hits = schema::search_entries(&q);
            let hit_count = hits.len();
            let prefs_snap = self.store.read(cx).prefs();
            let body: AnyElement = if hits.is_empty() {
                let clear_btn = ui::action_button("settings-empty-clear", "Clear search", ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                    this.search.update(cx, |t, cx| t.clear(cx));
                    cx.notify();
                }));
                ui::empty_state(
                    "icons/search.svg",
                    "No matching settings",
                    format!("No settings match \"{q}\". Try searching for theme, backup, PIN, Windows Hello, proxy, or fonts."),
                    Some(clear_btn.into_any_element()),
                )
                .into_any_element()
            } else {
                card(
                    hits.into_iter()
                        .map(|entry| {
                            let cond_met = entry.condition.is_met(prefs_snap);
                            let cond_badge = (!cond_met).then(|| entry.condition.badge_label()).flatten();
                            let jump_lbl = (!cond_met).then(|| entry.condition.jump_pill_label()).flatten();
                            let tip_text: SharedString = format!("{} · {} · {}", entry.title, entry.section, entry.keywords).into();
                            div()
                                .id(SharedString::from(format!("set-hit-{}", entry.id)))
                                .w_full()
                                .px(u(10.))
                                .my(u(2.))
                                .py(u(10.))
                                .rounded(u(crate::design::resolved().radii.ctrl))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(u(10.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip_text.clone())).into())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(u(200.))
                                        .flex()
                                        .flex_col()
                                        .gap(u(2.))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(u(6.))
                                                .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(entry.title))
                                                .when_some(cond_badge, |d, badge| {
                                                    d.child(ui::status_pill(badge, ui::StatusTone::Warn))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(u(12.))
                                                .text_color(rgb(theme::faint()))
                                                .truncate()
                                                .child(entry.section),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .max_w_full()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .when_some(jump_lbl, |d, lbl| {
                                            d.child(
                                                ui::action_button_compact(
                                                    SharedString::from(format!("set-hit-jump-{}", entry.id)),
                                                    format!("{lbl} & jump"),
                                                    ButtonTone::AccentText,
                                                )
                                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Updates the controlling preference so this row becomes visible, then scrolls to it.".into())).into())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.jump_to_setting(entry, true, cx);
                                                })),
                                            )
                                        })
                                        .child({
                                            let d_spec = crate::design::resolved();
                                            ui::apply_surface_rim(
                                                div()
                                                    .flex_none()
                                                    .px(u(9.))
                                                    .py(u(3.))
                                                    .rounded(u(d_spec.radii.pill))
                                                    .bg(rgb(theme::surface()))
                                                    .font_family(fonts::mono())
                                                    .text_size(u(11.))
                                                    .text_color(rgb(theme::accent_text()))
                                                    .child(entry.page.title()),
                                                &d_spec,
                                                d_spec.radii.pill,
                                            )
                                        }),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_setting(entry, false, cx);
                                }))
                                .into_any_element()
                        })
                        .collect(),
                )
                .into_any_element()
            };
            div()
                .w_full()
                .max_w(u(920.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(u(20.))
                .child(ui::page_header_bar(
                    "Search results",
                    Some((
                        if hit_count == 1 { "1 match".into() } else { format!("{hit_count} matches").into() },
                        ui::StatusTone::Accent,
                    )),
                    Some("Click any match to scroll straight to it, or use a mode pill to switch & jump.".into()),
                    vec![],
                ))
                .child(body)
        } else if self.page == SettingsPage::Appearance && self.design_studio_open {
            let sections = self.page_design_studio(window, cx);
            let back = ui::action_button_compact("design-back-appearance", "Back to Appearance", ButtonTone::Secondary)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.design_studio_open = false;
                    this.reset_design_studio_transient(cx);
                    this.highlight_row = None;
                    this.highlight_task = None;
                    this.pending_scroll.set(None);
                    this.clear_confirms();
                    this.scroll = Default::default();
                    cx.notify();
                }))
                .into_any_element();
            div()
                .w_full()
                .max_w(u(1160.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(u(22.))
                .child(ui::page_header_bar(
                    "Design Studio",
                    None,
                    Some("Pick a ready-made look or fine-tune live surfaces across KuroYomi — changes apply immediately.".into()),
                    vec![back],
                ))
                .children(sections)
        } else {
            let pg = self.page;
            let sections = match pg {
                SettingsPage::Appearance => self.page_appearance(window, cx),
                SettingsPage::Library => self.page_library(cx),
                SettingsPage::Reader => self.page_reader(cx),
                SettingsPage::Downloads => self.page_downloads(cx),
                SettingsPage::Tracking => self.page_tracking(cx),
                SettingsPage::Connections => self.page_connections(cx),
                SettingsPage::Browse => self.page_browse(cx),
                SettingsPage::DataStorage => self.page_data(cx),
                SettingsPage::Security => self.page_security(cx),
                SettingsPage::Advanced => self.page_advanced(cx),
                SettingsPage::About => self.page_about(window, cx),
            };
            div()
                .w_full()
                .max_w(u(920.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(u(26.))
                .child(ui::page_header_bar(
                    pg.title(),
                    None,
                    Some(pg.description().into()),
                    vec![],
                ))
                .children(sections)
        };

        let (dpapi_n, json_n) = {
            let s = self.store.read(cx);
            (s.preserved_dpapi_keys().len(), s.corrupt_json_keys().len())
        };
        let health_banner = (dpapi_n > 0 || json_n > 0).then(|| {
            let mut parts = Vec::new();
            if dpapi_n > 0 {
                parts.push(format!("{dpapi_n} unreadable saved {}", if dpapi_n == 1 { "credential" } else { "credentials" }));
            }
            if json_n > 0 {
                parts.push(format!("{json_n} corrupt JSON setting(s)"));
            }
            let summary = format!("Stored settings need attention: {}. Raw values are preserved until cleared or replaced.", parts.join(" and "));
            div()
                .w_full()
                .max_w(u(920.))
                .mx_auto()
                .mb(u(16.))
                .px(u(12.))
                .py(u(10.))
                .rounded(u(crate::design::resolved().radii.ctrl))
                .bg(rgb(theme::warning_wash()))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(u(10.))
                .child(div().flex_1().min_w(u(200.)).text_size(u(12.5)).text_color(rgb(theme::warning())).child(summary))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(u(6.))
                        .when(dpapi_n > 0 && self.page != SettingsPage::Security, |d| {
                            d.child(ui::action_button_compact("banner-go-sec", "Review secrets", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.go_to(SettingsPage::Security, cx))))
                        })
                        .when(json_n > 0 && self.page != SettingsPage::DataStorage, |d| {
                            d.child(ui::action_button_compact("banner-go-data", "Review JSON", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.go_to(SettingsPage::DataStorage, cx))))
                        }),
                )
        });

        div()
            .size_full()
            .flex()
            .pl(u(if narrow { 12. } else { PAD - 8. }))
            .child(menu)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .pl(u(pane_pl))
                            .pr(u(pane_pr))
                            .pt(u(26.))
                            .pb(u(48.))
                            .when(narrow, |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .max_w(u(920.))
                                        .mx_auto()
                                        .mb(u(16.))
                                        .child(self.search.clone()),
                                )
                            })
                            .children(health_banner)
                            .child(content),
                    )
                    .child(crate::scrollbar("settings-scroll", self.scroll.clone())),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_pages_are_unique_and_indexed() {
        assert_eq!(SettingsPage::ALL.len(), 11);
        for (i, &pg) in SettingsPage::ALL.iter().enumerate() {
            assert_eq!(pg.key(), i);
            assert!(!pg.title().is_empty());
            assert!(!pg.subtitle().is_empty());
            assert!(!pg.description().is_empty());
            assert!(!pg.kanji().is_empty());
            assert!(
                schema::SETTINGS_SCHEMA.iter().any(|e| e.page == pg),
                "page {:?} should appear in SETTINGS_SCHEMA",
                pg
            );
        }
    }

    #[test]
    fn insecure_http_warns_only_off_localhost() {
        assert!(insecure_http_url("http://example.com:8282"));
        assert!(insecure_http_url("HTTP://192.168.1.5/dav"));
        assert!(!insecure_http_url("https://example.com"));
        assert!(!insecure_http_url("http://localhost:8282"));
        assert!(!insecure_http_url("http://127.0.0.1:8080"));
        assert!(!insecure_http_url("http://[::1]:8080"));
        assert!(!insecure_http_url(""));
    }

    #[test]
    fn slide_targets_shifts_neighbors_cleanly() {
        assert_eq!(slide_targets(4, 0, 2), vec![2., -1., -1., 0.]);
        assert_eq!(slide_targets(4, 3, 1), vec![0., 1., 1., -2.]);
        assert_eq!(slide_targets(4, 1, 1), vec![0., 0., 0., 0.]);
    }

    #[test]
    fn search_prefers_direct_matches_over_category_subtitles() {
        let hits = schema::search_entries("hello");
        assert!(hits.iter().any(|e| e.title == "App Lock, Privacy PIN & Windows Hello" && e.page == SettingsPage::Security));
        assert!(!schema::search_entries("appearance").is_empty());
    }

    #[test]
    fn normalize_zoom_start_accepts_empty_and_fit() {
        assert_eq!(normalize_zoom_start(""), "");
        assert_eq!(normalize_zoom_start("fit"), "");
        assert_eq!(normalize_zoom_start("top"), "top");
        assert_eq!(normalize_zoom_start("center"), "center");
    }

    #[test]
    fn is_violet_accent_detects_kuro_yomi_and_override() {
        assert!(is_violet_accent("", ""));
        assert!(is_violet_accent("nano", ""));
        assert!(is_violet_accent("kuro", ""));
        assert!(is_violet_accent("yomi", ""));
        assert!(is_violet_accent("amoled", "violet"));
        assert!(!is_violet_accent("kuro", "vermilion"));
        assert!(!is_violet_accent("amoled", ""));
        assert!(!is_violet_accent("paper", ""));
    }

    #[test]
    fn pick_different_combo_never_repeats_current() {
        let styles = 12;
        let glyphs = 24;
        for seed in [0u32, 1, 17, 287, 288, 9999] {
            for cur in [(0, 0), (5, 11), (11, 23)] {
                let next = pick_different_combo(cur.0, cur.1, styles, glyphs, seed);
                assert!(next.0 < styles && next.1 < glyphs);
                assert_ne!(next, cur, "seed {seed} repeated {cur:?}");
            }
        }
        assert_eq!(pick_different_combo(0, 0, 1, 1, 42), (0, 0));
    }

    #[test]
    fn doh_provider_label_maps_known_and_unknown_keys() {
        assert_eq!(doh_provider_label("cloudflare"), "Cloudflare");
        assert_eq!(doh_provider_label("quad9"), "Quad9");
        assert_eq!(doh_provider_label("custom"), "Custom");
        assert_eq!(doh_provider_label(""), "Off");
        assert_eq!(doh_provider_label("unknown"), "Off");
    }
}

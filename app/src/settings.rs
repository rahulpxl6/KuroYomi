use crate::catalog::small_button;
use crate::input::{InputEvent, TextInput};
use crate::sidebar::{item, ja};
use crate::store::{Store, SyncStatus};
use crate::{fonts, heading, theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Context, DragMoveEvent, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder, rgb,
    uniform_list,
};

pub enum SettingsEvent {
    ClearCovers,
}

impl EventEmitter<SettingsEvent> for Settings {}

fn insecure_http_url(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    let Some(rest) = trimmed.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', ':', '?']).next().unwrap_or_default();
    !matches!(host, "" | "localhost" | "127.0.0.1" | "::1" | "[::1]")
}
use std::time::{Duration, Instant};
use std::rc::Rc;
use std::cell::Cell;

const PAD: f32 = crate::ui::PAGE_PAD;
const ROW_H: f32 = 44.;
const SLIDE_MS: u64 = 220;
/// Each page's name, what it's for and its kanji.
const PAGES: [(&str, &str, &str); 6] = [
    ("Reading", "How chapters open and look while you read.", "読書"),
    ("Appearance", "Themes, accent colours, series pages and the fonts Nano+ uses.", "外観"),
    ("Library", "Where Nano+ opens, your categories and what stays hidden.", "書庫"),
    ("Downloads & storage", "Where chapters are saved and how much stays on disk.", "保存"),
    ("Accounts & sync", "Manage manga trackers, cross-device sync and library backups.", "同期"),
    ("Advanced", "Updates, Cloudflare checks and extension memory.", "詳細"),
];
const OK: u32 = 0x6FBF73;
const BUSY: u32 = 0xC9A24B;

struct DraggedCategory(i64);

struct CategoryDragPreview(SharedString, Rc<Cell<f32>>);

impl Render for CategoryDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let w = self.1.get();
        div()
            .w(if w > 0. { gpui::px(w) } else { u(480.) })
            .h(u(ROW_H))
            .px(u(12.))
            .flex()
            .items_center()
            .gap(u(12.))
            .rounded(u(10.))
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::line()))
            .shadow_lg()
            .font_family(fonts::sans())
            .text_size(u(14.))
            .text_color(rgb(theme::text()))
            .child(crate::sidebar::grip(1.))
            .child(self.0.clone())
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
                over as f32 - from as f32 // the open slot travels with the pointer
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

/// Searchable index mapping setting titles and keywords to their page index.
const SETTING_INDEX: &[(&str, &str, usize)] = &[
    ("Reading mode", "paged vertical continuous webtoon rtl ltr", 0),
    ("Page layout", "single double spread offset cover", 0),
    ("Page spacing", "gap vertical margin", 0),
    ("Split wide pages", "double spread landscape split rtl ltr", 0),
    ("Crop borders", "auto crop trim whitespace margin", 0),
    ("Reader background", "black white gray grey sepia", 0),
    ("Scale & column width", "fit width height zoom padding", 0),
    ("Webtoon side padding", "side margins padding vertical", 0),
    ("Brightness & tint", "dim warm sepia eye comfort night", 0),
    ("Tap zones", "standard kindle off touch click", 0),
    ("Zoom start & keep zoom", "pinch lock zoom level vertical", 0),
    ("Page preload", "prefetch cache ahead pages", 0),
    ("Mark read threshold", "percent progress complete chapter", 0),
    ("Mark duplicate chapters read", "duplicate scanlator chapters", 2),
    ("Skip duplicate chapters", "duplicate scanlator chapters", 0),
    ("Skip read chapters", "auto skip jump unread", 0),
    ("Auto-scroll", "speed scroll reading", 0),
    ("Reader HUD", "overlay chapter page percent bar", 0),
    ("Fullscreen", "f11 hide chrome borderless", 0),
    ("Incognito mode", "private history tracking pause", 0),
    ("Theme palette", "nano amoled paper catppuccin nord mihon green strawberry tokyo night cotton candy lavender", 1),
    ("Pure black dark mode", "amoled oled true black overlay", 1),
    ("Date format & timestamps", "relative date iso dmy mdy short", 1),
    ("Accent colour", "highlight preset hex", 1),
    ("Custom theme creator", "json import export colors", 1),
    ("Series page cover hero", "blur backdrop banner hide", 1),
    ("Cover-adaptive accent", "dynamic color tint series", 1),
    ("Fonts", "google fonts display sans mono download", 1),
    ("Startup page", "open library updates history", 2),
    ("Library display", "comfortable compact cover list card size", 2),
    ("Cover badges", "source language status unread downloads", 2),
    ("Scanlator display", "compact title full group", 2),
    ("Auto-link tracker", "prompt tracker add library", 2),
    ("Library refresh", "auto update schedule smart skip completed", 2),
    ("Local source", "cbz zip folder comicinfo local files", 2),
    ("Categories", "tabs default hidden reorder rename shelves", 2),
    ("Privacy PIN", "lock unlock hidden categories", 2),
    ("NSFW filter", "18+ mature hide sources categories", 2),
    ("Download folder", "path directory storage location", 3),
    ("Download format", "cbz folder archive images", 3),
    ("Download concurrency", "parallel queue threads 1 2 3 4", 3),
    ("Auto-delete read", "remove read chapters bookmarked keep manual excluded categories", 3),
    ("Download badge", "show count cover", 3),
    ("Disk usage & caches", "covers pages clear storage breakdown", 3),
    ("Trackers", "mal myanimelist anilist kitsu shikimori bangumi mangaupdates hikka mangabaka comick sign in token id refresh two-way marked read", 4),
    ("Rotate wide pages", "landscape spread rotate 90 portrait fit", 0),
    ("Zoom locks", "disable zoom in out vertical double tap", 0),
    ("Vertical tap zones", "invert smaller touch click vertical standard kindle", 0),
    ("Always show chapter transition", "preview adjacent chapter end card", 0),
    ("Force horizontal seekbar", "scrubber slider horizontal vertical", 0),
    ("Concurrent page downloads", "page threads parallel faster", 3),
    ("Skip queue on retry", "retry failed front jump queue", 3),
    ("Group queue by source", "group downloads source headers", 3),
    ("Auto-delete on library removal", "delete downloads remove library", 3),
    ("Discord Rich Presence", "rpc ipc local status reading application id client id", 4),
    ("SyncYomi", "sync devices server host api key", 4),
    ("Backup & restore", "tachibk mihon json native versioned export import auto schedule", 4),
    ("Windows Hello & App Lock", "fingerprint biometric pin lock idle dpapi encryption security", 2),
    ("CBZ archive password", "aes encryption password cbz download security", 3),
    ("Google Drive backup", "cloud oauth token drive upload restore backup", 4),
    ("Self-hosted Komga Kavita Suwayomi", "server enhanced tracker api key connect", 4),
    ("SyncYomi QR pairing", "qr code scan pair mobile phone json", 4),
    ("Continuous WebDAV sync", "auto sync background cloud nextcloud", 4),
    ("DNS-over-HTTPS (DoH)", "cloudflare google quad9 adguard dns privacy", 5),
    ("Data Saver compression", "bandwidth jpeg quality proxy wsrv images", 5),
    ("Clear cookies & WebView data", "cookies cache reset logout cloudflare", 5),
    ("Diagnostic bundle & log level", "zip logs debug warn error redact export", 5),
    ("MangaDex auto-renew auth", "oauth refresh token mangadex renew", 5),
    ("OCR language (Windows Media OCR)", "japanese korean english yomitan jisho naver guided panels", 0),
    ("Dynamic & source categories", "smart category query tracker status filter reading completed plan to read on hold dropped", 2),
    ("Trusted unknown extensions", "sideload revoke jar extension security", 5),
    ("Year in Review & Downloaded KPI", "stats recap 2026 share copy downloaded", 2),
    ("Local ComicInfo dates & custom cover", "xml year month day cover upload hidden folder", 2),
    ("Panorama view & Timeline pagination", "updates history panorama started load more", 2),
    ("Updates", "check release version github", 5),
    ("Cloudflare solver", "flaresolverr bypass url network", 5),
    ("Custom User-Agent", "user-agent ua browser header network", 5),
    ("Redact logs", "privacy headers tokens cookies", 5),
    ("Maintenance", "reindex downloads clear database non-library reset reader export csv markdown refresh covers", 5),
    ("Tag priority sorting", "tags genres sort library", 2),
    ("Empty categories", "hide show filter search", 2),
    ("Smart scale", "webtoon wide monitor column vertical", 0),
    ("Double-page invert & margin", "center gutter spread swap", 0),
    ("Tap zones overlay", "guide click areas paged", 0),
    ("Time format & sidebar", "12h 24h clock hide updates history feed", 1),
    ("WebDAV backup", "cloud nextcloud owncloud sync tachibk", 4),
    ("Extension host memory", "jvm heap ram", 5),
    ("Auto Webtoon Mode", "manhwa long strip vertical automatic", 0),
    ("Split tall webtoon images", "tile gpu tall vertical performance", 0),
    ("Aggressively load pages", "background prefetch whole chapter", 0),
    ("Auto download while reading", "download ahead upcoming offline", 0),
    ("Disable vertical zoom", "lock zoom webtoon scroll", 0),
    ("Preserve position on read", "keep page reopened read chapter", 0),
    ("Reader bottom buttons", "toolbar customize bookmark auto-scroll zoom", 0),
    ("Skip filtered chapters", "scanlator hidden skip", 0),
    ("Fetch metadata & chapters on add", "skip add library fast", 2),
    ("Smart Update", "schedule interval predict median skip", 2),
    ("Download new chapters", "auto download refresh library", 3),
    ("Automatic backups", "schedule retain count folder daily weekly", 4),
    ("Folders & tools", "data logs crash", 5),
];

pub struct Settings {
    store: Entity<Store>,
    page: usize,
    search: Entity<TextInput>,
    search_query: String,
    /// Shows "Cleared" on the button until the next visit.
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
    maint_note: String,
    confirm_maint: Option<&'static str>,
    new_category: Entity<TextInput>,
    editing_cat: Option<i64>,
    rename_cat: Entity<TextInput>,
    /// Live disk usage (downloads, cover cache, page cache) computed off the UI thread.
    disk_usage: Option<(u64, u64, u64)>,
    disk_loading: bool,
    disk_dir: String,
    /// The tracker waiting on the browser, and what the last sign-in said.
    signing_in: Option<i64>,
    track_note: String,
    /// The username and password tracker whose sign-in form is open.
    login_open: Option<i64>,
    login_user: Entity<TextInput>,
    login_pass: Entity<TextInput>,
    /// What the last export or import said.
    backup_note: String,
    font_open: Option<usize>,
    font_files: Vec<String>,
    font_matches: Vec<&'static str>,
    font_search: Entity<TextInput>,
    downloading: Vec<&'static str>,
    font_failed: Option<(&'static str, String)>,
    cat_drag: Option<CatDrag>,
    /// Used for animating category sliding.
    cat_moves: usize,
    cat_w: Rc<Cell<f32>>,
    last_page: usize,
    custom_open: bool,
    custom_name: Entity<TextInput>,
    custom_bg: Entity<TextInput>,
    custom_surface: Entity<TextInput>,
    custom_accent: Entity<TextInput>,
    custom_import: Entity<TextInput>,
    custom_light: bool,
    custom_note: String,
    pin_input: Entity<TextInput>,
    pin_note: String,
    hello_status: Option<crate::security::HelloAvailability>,
    hello_note: String,
    cbz_pw_input: Entity<TextInput>,
    gdrive_token_input: Entity<TextInput>,
    gdrive_note: String,
    sh_url_input: Entity<TextInput>,
    sh_user_input: Entity<TextInput>,
    sh_key_input: Entity<TextInput>,
    sh_note: String,
    doh_url_input: Entity<TextInput>,
    ds_proxy_input: Entity<TextInput>,
    md_rt_input: Entity<TextInput>,
    md_note: String,
    cookie_note: String,
    qr_open: bool,
    auto_backup_note: String,
    scroll: gpui::ScrollHandle,
    font_scroll: gpui::UniformListScrollHandle,
}

impl Settings {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let plain = |placeholder: &str, text: &str, cx: &mut Context<Self>| {
            let (placeholder, text) = (placeholder.to_string(), text.to_string());
            cx.new(|cx| {
                let mut t = TextInput::new(placeholder, cx);
                t.text = text;
                t.icon = false;
                t
            })
        };
        let field = |placeholder: &str, text: &str, cx: &mut Context<Self>| {
            let input = plain(placeholder, text, cx);
            cx.subscribe(&input, |this, _, _: &InputEvent, cx| this.sync_now(cx)).detach();
            input
        };
        let cfg = store.read(cx).sync_config().clone();
        let sync_host = field("http://your-server:8282", &cfg.host, cx);
        let sync_key = field("Enter API key", &cfg.key, cx);
        sync_key.update(cx, |i, _| i.secret = true);
        let url = store.read(cx).solver_url().to_string();
        let solver = plain("Optional, e.g. http://your-server:8191", &url, cx);
        let ua_text = store.read(cx).prefs().custom_user_agent.clone();
        let ua_input = plain("Optional custom User-Agent string", &ua_text, cx);
        cx.observe(&ua_input, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            let val = input.read(cx).text.clone();
            crate::set_custom_user_agent(&val);
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.custom_user_agent = val));
        })
        .detach();
        let discord_id_text = store.read(cx).prefs().discord_client_id.clone();
        let discord_id_input = plain("Optional Discord Application ID (no token)", &discord_id_text, cx);
        cx.observe(&discord_id_input, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            let val = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.discord_client_id = val));
        })
        .detach();
        let tag_sort_text = store.read(cx).prefs().tag_sort_tags.clone();
        let tag_sort_input = plain("e.g. Manhwa, Action, Fantasy", &tag_sort_text, cx);
        cx.observe(&tag_sort_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let val = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.tag_sort_tags = val));
        })
        .detach();
        let wd_url = store.read(cx).prefs().webdav_url.clone();
        let wd_user = store.read(cx).prefs().webdav_user.clone();
        let wd_pass = store.read(cx).prefs().webdav_pass.clone();
        let webdav_url = plain("https://dav.example.com/backups/", &wd_url, cx);
        let webdav_user = plain("Username (optional)", &wd_user, cx);
        let webdav_pass = plain("Password (optional)", &wd_pass, cx);
        webdav_pass.update(cx, |i, _| i.secret = true);
        cx.observe(&webdav_url, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_url = v));
        }).detach();
        cx.observe(&webdav_user, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_user = v));
        }).detach();
        cx.observe(&webdav_pass, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_pass = v));
        }).detach();
        // The field has no change event, so save it whenever it redraws.
        cx.observe(&solver, |this, input, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            let url = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.set_solver_url(&url, cx));
        })
        .detach();
        let new_category = plain("New category name", "", cx);
        cx.subscribe(&new_category, |this, _, _: &InputEvent, cx| this.add_category(cx)).detach();
        let rename_cat = plain("Category name", "", cx);
        rename_cat.update(cx, |i, _| i.compact = true);
        cx.subscribe(&rename_cat, |this, _, _: &InputEvent, cx| this.commit_rename_category(cx)).detach();
        let login_user = plain("Username", "", cx);
        let login_pass = plain("Password", "", cx);
        login_pass.update(cx, |i, _| i.secret = true);
        for input in [&login_user, &login_pass] {
            cx.subscribe(input, |this, _, _: &InputEvent, cx| this.password_sign_in(cx)).detach();
        }
        let font_search = plain("Search Google Fonts", "", cx);
        cx.observe(&font_search, |this, _, cx| this.filter_fonts(cx)).detach();
        let custom_name = plain("Theme name", "Midnight", cx);
        let custom_bg = plain("#10141E", "#10141E", cx);
        let custom_surface = plain("#192030", "#192030", cx);
        let custom_accent = plain("#4C9BFF", "#4C9BFF", cx);
        let custom_import = plain("Paste theme JSON…", "", cx);
        let pin_input = plain("Enter PIN", "", cx);
        pin_input.update(cx, |i, _| i.secret = true);
        let p_init = store.read(cx).prefs().clone();
        let cbz_pw_input = plain("Optional CBZ AES-256 password", &p_init.cbz_password, cx);
        cbz_pw_input.update(cx, |i, _| i.secret = true);
        cx.observe(&cbz_pw_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.cbz_password = v));
        }).detach();
        let gdrive_token_input = plain("OAuth access token (drive.appdata scope)", &p_init.gdrive_token, cx);
        gdrive_token_input.update(cx, |i, _| i.secret = true);
        cx.observe(&gdrive_token_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.gdrive_token = v));
        }).detach();
        let sh_url_input = plain("https://komga.example.com", &p_init.self_hosted_url, cx);
        let sh_user_input = plain("Username (optional)", &p_init.self_hosted_user, cx);
        let sh_key_input = plain("API key / password / token", &p_init.self_hosted_key, cx);
        sh_key_input.update(cx, |i, _| i.secret = true);
        cx.observe(&sh_url_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.self_hosted_url = v));
        }).detach();
        cx.observe(&sh_user_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.self_hosted_user = v));
        }).detach();
        cx.observe(&sh_key_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.self_hosted_key = v));
        }).detach();
        let doh_url_input = plain("https://dns.example.com/dns-query", &p_init.doh_url, cx);
        cx.observe(&doh_url_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.doh_url = v));
        }).detach();
        let ds_proxy_input = plain("Optional proxy (e.g. https://wsrv.nl/)", &p_init.data_saver_proxy, cx);
        cx.observe(&ds_proxy_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.data_saver_proxy = v));
        }).detach();
        let md_rt_input = plain("Optional MangaDex refresh token", &p_init.mangadex_refresh_token, cx);
        md_rt_input.update(cx, |i, _| i.secret = true);
        cx.observe(&md_rt_input, |this, input, cx| {
            if input.read(cx).is_composing() { return }
            let v = input.read(cx).text.clone();
            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.mangadex_refresh_token = v));
        }).detach();
        let search = cx.new(|cx| TextInput::new("Search settings…", cx));
        cx.observe(&search, |this, input, cx| {
            let q = input.read(cx).text.trim().to_lowercase();
            if q != this.search_query {
                this.search_query = q;
                cx.notify();
            }
        })
        .detach();
        Settings {
            scroll: Default::default(),
            font_scroll: Default::default(),
            store,
            page: 0,
            last_page: usize::MAX,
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
            maint_note: String::new(),
            confirm_maint: None,
            new_category,
            editing_cat: None,
            rename_cat,
            disk_usage: None,
            disk_loading: false,
            disk_dir: String::new(),
            signing_in: None,
            track_note: String::new(),
            login_open: None,
            login_user,
            login_pass,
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
            pin_input,
            pin_note: String::new(),
            hello_status: None,
            hello_note: String::new(),
            cbz_pw_input,
            gdrive_token_input,
            gdrive_note: String::new(),
            sh_url_input,
            sh_user_input,
            sh_key_input,
            sh_note: String::new(),
            doh_url_input,
            ds_proxy_input,
            md_rt_input,
            md_note: String::new(),
            cookie_note: String::new(),
            qr_open: false,
            auto_backup_note: String::new(),
        }
    }

    fn add_category(&mut self, cx: &mut Context<Self>) {
        let name = self.new_category.read(cx).text.clone();
        self.store.update(cx, |s, cx| s.add_category(&name, cx));
        self.new_category.update(cx, |i, cx| i.clear(cx));
        crate::sync::run(self.store.clone(), cx);
    }

    fn commit_rename_category(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing_cat.take() else { return };
        let name = self.rename_cat.read(cx).text.trim().to_string();
        if !name.is_empty() && self.store.update(cx, |s, cx| s.rename_category(id, &name, cx)) {
            crate::sync::run(self.store.clone(), cx);
        }
        cx.notify();
    }

    fn refresh_disk_usage(&mut self, dir_key: String, cx: &mut Context<Self>) {
        if self.disk_loading {
            return;
        }
        self.disk_loading = true;
        self.disk_dir = dir_key;
        let downloads_dir = crate::downloads::dir();
        let covers_dir = crate::covers::cache_dir().map(std::path::Path::to_path_buf);
        let pages_dir = crate::page_cache::dir().map(std::path::Path::to_path_buf);
        cx.spawn(async move |this, cx| {
            let sizes = cx
                .background_executor()
                .spawn(async move {
                    let dl = downloads_dir.as_deref().map(crate::downloads::dir_size).unwrap_or(0);
                    let cv = covers_dir.as_deref().map(crate::downloads::dir_size).unwrap_or(0);
                    let pg = pages_dir.as_deref().map(crate::downloads::dir_size).unwrap_or(0);
                    (dl, cv, pg)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.disk_loading = false;
                this.disk_usage = Some(sizes);
                cx.notify();
            });
        })
        .detach();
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
        cx.refresh_windows();
    }

    fn drag_category_to(&mut self, from: usize, over: usize, n: usize, cx: &mut Context<Self>) {
        let target = slide_targets(n, from, over);
        let drag = self.cat_drag.get_or_insert_with(||
            CatDrag { from, over: from, slots: vec![(0., 0.); n], since: Instant::now() }
        );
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

    /// Sends what's typed in the sign-in form to password or bearer-token trackers.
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
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                if is_token {
                    crate::track::token_login(tracker, &pass)
                } else {
                    crate::track::password_login(tracker, &user, &pass)
                }
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.signing_in = None;
                this.track_note = match result {
                    Ok(login) => {
                        this.store.update(cx, |s, cx| s.set_login(tracker, Some(login), cx));
                        this.login_open = None;
                        for input in [&this.login_user, &this.login_pass] {
                            input.update(cx, |i, cx| i.clear(cx));
                        }
                        String::new()
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the site's sign-in page and waits on its own thread for the browser to come back.
    fn sign_in(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (url, state, verifier) = match crate::track::login_url(tracker) {
            Ok(x) => x,
            Err(e) => {
                self.track_note = e;
                return cx.notify();
            }
        };
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::track::finish_login(tracker, &state, &verifier));
        });
        cx.open_url(&url);
        self.signing_in = Some(tracker);
        self.track_note = format!("Finish signing in to {} in your browser…", crate::track::name(tracker));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Signing in stopped.".into()));
            let _ = this.update(cx, |this, cx| {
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
        })
        .detach();
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        let (bytes, count) = match self.store.read(cx).backup() {
            Ok(x) => x,
            Err(e) => {
                self.backup_note = e;
                return cx.notify();
            }
        };
        let home = std::env::home_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some("nano.tachibk"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let note = match std::fs::write(&path, bytes) {
                Ok(()) => format!("Saved {count} series to {}", path.display()),
                Err(e) => format!("Couldn't save the backup: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.backup_note = note;
                cx.notify();
            });
        })
        .detach();
    }

    fn export_backup_json(&mut self, cx: &mut Context<Self>) {
        let (bytes, count) = match self.store.read(cx).backup_json() {
            Ok(x) => x,
            Err(e) => {
                self.backup_note = e;
                return cx.notify();
            }
        };
        let home = std::env::home_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some("nanoyomi-plus-backup.json"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let note = match std::fs::write(&path, bytes) {
                Ok(()) => format!("Saved {count} series (JSON v1, no secrets) to {}", path.display()),
                Err(e) => format!("Couldn't save the backup: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.backup_note = note;
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_downloads(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| set_downloads(&this.store, cx, |p| p.download_dir = crate::portable::stored(&path)));
        })
        .detach();
    }

    fn import_backup(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                let restored = std::fs::read(&path).map_err(|e| format!("Couldn't open the file: {e}")).and_then(|b| this.store.update(cx, |s, cx| s.restore(b, cx)));
                this.backup_note = match restored {
                    Ok(n) => {
                        crate::sync::run(this.store.clone(), cx);
                        format!("Restored {n} series")
                    }
                    Err(e) => e,
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn scan_fonts(&mut self, cx: &mut Context<Self>) {
        fonts::load(cx);
        self.font_files = fonts::files();
        self.filter_fonts(cx);
    }

    fn filter_fonts(&mut self, cx: &mut Context<Self>) {
        let query = self.font_search.read(cx).text.trim().to_lowercase();
        self.font_matches = fonts::google().iter().copied().filter(|n| n.to_lowercase().contains(&query)).collect();
        cx.notify();
    }

    fn download_font(&mut self, name: &'static str, cx: &mut Context<Self>) {
        if self.downloading.contains(&name) {
            return;
        }
        self.downloading.push(name);
        self.font_failed = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { fonts::download(name) }).await;
            let _ = this.update(cx, |this, cx| {
                this.downloading.retain(|n| *n != name);
                match result {
                    Ok(_) => this.scan_fonts(cx),
                    Err(e) => this.font_failed = Some((name, e)),
                }
                cx.notify();
            });
        })
        .detach();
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

    fn pick_local_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose local source folder".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.local_dir = crate::portable::stored(&path)));
            });
        })
        .detach();
    }

    fn pick_backup_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose backup folder".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_dir = crate::portable::stored(&path)));
            });
        })
        .detach();
    }

    fn create_custom_theme(&mut self, cx: &mut Context<Self>) {
        let name = self.custom_name.read(cx).text.trim().to_string();
        if name.is_empty() {
            self.custom_note = "Enter a theme name.".into();
            return cx.notify();
        }
        let Some(bg) = theme::parse_hex_color(&self.custom_bg.read(cx).text) else {
            self.custom_note = "Background must be a 6-digit hex colour like #10141E.".into();
            return cx.notify();
        };
        let Some(surface) = theme::parse_hex_color(&self.custom_surface.read(cx).text) else {
            self.custom_note = "Surface must be a 6-digit hex colour like #192030.".into();
            return cx.notify();
        };
        let Some(accent) = theme::parse_hex_color(&self.custom_accent.read(cx).text) else {
            self.custom_note = "Accent must be a 6-digit hex colour like #4C9BFF.".into();
            return cx.notify();
        };
        let slug: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let id = format!("custom-{slug}");
        let mut list = theme::custom_themes();
        list.retain(|t| t.id != id);
        list.push(theme::CustomTheme::from_palette(id.clone(), name, self.custom_light, bg, surface, accent));
        let json = serde_json::to_string(&list).unwrap_or_default();
        theme::set_custom_themes(&json);
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.custom_themes_json = json;
                p.theme = id.clone();
                p.accent.clear();
            })
        });
        theme::apply(&id, "");
        self.custom_note = "Custom theme created and applied.".into();
        cx.refresh_windows();
    }

    fn delete_custom_theme(&mut self, id: String, cx: &mut Context<Self>) {
        let mut list = theme::custom_themes();
        list.retain(|t| t.id != id);
        let json = serde_json::to_string(&list).unwrap_or_default();
        theme::set_custom_themes(&json);
        let (next_theme, next_accent) = {
            let p = self.store.read(cx).prefs();
            (if p.theme == id { "nano".into() } else { p.theme.clone() }, p.accent.clone())
        };
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                p.custom_themes_json = json;
                p.theme = next_theme.clone();
            })
        });
        theme::apply(&next_theme, &next_accent);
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
        let id = parsed.id.trim().to_string();
        if id.is_empty() || parsed.name.trim().is_empty() {
            self.custom_note = "Theme JSON must include non-empty \"id\" and \"name\".".into();
            return cx.notify();
        }
        let colors = [
            parsed.bg, parsed.panel_bg, parsed.surface, parsed.hover, parsed.border,
            parsed.rule, parsed.line, parsed.text, parsed.body, parsed.muted,
            parsed.faint, parsed.accent, parsed.accent_text, parsed.wash,
        ];
        if colors.iter().any(|&c| c > 0xFF_FFFF) {
            self.custom_note = "Theme JSON colors must be 24-bit RGB values (0x000000–0xFFFFFF).".into();
            return cx.notify();
        }
        let mut parsed = parsed;
        parsed.id = id.clone();
        let mut list = theme::custom_themes();
        list.retain(|t| t.id != id);
        list.push(parsed);
        let json = serde_json::to_string(&list).unwrap_or_default();
        theme::set_custom_themes(&json);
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
        cx.refresh_windows();
    }

    fn set_pin(&mut self, cx: &mut Context<Self>) {
        let pin = self.pin_input.read(cx).text.trim().to_string();
        if pin.len() < 4 {
            self.pin_note = "Use at least 4 characters for the PIN.".into();
            return cx.notify();
        }
        let hash = crate::store::pin_hash(&pin);
        self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash = hash));
        self.pin_input.update(cx, |i, cx| i.clear(cx));
        self.pin_note = "Privacy PIN saved.".into();
        cx.notify();
    }

    fn sync_now(&mut self, cx: &mut Context<Self>) {
        let (host, key) = (self.sync_host.read(cx).text.clone(), self.sync_key.read(cx).text.clone());
        self.store.update(cx, |s, cx| s.set_sync_account(&host, &key, cx));
        crate::sync::run(self.store.clone(), cx);
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cat_drag.is_some() && !cx.has_active_drag() {
            self.cat_drag = None;
        }

        let folder = crate::downloads::dir().map(|d| d.display().to_string()).unwrap_or_default();
        let entered_storage = self.page == 3 && self.last_page != 3;
        self.last_page = self.page;
        if self.page == 3 && !self.disk_loading && (entered_storage || self.disk_usage.is_none() || self.disk_dir != folder) {
            self.refresh_disk_usage(folder.clone(), cx);
        }
        let usage = self.disk_usage;
        let size_note = |bytes: Option<u64>| match bytes {
            Some(b) => format!(" Currently using {}.", crate::downloads::format_bytes(b)),
            None if self.disk_loading => " Calculating size…".into(),
            None => String::new(),
        };
        let total_used = usage.map(|(a, b, c)| a + b + c).unwrap_or(0);
        let usage_bar = {
            let (dl, cv, pg) = usage.unwrap_or((0, 0, 0));
            let denom = total_used.max(1) as f32;
            let bar = if total_used == 0 {
                div().w_full().h(u(8.)).rounded(u(4.)).bg(rgb(theme::hover()))
            } else {
                div()
                    .w_full()
                    .h(u(8.))
                    .rounded(u(4.))
                    .bg(rgb(theme::hover()))
                    .overflow_hidden()
                    .flex()
                    .when(dl > 0, |d| d.child(div().h_full().w(gpui::relative((dl as f32 / denom).max(0.02))).bg(rgb(theme::accent()))))
                    .when(cv > 0, |d| d.child(div().h_full().w(gpui::relative((cv as f32 / denom).max(0.02))).bg(rgb(0x4C9BFF))))
                    .when(pg > 0, |d| d.child(div().h_full().w(gpui::relative((pg as f32 / denom).max(0.02))).bg(rgb(0x34D399))))
            };
            let legend = |color: u32, name: &'static str, bytes: Option<u64>| {
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .child(div().size(u(8.)).rounded(u(2.)).bg(rgb(color)))
                    .child(format!("{name}: {}", bytes.map(crate::downloads::format_bytes).unwrap_or_else(|| "…".into())))
            };
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label("Disk usage", if usage.is_some() { format!("Total used: {}", crate::downloads::format_bytes(total_used)) } else { "Calculating sizes…".into() }))
                        .child(small_button("disk-refresh", if self.disk_loading { "Scanning…" } else { "Refresh" }, false).on_click(cx.listener(|this, _, _, cx| {
                            let d = crate::downloads::dir().map(|p| p.display().to_string()).unwrap_or_default();
                            this.refresh_disk_usage(d, cx);
                        }))),
                )
                .child(bar)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(u(16.))
                        .child(legend(theme::accent(), "Downloads", usage.map(|u| u.0)))
                        .child(legend(0x4C9BFF, "Cover cache", usage.map(|u| u.1)))
                        .child(legend(0x34D399, "Page cache", usage.map(|u| u.2))),
                )
        };
        let clear = small_button("covers-clear", if self.covers_cleared { "Cleared" } else { "Clear" }, false).on_click(cx.listener(|this, _, _, cx| {
            crate::covers::clear_cache();
            cx.emit(SettingsEvent::ClearCovers);
            this.covers_cleared = true;
            this.disk_usage = None;
            cx.notify();
        }));
        let open_covers = small_button("covers-open", "Open", false).on_click(|_, _, _| {
            if let Some(d) = crate::covers::cache_dir() {
                crate::open_folder(d);
            }
        });
        let storage = row(
            "Cover cache",
            format!(
                "Covers are kept for a week, so sites aren’t asked (or verified) again. Clear to fetch every cover fresh.{}",
                size_note(usage.map(|u| u.1))
            ),
            div().child(open_covers).child(clear),
        );
        let cap = self.store.read(cx).page_cache_mb();
        let caps = crate::page_cache::CAPS_MB.map(|mb| {
            let label = if mb >= 1024 { format!("{} GB", mb / 1024) } else { format!("{mb} MB") };
            let store = self.store.clone();
            small_button(("page-cap", mb as usize), "", mb == cap)
                .child(label)
                .on_click(move |_, _, cx| store.update(cx, |s, cx| s.set_page_cache_mb(mb, cx)))
        });
        let clear_pages = small_button("pages-clear", if self.pages_cleared { "Cleared" } else { "Clear" }, false).on_click(cx.listener(|this, _, _, cx| {
            crate::page_cache::clear();
            this.pages_cleared = true;
            this.disk_usage = None;
            cx.notify();
        }));
        let open_pages = small_button("pages-open", "Open", false).on_click(|_, _, _| {
            if let Some(d) = crate::page_cache::dir() {
                crate::open_folder(d);
            }
        });
        let pages = row(
            "Page cache",
            format!("Read pages stay on disk, up to the limit.{}", size_note(usage.map(|u| u.2))),
            div().flex_wrap().children(caps).child(open_pages).child(clear_pages),
        );

        let (categories, default_cat, hidden_cats, cat_counts) = {
            let store = self.store.read(cx);
            let cats = store.categories();
            let mut counts: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
            for s in store.library() {
                for &cid in &s.categories {
                    *counts.entry(cid).or_default() += 1;
                }
            }
            let prefs = store.prefs();
            (cats, prefs.default_category, prefs.hidden_categories.clone(), counts)
        };
        let category_ids: Vec<i64> = categories.iter().map(|c| c.id).collect();
        let slots: Vec<(f32, f32)> = self.cat_drag.as_ref().map(|d| d.slots.clone()).unwrap_or_default();
        let held = self.cat_drag.as_ref().map(|d| d.from);
        let moves = self.cat_moves;
        let preview_w = self.cat_w.clone();

        let category_rows = categories.into_iter().enumerate().map(|(i, c)| {
            let id = c.id;
            let name: SharedString = c.name.clone().into();
            let raw_name = c.name.clone();
            let count = cat_counts.get(&id).copied().unwrap_or(0);
            let is_default = default_cat == Some(id);
            let is_hidden = hidden_cats.contains(&id);
            let editing = self.editing_cat == Some(id);
            let (a, b) = slots.get(i).copied().unwrap_or((0., 0.));
            let (preview_name, preview_w) = (name.clone(), preview_w.clone());

            let center = if editing {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().max_w(u(260.)).child(self.rename_cat.clone()))
                    .child(small_button(("rename-save", id as usize), "Save", true).on_click(cx.listener(|this, _, _, cx| this.commit_rename_category(cx))))
                    .child(small_button(("rename-cancel", id as usize), "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
                        this.editing_cat = None;
                        cx.notify();
                    })))
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().font_family(fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(count.to_string()))
                    .into_any_element()
            };

            let row = div()
                .id(("category-row", id as usize))
                .size_full()
                .flex()
                .items_center()
                .gap(u(8.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .text_size(u(14.))
                .when(!editing, |d| d.cursor(gpui::CursorStyle::OpenHand))
                // The slot the held row came from stays open and faint
                .when(held == Some(i), |d| d.opacity(0.3))
                .child(crate::sidebar::grip(1.))
                .child(center)
                .when(!editing, |d| {
                    d.child(
                        small_button(("rename-category", id as usize), "Rename", false).on_click(cx.listener(move |this, _, window, cx| {
                            this.editing_cat = Some(id);
                            let val = raw_name.clone();
                            this.rename_cat.update(cx, |i, cx| {
                                i.set_text(val, cx);
                                i.focus(window, cx);
                            });
                            cx.notify();
                        })),
                    )
                    .child(
                        small_button(("default-category", id as usize), "Default", is_default).on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| p.default_category = if p.default_category == Some(id) { None } else { Some(id) })
                            });
                        })),
                    )
                    .child(
                        small_button(("hide-category", id as usize), if is_hidden { "Hidden" } else { "Hide" }, is_hidden).on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| match p.hidden_categories.iter().position(|x| *x == id) {
                                    Some(pos) => drop(p.hidden_categories.remove(pos)),
                                    None => p.hidden_categories.push(id),
                                })
                            });
                        })),
                    )
                })
                .child(
                    small_button(("delete-category", id as usize), "Delete", false).on_click(cx.listener(move |this, _, _, cx| {
                        if this.editing_cat == Some(id) {
                            this.editing_cat = None;
                        }
                        this.store.update(cx, |s, cx| s.remove_category(id, cx));
                        crate::sync::run(this.store.clone(), cx);
                    })),
                )
                .on_drag(DraggedCategory(id), move |_, _, _, cx| {
                    cx.new(|_| CategoryDragPreview(preview_name.clone(), preview_w.clone()))
                });

            // Slides from where the row was to where it's going. A new id each move restarts it.
            div()
                .relative()
                .w_full()
                .h(u(ROW_H))
                .child(row)
                .with_animation(
                    SharedString::from(format!("cat-slide-{i}-{moves}")),
                    Animation::new(Duration::from_millis(SLIDE_MS)).with_easing(gpui::ease_out_quint()),
                    move |d, t| d.top(u((a + (b - a) * t) * ROW_H)),
                )
        });

        let (drag_ids, drop_ids) = (category_ids.clone(), category_ids);
        let list = div()
            .w_full()
            .relative()
            // The pointer's Y picks the slot, and the rows slide to open it
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedCategory>, _, cx| {
                this.cat_w.set(f32::from(ev.bounds.size.width));
                let n = drag_ids.len();
                let Some(from) = drag_ids.iter().position(|id| *id == ev.drag(cx).0) else { return };
                let over = if ev.bounds.contains(&ev.event.position) {
                    let row = f32::from(ev.event.position.y - ev.bounds.origin.y) / f32::from(u(ROW_H));
                    (row.floor().max(0.) as usize).min(n - 1)
                } else {
                    from // outside the list nothing would drop, so show nothing moving
                };
                this.drag_category_to(from, over, n, cx);
            }))
            .on_drop(cx.listener(move |this, from: &DraggedCategory, _, cx| {
                let over = this.cat_drag.take().map(|d| d.over);
                this.cat_moves += 1;
                if let Some(to) = over.and_then(|i| drop_ids.get(i).copied()).filter(|to| *to != from.0) {
                    // The rows already sit in their new places, so the reorder lands without a jump
                    this.store.update(cx, |s, cx| s.reorder_category(from.0, to, cx));
                    crate::sync::run(this.store.clone(), cx);
                }
                cx.notify();
            }))
            .children(category_rows);

        let categories = div()
            .w_full()
            .pb(u(12.))
            .child(list)
            .child(
                div()
                    .pt(u(12.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().max_w(u(420.)).child(self.new_category.clone()))
                    .child(action("add-category", "", "Add", false).on_click(cx.listener(|this, _, _, cx| this.add_category(cx)))),
            );
        let auto = self.store.read(cx).prefs().auto_download;
        let downloads = row(
            "Download new chapters",
            format!("Save new library chapters for offline reading.{}", size_note(usage.map(|u| u.0))),
            div().child(
                crate::ui::toggle_switch("auto-download-sw", auto, None).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_download = !auto))
                }),
            ),
        );
        let (custom, format) = { let p = self.store.read(cx).prefs(); (!p.download_dir.is_empty(), p.download_format) };
        let format_chip = |id: &'static str, label: &'static str, value: crate::downloads::Format, store: Entity<Store>| {
            small_button(id, label, format == value).on_click(move |_, _, cx| set_downloads(&store, cx, |p| p.download_format = value))
        };
        let location = row(
            "Downloads folder",
            format!("{folder}. Chapters already downloaded stay where they are."),
            div()
                .child(small_button("folder-open", "Open", false).on_click(|_, _, _| {
                    if let Some(d) = crate::downloads::dir() {
                        crate::open_folder(&d);
                    }
                }))
                .child(small_button("folder-change", "Change", false).on_click(cx.listener(|this, _, _, cx| this.pick_downloads(cx))))
                .children(custom.then(|| small_button("folder-reset", "Default", false).on_click({ let store = self.store.clone(); move |_, _, cx| set_downloads(&store, cx, |p| p.download_dir.clear()) }))),
        );
        let (dl_conc, dl_page_conc, dl_skip_retry, dl_group_src, auto_del, auto_del_keep, auto_del_remove) = {
            let p = self.store.read(cx).prefs();
            (
                if p.download_concurrency == 0 { 2 } else { p.download_concurrency },
                if p.download_page_concurrency == 0 { 2 } else { p.download_page_concurrency },
                p.download_skip_queue_retry,
                p.download_group_by_source,
                p.auto_delete_read,
                p.auto_delete_keep_bookmarked,
                p.auto_delete_on_remove,
            )
        };
        let concurrency_row = row(
            "Parallel chapter downloads",
            "How many chapters download simultaneously.",
            div().children([1u32, 2, 3, 4].map(|n| {
                let store = self.store.clone();
                small_button(("dl-conc", n as usize), n.to_string(), dl_conc == n)
                    .on_click(move |_, _, cx| {
                        crate::downloads::set_concurrency(n);
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_concurrency = n));
                    })
            })),
        );
        let page_conc_row = row(
            "Concurrent page downloads",
            "How many pages inside each chapter download at once.",
            div().children([1u32, 2, 3].map(|n| {
                let store = self.store.clone();
                small_button(("dl-pconc", n as usize), n.to_string(), dl_page_conc == n)
                    .on_click(move |_, _, cx| {
                        crate::downloads::set_page_concurrency(n);
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_page_concurrency = n));
                    })
            })),
        );
        let skip_retry_row = row(
            "Skip queue on retry",
            "Move retried failed downloads straight to the front of the waiting queue.",
            div().child(crate::ui::toggle_switch("dl-skip-retry-sw", dl_skip_retry, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| {
                    let next = !dl_skip_retry;
                    crate::downloads::set_skip_queue_retry(next);
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_skip_queue_retry = next));
                }
            })),
        );
        let group_src_row = row(
            "Group queue by source",
            "Show download queue entries grouped under uppercase source headers.",
            div().child(crate::ui::toggle_switch("dl-group-src-sw", dl_group_src, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| {
                    let next = !dl_group_src;
                    crate::downloads::get(cx).update(cx, |d, cx| d.set_group_by_source(next, cx));
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_group_by_source = next));
                }
            })),
        );
        let auto_del_remove_row = row(
            "Auto-delete on library removal",
            "Remove a series' downloaded files after removing it from your library (once Undo expires).",
            div().child(crate::ui::toggle_switch("adel-rm-sw", auto_del_remove, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_delete_on_remove = !auto_del_remove))
            })),
        );
        let auto_delete_row = row(
            "Auto-delete read chapters",
            "Remove downloaded chapter files automatically after you finish reading them.",
            div().child(crate::ui::toggle_switch("adel-sw", auto_del, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_delete_read = !auto_del))
            })),
        );
        let auto_delete_keep_row = row(
            "Keep bookmarked chapters",
            "Skip auto-deletion when a chapter is bookmarked.",
            div().child(crate::ui::toggle_switch("adel-keep-sw", auto_del_keep, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_delete_keep_bookmarked = !auto_del_keep))
            })),
        );
        let kind = row(
            "Download format",
            "Pages is a folder of images, as Mihon keeps them. CBZ is one archive per chapter. Applies to new downloads, and both read the same.",
            div().child(format_chip("format-pages", "Pages", crate::downloads::Format::Pages, self.store.clone())).child(format_chip("format-cbz", "CBZ", crate::downloads::Format::Cbz, self.store.clone())),
        );
        let badge_on = self.store.read(cx).prefs().download_badge;
        let badge = row(
            "Download badge",
            "Show how many chapters are downloaded on each Library cover.",
            div().child(crate::ui::toggle_switch("badge-sw", badge_on, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_badge = !badge_on))
            })),
        );
        let nsfw = self.store.read(cx).prefs().nsfw;
        let toggle = |id: &'static str, title: &'static str, note: &'static str, on: bool, locked: bool, nested: bool, flip: fn(&mut crate::store::Nsfw), store: Entity<Store>| {
            let row = checkbox(id, title, note, on, locked, nested);
            if locked { row } else { row.on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| flip(&mut p.nsfw)))) }
        };
        let parts: [(&'static str, &'static str, &'static str, crate::store::Area, fn(&mut crate::store::Nsfw)); 6] = [
            ("nsfw-library", "Library", "", crate::store::Area::Library, |n| n.library = !n.library),
            ("nsfw-updates", "Updates", "", crate::store::Area::Updates, |n| n.updates = !n.updates),
            ("nsfw-history", "History", "and Continue reading", crate::store::Area::History, |n| n.history = !n.history),
            ("nsfw-downloaded", "Downloaded", "", crate::store::Area::Downloaded, |n| n.downloaded = !n.downloaded),
            ("nsfw-sources", "Sources", "sidebar, Browse, search and palette", crate::store::Area::Sources, |n| n.sources = !n.sources),
            ("nsfw-extensions", "Installed extensions", "", crate::store::Area::Extensions, |n| n.extensions = !n.extensions),
        ];
        let nsfw_rows = div()
            .w_full()
            .py(u(10.))
            .flex()
            .flex_col()
            .child(toggle("nsfw-all", "Hide all NSFW", "Everything from sources the extension repos flag as 18+, in every place below.", nsfw.all, false, false, |n| n.all = !n.all, self.store.clone()))
            .child(
                div()
                    .ml(u(9.))
                    .mb(u(6.))
                    .pl(u(20.))
                    .border_l_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .flex_col()
                    .children(parts.map(|(id, title, note, area, flip)| toggle(id, title, note, nsfw.get(area), nsfw.all, true, flip, self.store.clone()))),
            )
            .child(
                div().mt(u(4.)).pt(u(10.)).border_t_1().border_color(rgb(theme::rule())).child(toggle(
                    "nsfw-mixed",
                    "Include mixed sources",
                    if nsfw.all || nsfw.library || nsfw.updates || nsfw.history || nsfw.downloaded || nsfw.sources || nsfw.extensions {
                        "Extensions that offer 18+ sources next to regular ones, like MangaDex, can't be split, so the whole extension counts."
                    } else {
                        "Turn on at least one area toggle above for this filter to take effect."
                    },
                    nsfw.mixed,
                    !(nsfw.all || nsfw.library || nsfw.updates || nsfw.history || nsfw.downloaded || nsfw.sources || nsfw.extensions),
                    false,
                    |n| n.mixed = !n.mixed,
                    self.store.clone(),
                )),
            );
        let marked = self.store.read(cx).prefs().nsfw_categories.clone();
        let cat_list = self.store.read(cx).categories();
        let category_rows: Vec<_> = cat_list
            .iter()
            .map(|c| {
                let (id, on, store) = (c.id, marked.contains(&c.id), self.store.clone());
                small_button(("nsfw-category", id as usize), c.name.clone(), on).when(on, |d| d.border_color(rgb(theme::accent()))).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| {
                        s.edit_prefs(cx, |p| match p.nsfw_categories.iter().position(|o| *o == id) {
                            Some(i) => _ = p.nsfw_categories.remove(i),
                            None => p.nsfw_categories.push(id),
                        })
                    })
                })
            })
            .collect();
        let nsfw_categories = div()
            .w_full()
            .py(u(10.))
            .flex()
            .flex_col()
            .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).child("NSFW categories"))
            .child(div().pt(u(2.)).pb(u(10.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("Series in a highlighted category are hidden wherever the options above hide NSFW, and the category's tab leaves the Library."))
            .child(div().flex().flex_wrap().gap(u(8.)).children(category_rows))
            .children(cat_list.is_empty().then(|| div().text_size(u(13.)).text_color(rgb(theme::faint())).child("No categories yet.")));
        let data = self.store.read(cx);
        // A category the Library hides opens on All, so show that as chosen
        let start_on = match data.prefs().start_on.as_str() {
            v if v.parse().is_ok_and(|id| data.hides_category(id)) => String::new(),
            v => v.to_string(),
        };
        let fixed = |value: &str, label: &str| (value.to_string(), label.to_string());
        let start_chips: Vec<_> = std::iter::once(fixed("", "Library"))
            .chain(cat_list.iter().filter(|c| !data.hides_category(c.id)).map(|c| (c.id.to_string(), c.name.clone())))
            .chain([fixed("updates", "Updates"), fixed("history", "History")])
            .enumerate()
            .map(|(i, (value, label))| {
                let (on, store) = (start_on == value, self.store.clone());
                small_button(("start-on", i), label, on).when(on, |d| d.border_color(rgb(theme::accent()))).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.start_on = value.clone()))
                })
            })
            .collect();
        let startup = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).child(format!("Open {} on", crate::ui::APP_NAME)))
            .child(div().pt(u(2.)).pb(u(10.)).text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("Where {} starts the next time you open it.", crate::ui::APP_NAME)))
            .child(div().flex().flex_wrap().gap(u(8.)).children(start_chips));
        let prefs = self.store.read(cx).prefs();
        let src_badge = prefs.show_source_badge;
        let mark_dups = prefs.mark_duplicates_read;
        let mark_duplicates_read = row(
            "Mark duplicate chapters read",
            "Mark matching releases by other scanlators when you finish a chapter or mark it read.",
            div().child(crate::ui::toggle_switch("mark_duplicates_read", mark_dups, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.mark_duplicates_read = !mark_dups))
            })),
        );
        let source_badges = row(
            "Source badges",
            "Show a circular source icon on Library covers.",
            div().child(crate::ui::toggle_switch("src-badge-sw", src_badge, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_source_badge = !src_badge))
            })),
        );
        let (hide_unread, show_lang, show_status, scan_disp, auto_link, auto_up_h, skip_comp, skip_unr, skip_ns, local_custom, pin_set) = {
            let p = self.store.read(cx).prefs();
            (p.hide_unread_badge, p.show_lang_badge, p.show_status_badge, p.scanlator_display.clone(), p.auto_link_tracker, p.auto_update_hours, p.update_skip_completed, p.update_skip_with_unread, p.update_skip_not_started, !p.local_dir.is_empty(), !p.privacy_pin_hash.is_empty())
        };
        let local_path = self.store.read(cx).local_dir();
        let extra_badges = row(
            "Extra cover badges",
            "Toggle unread count, language, and status pills on Library covers.",
            div()
                .flex_wrap()
                .child(small_button("b-unread", if !hide_unread { "✓ Unread" } else { "Unread" }, !hide_unread).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_unread_badge = !p.hide_unread_badge)) }))
                .child(small_button("b-lang", if show_lang { "✓ Language" } else { "Language" }, show_lang).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_lang_badge = !p.show_lang_badge)) }))
                .child(small_button("b-status", if show_status { "✓ Status" } else { "Status" }, show_status).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_status_badge = !p.show_status_badge)) })),
        );
        let scanlator_row = row(
            "Scanlator display",
            "How scanlation groups appear on chapter rows.",
            div().children([("", "Full"), ("title", "Group only"), ("compact", "Hidden")].map(|(val, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("scan-{lbl}")), lbl, scan_disp == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.scanlator_display = val.to_string())))
            })),
        );
        let auto_link_row = row(
            "Auto-link tracker",
            "Open the tracking picker automatically when adding a new series to your library.",
            div().child(crate::ui::toggle_switch("alink-sw", auto_link, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_link_tracker = !auto_link))
            })),
        );
        let auto_update_row = row(
            "Automatic library refresh",
            format!("Check sources for new chapters on a schedule while {} is open.", crate::ui::APP_NAME),
            div().children([(0u32, "Off"), (12, "12h"), (24, "Daily"), (72, "3 days")].map(|(h, lbl)| {
                let store = self.store.clone();
                small_button(("aup", h as usize), lbl, auto_up_h == h)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_update_hours = h)))
            })),
        );
        let smart_updates = row(
            "Smart update filters",
            "Skip series during library refreshes to keep updates fast.",
            div()
                .flex_wrap()
                .child(small_button("su-comp", if skip_comp { "✓ Completed" } else { "Completed" }, skip_comp).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_completed = !p.update_skip_completed)) }))
                .child(small_button("su-unr", if skip_unr { "✓ Has unread" } else { "Has unread" }, skip_unr).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_with_unread = !p.update_skip_with_unread)) }))
                .child(small_button("su-ns", if skip_ns { "✓ Not started" } else { "Not started" }, skip_ns).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_not_started = !p.update_skip_not_started)) })),
        );
        let local_source_row = row(
            "Local source folder",
            format!("{}. Place series subfolders with .cbz/.zip files or image folders inside.", local_path.display()),
            div()
                .child(small_button("local-open", "Open", false).on_click(move |_, _, _| crate::open_folder(&local_path)))
                .child(small_button("local-change", "Change", false).on_click(cx.listener(|this, _, _, cx| this.pick_local_dir(cx))))
                .children(local_custom.then(|| small_button("local-reset", "Default", false).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.local_dir.clear())) }))),
        );
        let privacy_pin_row = {
            if self.hello_status.is_none() {
                self.hello_status = Some(crate::security::HelloAvailability::NotAvailable);
                cx.spawn(async move |this, cx| {
                    let av = cx.background_executor().spawn(async move { crate::security::hello_availability() }).await;
                    let _ = this.update(cx, |this, cx| {
                        this.hello_status = Some(av);
                        cx.notify();
                    });
                }).detach();
            }
            let p_sec = self.store.read(cx).prefs().clone();
            let hello_av = self.hello_status.unwrap_or(crate::security::HelloAvailability::NotAvailable);
            let idle_mins = p_sec.app_lock_idle_mins;
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(label("Security, PIN & Windows Hello", "Hardened PBKDF2-HMAC-SHA256 PIN, Windows DPAPI secret storage for tokens/keys, optional App Lock, and Windows Hello biometric/PIN unlock."))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().w(u(200.)).child(self.pin_input.clone()))
                        .child(small_button("pin-save", if pin_set { "Update PIN" } else { "Set PIN" }, true).on_click(cx.listener(|this, _, _, cx| this.set_pin(cx))))
                        .children(pin_set.then(|| small_button("pin-clear", "Remove PIN", false).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash.clear()));
                            this.pin_note = "Privacy PIN removed.".into();
                            cx.notify();
                        }))))
                        .when(pin_set || p_sec.app_lock_hello, |d| {
                            d.child(small_button("lock-now-btn", "Lock now", false).on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(crate::LockApp), cx);
                            }))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(10.))
                        .child(crate::ui::toggle_switch("app-lock-sw", p_sec.app_lock_enabled, Some("Lock app on launch".into())).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_lock_enabled = !p.app_lock_enabled));
                        })))
                        .child(crate::ui::toggle_switch("app-hello-sw", p_sec.app_lock_hello, Some("Use Windows Hello (fingerprint / PIN)".into())).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_lock_hello = !p.app_lock_hello));
                        })))
                        .child(small_button("hello-test-btn", "Test Windows Hello", false).on_click(cx.listener(|this, _, _, cx| {
                            this.hello_note = "Checking Windows Hello…".into();
                            cx.notify();
                            cx.spawn(async move |this, cx| {
                                let res = cx.background_executor().spawn(async move {
                                    crate::security::verify_windows_hello("Verify Windows Hello for Nano+", None)
                                }).await;
                                let _ = this.update(cx, |this, cx| {
                                    this.hello_note = match res {
                                        crate::security::HelloResult::Verified => "Windows Hello verified ✓".into(),
                                        crate::security::HelloResult::Cancelled => "Cancelled.".into(),
                                        crate::security::HelloResult::Failed(e) => e,
                                    };
                                    cx.notify();
                                });
                            }).detach();
                        }))),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Auto-lock after idle:"))
                        .children([(0u32, "Launch only"), (5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "60 min")].into_iter().map(|(m, lbl)| {
                            let store = self.store.clone();
                            small_button(SharedString::from(format!("idle-lk-{m}")), lbl, idle_mins == m).on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_lock_idle_mins = m));
                            })
                        })),
                )
                .child(div().text_size(u(11.5)).text_color(rgb(if hello_av.is_available() { OK } else { theme::faint() })).child(hello_av.label()))
                .when(!self.hello_note.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.hello_note.clone())))
                .when(!self.pin_note.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::accent_text())).child(self.pin_note.clone())))
        };
        let prefs = self.store.read(cx).prefs();
        let current = (prefs.vertical_reader, prefs.right_to_left && !prefs.vertical_reader);
        let mode_chip = |id: &'static str, label: &'static str, value: (bool, bool), store: Entity<Store>| {
            small_button(id, label, current == value).on_click(move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.edit_prefs(cx, |p| {
                        p.vertical_reader = value.0;
                        if !value.0 {
                            p.right_to_left = value.1;
                        }
                    })
                })
            })
        };
        let reading = row(
            "Reading mode",
            "How chapters open. Press V in the reader to switch between paged and vertical.",
            div().child(mode_chip("mode-ltr", "Left to right", (false, false), self.store.clone())).child(mode_chip("mode-rtl", "Right to left", (false, true), self.store.clone())).child(mode_chip("mode-vertical", "Vertical", (true, false), self.store.clone())),
        );
        let paged_mode = !prefs.vertical_reader;
        let double = prefs.double_page;
        let layout_auto = prefs.reader_page_layout == "auto";
        let layout_chip = |id: &'static str, label: &'static str, auto: bool, value: bool, store: Entity<Store>| {
            let active = if auto { layout_auto } else { !layout_auto && double == value };
            small_button(id, label, active).on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                    if auto {
                        p.reader_page_layout = "auto".into();
                    } else {
                        p.reader_page_layout.clear();
                        p.double_page = value;
                    }
                }))
            })
        };
        let page_layout = row(
            "Page layout",
            "Show one page, two side by side, or switch automatically on wide windows. Press D in the reader to toggle.",
            div()
                .child(layout_chip("layout-single", "Single", false, false, self.store.clone()))
                .child(layout_chip("layout-double", "Double", false, true, self.store.clone()))
                .child(layout_chip("layout-auto", "Auto", true, false, self.store.clone())),
        );
        let shifted = prefs.shift_pages;
        let page_offset = row(
            "Page offset",
            "Show the first page alone in double mode, which moves every pair after it by one. Press O in the reader to toggle.",
            div().child(crate::ui::toggle_switch("offset-sw", shifted, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.shift_pages = !shifted))
            })),
        );
        let gap = prefs.page_gap;
        let gap_chips: Vec<_> = crate::reader::PAGE_GAPS
            .into_iter()
            .map(|(value, label)| {
                let store = self.store.clone();
                small_button(("page-gap", value as usize), label, gap == value)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.page_gap = value)))
            })
            .collect();
        let page_spacing = row(
            "Page spacing",
            "Space between side-by-side pages in double mode and between pages in vertical mode. Press G in the reader to cycle.",
            div().children(gap_chips),
        );
        let r_bg = prefs.reader_bg.clone();
        let bg_chips: Vec<_> = crate::reader::READER_BGS
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-bg", i), lbl, r_bg == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_bg = val.to_string())))
            })
            .collect();
        let reader_bg = row(
            "Background colour",
            "Canvas colour behind pages. Auto samples the edge colour of each page.",
            div().flex_wrap().children(bg_chips),
        );
        let r_scale = prefs.reader_scale.clone();
        let scale_chips: Vec<_> = crate::reader::READER_SCALES
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-scale", i), lbl, r_scale == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_scale = val.to_string())))
            })
            .collect();
        let reader_scale = row("Image scaling", "How pages fit inside the window in paged mode.", div().flex_wrap().children(scale_chips));
        let r_col = prefs.reader_column_w;
        let col_chips: Vec<_> = crate::reader::COLUMN_WIDTHS
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-col", i), lbl, r_col == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_column_w = val)))
            })
            .collect();
        let column_width = row("Webtoon width", "Maximum page width in vertical scroll mode.", div().flex_wrap().children(col_chips));
        let r_bright = prefs.reader_brightness;
        let bright_chips: Vec<_> = crate::reader::BRIGHTNESS_LEVELS
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-bright", i), lbl, r_bright == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_brightness = val)))
            })
            .collect();
        let reader_brightness = row("Brightness", "Dims bright pages while reading.", div().flex_wrap().children(bright_chips));
        let r_tint = prefs.reader_tint.clone();
        let tint_chips: Vec<_> = crate::reader::READER_TINTS
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-tint", i), lbl, r_tint == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tint = val.to_string())))
            })
            .collect();
        let reader_tint = row("Colour filter", "Warm eye-comfort overlay, grayscale, or inverted pages.", div().flex_wrap().children(tint_chips));
        let r_zones = prefs.reader_tap_zones.clone();
        let zone_chips: Vec<_> = crate::reader::TAP_ZONES
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-zones", i), lbl, r_zones == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_zones = val.to_string())))
            })
            .collect();
        let tap_zones = row("Tap zones", "How clicks turn pages. Kindle puts next on the right two-thirds; Off leaves only keys and scroll.", div().flex_wrap().children(zone_chips));
        let r_speed = prefs.auto_scroll_speed;
        let speed_chips: Vec<_> = crate::reader::AUTO_SCROLL_SPEEDS
            .into_iter()
            .enumerate()
            .map(|(i, (val, lbl))| {
                let store = self.store.clone();
                small_button(("reader-speed", i), lbl, r_speed == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_scroll_speed = val)))
            })
            .collect();
        let auto_scroll = row("Auto-scroll speed", "Press A in vertical mode to start or pause hands-free scrolling.", div().flex_wrap().children(speed_chips));
        let hud_on = prefs.reader_hud;
        let reader_hud = row(
            "Page indicator HUD",
            "Keep a minimal page number and progress pill in the corner while reading. Press H to toggle.",
            div().child(crate::ui::toggle_switch("hud-sw", hud_on, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_hud = !hud_on))
            })),
        );
        let full = prefs.reader_fullscreen;
        let (crop_b, split_w, keep_z, z_start, preload_n, mark_pct, side_pad, dis_vzoom, warm_str, skip_read_ch, skip_filt_ch) = {
            let p = self.store.read(cx).prefs();
            (p.reader_crop_borders, p.reader_split_wide, p.reader_keep_zoom, p.reader_zoom_start.clone(), p.reader_preload, p.reader_mark_read_pct, p.reader_side_padding, p.reader_disable_vertical_zoom, p.reader_warm_strength, p.reader_skip_read, p.reader_skip_filtered)
        };
        let crop_row = row(
            "Crop white/black borders",
            "Automatically trim uniform outer margins around manga pages.",
            div().child(crate::ui::toggle_switch("crop-sw", crop_b, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_crop_borders = !crop_b))
            })),
        );
        let split_row = row(
            "Split wide spreads",
            "Split landscape double-page scans into two halves in single-page and vertical modes, respecting RTL/LTR.",
            div().child(crate::ui::toggle_switch("split-sw", split_w, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_split_wide = !split_w))
            })),
        );
        let (rot_wide, dis_zin, dis_zout, tap_inv, tap_sml, v_zones, always_tr, force_hseek) = {
            let p = self.store.read(cx).prefs();
            (
                p.reader_rotate_wide,
                p.reader_disable_zoom_in,
                p.reader_disable_zoom_out,
                p.reader_tap_invert,
                p.reader_tap_smaller,
                p.reader_vertical_tap_zones.clone(),
                p.reader_always_transition,
                p.reader_force_horizontal_seekbar,
            )
        };
        let rotate_row = row(
            "Rotate wide pages",
            "Rotate landscape spreads 90° clockwise to fill narrow or portrait windows better.",
            div().child(crate::ui::toggle_switch("rot-wide-sw", rot_wide, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_rotate_wide = !rot_wide))
            })),
        );
        let zoom_in_lock_row = row(
            "Disable zoom in",
            "Prevent zooming pages above 100% (wheel, keys, pinch, or double-click).",
            div().child(crate::ui::toggle_switch("zin-sw", dis_zin, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_disable_zoom_in = !dis_zin))
            })),
        );
        let zoom_out_lock_row = row(
            "Disable zoom out",
            "Prevent shrinking pages below 100%.",
            div().child(crate::ui::toggle_switch("zout-sw", dis_zout, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_disable_zoom_out = !dis_zout))
            })),
        );
        let v_tap_row = row(
            "Vertical tap zones",
            "Optional click zones for scrolling up/down in vertical mode.",
            div().children([("", "Off"), ("standard", "Standard"), ("kindle", "Kindle")].map(|(val, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("vtz-set-{lbl}")), lbl, v_zones == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_vertical_tap_zones = val.to_string())))
            })),
        );
        let tap_inv_row = row(
            "Invert tap zones",
            "Swap Prev and Next click directions in both paged and vertical modes.",
            div().child(crate::ui::toggle_switch("tinv-sw", tap_inv, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_invert = !tap_inv))
            })),
        );
        let tap_sml_row = row(
            "Smaller tap zones",
            "Shrink outer turn/scroll edges and enlarge the center Menu tap area.",
            div().child(crate::ui::toggle_switch("tsml-sw", tap_sml, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_smaller = !tap_sml))
            })),
        );
        let always_tr_row = row(
            "Always show chapter transition",
            "Show chapter transition cards with adjacent page previews instead of seamlessly appending next chapters.",
            div().child(crate::ui::toggle_switch("alw-tr-sw", always_tr, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_always_transition = !always_tr))
            })),
        );
        let force_hseek_row = row(
            "Force horizontal seekbar",
            "Show the page scrubber horizontally along the bottom even in vertical scroll mode.",
            div().child(crate::ui::toggle_switch("hseek-sw", force_hseek, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_force_horizontal_seekbar = !force_hseek))
            })),
        );
        let zoom_start_row = row(
            "Zoom start position",
            "Where oversized paged scans align initially.",
            div().children([("", "Fit"), ("top", "Top"), ("center", "Center")].map(|(val, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("zs-{lbl}")), lbl, z_start == val)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_zoom_start = val.to_string())))
            })),
        );
        let keep_zoom_row = row(
            "Keep zoom across pages",
            "Preserve your current zoom level when turning pages.",
            div().child(crate::ui::toggle_switch("kz-sw", keep_z, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_keep_zoom = !keep_z))
            })),
        );
        let preload_eff = if preload_n == 0 { 3 } else { preload_n };
        let preload_row = row(
            "Preload pages ahead",
            "Number of upcoming pages fetched in the background while reading.",
            div().children([2u32, 3, 5, 8].map(|n| {
                let store = self.store.clone();
                small_button(("pl", n as usize), n.to_string(), preload_eff == n)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_preload = n)))
            })),
        );
        let mark_eff = if mark_pct == 0 { 100 } else { mark_pct };
        let mark_pct_row = row(
            "Mark chapter read at",
            "Automatically mark a chapter read once you reach this percentage.",
            div().children([75u32, 90, 100].map(|n| {
                let store = self.store.clone();
                small_button(("mpct", n as usize), format!("{n}%"), mark_eff == n)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_mark_read_pct = if n == 100 { 0 } else { n })))
            })),
        );
        let side_pad_row = row(
            "Webtoon side padding",
            "Horizontal margin added around pages in vertical scroll mode.",
            div().children([0u32, 5, 10, 15, 20].map(|n| {
                let store = self.store.clone();
                small_button(("spad", n as usize), format!("{n}%"), side_pad == n)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_side_padding = n)))
            })),
        );
        let vzoom_row = row(
            "Disable vertical zoom",
            "Ignore accidental zoom keys while reading long strips vertically.",
            div().child(crate::ui::toggle_switch("vz-sw", dis_vzoom, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_disable_vertical_zoom = !dis_vzoom))
            })),
        );
        let warm_eff = if warm_str == 0 { 28 } else { warm_str };
        let warm_row = (r_tint == "warm").then(|| row(
            "Warm tint strength",
            "Intensity of the warm eye-comfort overlay.",
            div().children([(18u32, "Light"), (28, "Soft"), (40, "Medium"), (52, "Strong")].map(|(v, lbl)| {
                let store = self.store.clone();
                small_button(("warm", v as usize), lbl, warm_eff == v)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_warm_strength = v)))
            })),
        ));
        let toggle = |title: &'static str, note: &'static str, active: bool, edit: fn(&mut crate::store::Prefs, bool)| {
            let store = self.store.clone();
            row(
                title,
                note,
                div().child(
                    crate::ui::toggle_switch(title, active, None)
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| edit(p, !active)))),
                ),
            )
        };
        let fetch_metadata = toggle("Fetch metadata", "Load series details when adding from browse.", !prefs.skip_fetch_metadata, |p, v| p.skip_fetch_metadata = !v);
        let fetch_chapters = toggle("Fetch chapters", "Load the chapter list when adding from browse.", !prefs.skip_fetch_chapters, |p, v| p.skip_fetch_chapters = !v);
        let forecast = toggle("Smart Update", "Skip scheduled checks before a predicted release. Manual refresh always checks.",
            prefs.smart_updates, |p, v| p.smart_updates = v);
        let aggressive = toggle("Aggressively load pages", "Cache the rest of the chapter after nearby pages load.",
            prefs.aggressive_pages, |p, v| p.aggressive_pages = v);
        let split_tall = toggle("Split tall webtoon images", "Use smaller image tiles in vertical mode.",
            prefs.split_tall, |p, v| p.split_tall = v);
        let webtoon = toggle("Auto Webtoon Mode", "Open long-strip and webtoon series vertically unless a custom layout is saved.",
            prefs.auto_webtoon, |p, v| p.auto_webtoon = v);
        let ahead = row("Auto download while reading", "Keep upcoming chapters offline. Disabled in incognito.",
            div().children([0, 1, 3, 5].map(|n| {
                let store = self.store.clone();
                let label = if n == 0 { "Off".to_owned() } else { n.to_string() };
                small_button(("ahead", n as usize), label, prefs.download_ahead == n)
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.download_ahead = n)))
            })));
        let skip_dups = prefs.reader_skip_duplicates;
        let reader_skip_duplicates = row(
            "Skip duplicate chapters",
            "Follow one scanlator per chapter number when moving through the series.",
            div().child(crate::ui::toggle_switch("reader_skip_duplicates", skip_dups, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_skip_duplicates = !skip_dups))
            })),
        );
        let skip_row = row(
            "Skip chapters",
            "Automatically jump over read or filtered chapters when advancing.",
            div()
                .child(small_button("sk-read", if skip_read_ch { "✓ Skip read" } else { "Skip read" }, skip_read_ch).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_skip_read = !p.reader_skip_read)) }))
                .child(small_button("sk-filt", if skip_filt_ch { "✓ Skip filtered" } else { "Skip filtered" }, skip_filt_ch).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_skip_filtered = !p.reader_skip_filtered)) })),
        );
        let fullscreen = row(
            "Fullscreen reader",
            "Go fullscreen when a chapter opens, and back when it closes. Press F in the reader to toggle it.",
            div().child(crate::ui::toggle_switch("full-sw", full, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_fullscreen = !full))
            })),
        );
        let incog = self.store.read(cx).prefs().incognito;
        let incognito = row(
            "Incognito mode",
            format!("Reading isn't saved to history, progress or trackers. Turns off when {} closes.", crate::ui::APP_NAME),
            div().child(crate::ui::toggle_switch("incog-sw", incog, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.incognito = !incog))
            })),
        );
        let (theme_id, accent_id, adaptive_on) = {
            let p = self.store.read(cx).prefs();
            (p.theme.clone(), p.accent.clone(), p.adaptive_accent)
        };
        let theme_rows = theme::THEMES.chunks(3).map(|chunk| {
            div().w_full().flex().gap(u(10.)).children(chunk.iter().map(|t| {
                let on = theme_id == t.id || (theme_id.is_empty() && t.id == "nano");
                let (id, cur_accent) = (t.id, accent_id.clone());
                div()
                    .id(SharedString::from(format!("theme-card-{id}")))
                    .flex_1()
                    .min_w_0()
                    .p(u(10.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::line() }))
                    .bg(rgb(t.bg))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(if on { theme::accent() } else { theme::muted() })))
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(id, &cur_accent, cx)))
                    .child(
                        // Mini app preview: chrome bar + sidebar sliver + two cover cards + accent pill.
                        div()
                            .w_full()
                            .h(u(34.))
                            .rounded(u(6.))
                            .border_1()
                            .border_color(rgb(t.border))
                            .bg(rgb(t.panel_bg))
                            .overflow_hidden()
                            .flex()
                            .child(div().w(u(18.)).h_full().bg(rgb(t.surface)).border_r_1().border_color(rgb(t.rule)))
                            .child(
                                div()
                                    .flex_1()
                                    .p(u(4.))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .child(div().h(u(4.)).w(u(34.)).rounded(u(2.)).bg(rgb(t.accent)))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(u(4.))
                                            .child(div().h(u(14.)).flex_1().rounded(u(3.)).bg(rgb(t.surface)).border_1().border_color(rgb(t.border)))
                                            .child(div().h(u(14.)).flex_1().rounded(u(3.)).bg(rgb(t.surface)).border_1().border_color(rgb(t.border))),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(4.))
                            .child(div().min_w_0().truncate().text_size(u(12.5)).font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(rgb(t.text)).child(t.name))
                            .when(on, |d| d.child(crate::check(12., t.accent))),
                    )
            }))
        });
        let custom_list = theme::custom_themes();
        let custom_cards = (!custom_list.is_empty()).then(|| {
            div().flex().flex_wrap().gap(u(8.)).children(custom_list.into_iter().map(|t| {
                let on = theme_id == t.id;
                let (id, del_id, cur_accent) = (t.id.clone(), t.id.clone(), accent_id.clone());
                div()
                    .id(SharedString::from(format!("ctheme-{id}")))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::line() }))
                    .bg(rgb(t.bg))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(&id, &cur_accent, cx)))
                    .child(div().size(u(10.)).rounded_full().bg(rgb(t.accent)))
                    .child(div().text_size(u(12.5)).text_color(rgb(t.text)).child(t.name))
                    .child(div().id(SharedString::from(format!("ctheme-del-{del_id}"))).pl(u(4.)).text_size(u(11.)).text_color(rgb(t.muted)).hover(|s| s.text_color(rgb(theme::accent()))).child("✕").on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.delete_custom_theme(del_id.clone(), cx);
                    })))
            }))
        });
        let theme_picker = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child("Theme"))
            .children(theme_rows)
            .children(custom_cards);
        let accent_rows = theme::ACCENTS.chunks(4).map(|chunk| {
            div().flex().flex_wrap().gap(u(8.)).children(chunk.iter().map(|&(id, name, color)| {
                let on = accent_id == id;
                let (cur_theme, swatch) = (theme_id.clone(), if color == 0 { theme::find(&theme_id).accent } else { color });
                small_button(SharedString::from(format!("accent-swatch-{}", if id.is_empty() { "theme" } else { id })), "", on)
                    .min_w(u(96.))
                    .gap(u(7.))
                    .when(on, |d| d.border_color(rgb(theme::accent())))
                    .child(div().size(u(10.)).rounded_full().bg(rgb(swatch)))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(&cur_theme, id, cx)))
            }))
        });
        let accent_picker = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child("Accent colour"))
            .children(accent_rows);
        let custom_editor = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label("Custom theme creator", "Build, export, or import your own colour palette."))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .child(small_button("ct-export", "Copy JSON", false).on_click(cx.listener(|this, _, _, cx| {
                                let name = this.custom_name.read(cx).text.trim().to_string();
                                let json = theme::export_current_json(if name.is_empty() { "Custom" } else { &name });
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(json));
                                this.custom_note = "Copied current theme JSON to clipboard.".into();
                                cx.notify();
                            })))
                            .child(small_button("ct-toggle", if self.custom_open { "Hide editor" } else { "New theme" }, self.custom_open).on_click(cx.listener(|this, _, _, cx| {
                                this.custom_open = !this.custom_open;
                                cx.notify();
                            }))),
                    ),
            )
            .when(self.custom_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().w(u(160.)).child(self.custom_name.clone()))
                        .child(div().w(u(106.)).child(self.custom_bg.clone()))
                        .child(div().w(u(106.)).child(self.custom_surface.clone()))
                        .child(div().w(u(106.)).child(self.custom_accent.clone()))
                        .child(small_button("ct-mode", if self.custom_light { "Light" } else { "Dark" }, self.custom_light).on_click(cx.listener(|this, _, _, cx| {
                            this.custom_light = !this.custom_light;
                            cx.notify();
                        })))
                        .child(small_button("ct-create", "Create", true).on_click(cx.listener(|this, _, _, cx| this.create_custom_theme(cx)))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().child(self.custom_import.clone()))
                        .child(small_button("ct-import", "Import JSON", false).on_click(cx.listener(|this, _, _, cx| this.import_custom_theme(cx)))),
                )
            })
            .when(!self.custom_note.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::accent_text())).child(self.custom_note.clone())));
        let adaptive_row = row(
            "Cover-adaptive accent",
            "Tint each series page’s buttons and links with a colour sampled from its cover.",
            div().child(crate::ui::toggle_switch("adaptive-sw", adaptive_on, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.adaptive_accent = !adaptive_on))
            })),
        );
        let no_hero = self.store.read(cx).prefs().hide_cover_hero;
        let series_page = row(
            "Cover backdrop",
            "Show the cover, blurred and faded, behind the top of a series page.",
            div().child(crate::ui::toggle_switch("hero-sw", !no_hero, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_cover_hero = !no_hero))
            })),
        );

        let updates = {
            let s = self.store.read(cx);
            let off = s.prefs().updates_off;
            let (found, note) = (s.update.clone(), s.update_note);
            let have = crate::update::current().map(|v| v.to_string()).unwrap_or_default();
            let status = match &found {
                Some(u) => format!("{} {} is available", crate::ui::APP_NAME, u.version),
                None if note.is_empty() => format!("You have {} {have}", crate::ui::APP_NAME),
                None => note.to_string(),
            };
            let store = self.store.clone();
            vec![
                row(
                    "Check for updates",
                    format!("Look for a new {} release when the app starts, at most once a day. A banner links to the download. Nothing is installed for you.", crate::ui::APP_NAME),
                    div().child(crate::ui::toggle_switch("updates-sw", !off, None).on_click({
                        let store = self.store.clone();
                        move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.updates_off = !off))
                    })),
                )
                .into_any_element(),
                div()
                    .w_full()
                    .py(u(14.))
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(div().flex_1().min_w_0().font_family(fonts::mono()).text_size(u(13.)).child(status))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap(u(8.))
                            .children(found.map(|u| action("update-download", "icons/download.svg", "Download", true).on_click(move |_, _, cx| cx.open_url(&u.url))))
                            .child(action("update-check", "icons/refresh.svg", "Check now", false).on_click(move |_, _, cx| crate::update::check(store.clone(), true, cx))),
                    )
                    .into_any_element(),
            ]
        };

        let font_rows = fonts::SLOTS.into_iter().enumerate().map(|(slot, (key, name, default))| {
            let current = self.store.read(cx).prefs().fonts.get(key).cloned();
            let open = self.font_open == Some(slot);
            let list = open.then(|| {
                let lead = usize::from(self.font_search.read(cx).text.trim().is_empty());
                let rows = uniform_list(
                    ("font-list", slot),
                    self.font_matches.len() + lead,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let current = this.store.read(cx).prefs().fonts.get(key).cloned();
                        range
                            .map(|ix| {
                                let row = div().id(("font", ix)).w_full().h(u(34.)).px(u(12.)).rounded(u(6.)).flex().items_center().gap_3();
                                let pick = |row: gpui::Stateful<gpui::Div>, on: bool| {
                                    row.cursor_pointer()
                                        .when(on, |d| d.bg(rgb(theme::hover())).font_weight(FontWeight::SEMIBOLD))
                                        .when(!on, |d| d.text_color(rgb(theme::muted())).hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))))
                                };
                                if ix < lead {
                                    return pick(row, current.is_none())
                                        .child(format!("{default} (default)"))
                                        .on_click(cx.listener(move |this, _, _, cx| this.choose_font(slot, None, cx)))
                                        .into_any_element();
                                }
                                let name = this.font_matches[ix - lead];
                                let row = row.child(div().flex_1().min_w_0().truncate().child(name));
                                if fonts::installed(&this.font_files, name) {
                                    pick(row, current.as_deref() == Some(name))
                                        .on_click(cx.listener(move |this, _, _, cx| this.choose_font(slot, Some(name), cx)))
                                        .into_any_element()
                                } else if this.downloading.contains(&name) {
                                    row.text_color(rgb(theme::faint())).child(div().text_size(u(12.)).child("Downloading…")).into_any_element()
                                } else {
                                    row.text_color(rgb(theme::faint()))
                                        .child(
                                            div()
                                                .id(("font-download", ix))
                                                .flex_none()
                                                .size(u(26.))
                                                .rounded(u(13.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(theme::hover())))
                                                .child(gpui::svg().path("icons/download.svg").size(u(16.)).text_color(rgb(theme::muted())))
                                                .on_click(cx.listener(move |this, _, _, cx| this.download_font(name, cx))),
                                        )
                                        .into_any_element()
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.font_scroll)
                .size_full();
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(self.font_search.clone())
                    .child(div().w_full().h(u(280.)).p(u(6.)).rounded(u(10.)).border_1().border_color(rgb(theme::line())).child(rows).child(crate::scrollbar(self.font_scroll.clone())))
            });
            let note = open.then(|| self.font_failed.clone()).flatten().map(|(name, why)| {
                let page = format!("https://fonts.google.com/specimen/{}", name.replace(' ', "+"));
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(div().text_size(u(13.)).text_color(rgb(theme::accent_text())).child(format!(
                        "Couldn’t download {name} ({why}). Download it yourself from Google Fonts and put its .ttf files in {}, then open this list again.",
                        fonts::folder()
                    )))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .child(small_button(("font-page", slot), "Open Google Fonts", true).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&page))))
                            .child(small_button(("font-folder", slot), "Open fonts folder", false).on_click(cx.listener(|_, _, _, cx| {
                                let _ = std::fs::create_dir_all(fonts::dir());
                                cx.reveal_path(&fonts::dir());
                            }))),
                    )
            });
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(label(format!("{name} font"), ""))
                        .child(small_button(("font-slot", slot), "", open).child(current.clone().unwrap_or_else(|| default.to_string())).on_click(cx.listener(move |this, _, _, cx| {
                            this.font_open = if this.font_open == Some(slot) { None } else { Some(slot) };
                            if this.font_open.is_some() {
                                this.font_scroll = Default::default();
                                this.font_search.update(cx, |i, cx| i.clear(cx));
                                this.scan_fonts(cx);
                            }
                            cx.notify();
                        }))),
                )
                .children(note)
                .children(list)
                .into_any_element()
        });

        let chosen = self.store.read(cx).prefs().host_heap_mb;
        let auto = crate::host::auto_heap_mb();
        let effective = chosen.unwrap_or(auto);
        let restart = crate::host::LAUNCH_HEAP_MB.get().is_some_and(|m| *m != effective);
        let store = self.store.clone();
        let heap_choice = move |id: (&'static str, usize), label: String, value: Option<u32>| {
            let store = store.clone();
            small_button(id, "", chosen == value).child(label).on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.host_heap_mb = value)))
        };
        let heap_chips: Vec<_> = std::iter::once(heap_choice(("heap", 0), format!("Auto · {auto} MB"), None))
            .chain(crate::host::HEAP_CHOICES_MB.map(|mb| heap_choice(("heap", mb as usize), format!("{mb} MB"), Some(mb))))
            .collect();
        let heap = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("Extension memory", "How much memory extensions can use.").when(restart, |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::accent_text())).child(format!("Restart {} to apply", crate::ui::APP_NAME)))))
            .child(div().flex_none().flex().gap(u(6.)).children(heap_chips));

        let data = self.store.read(cx);
        let (sync_label, sync_dot) = match &data.sync_status {
            SyncStatus::Idle if data.sync_config().key.is_empty() => ("Not set up".to_string(), theme::faint()),
            SyncStatus::Idle => ("Not synced yet".into(), theme::faint()),
            SyncStatus::Syncing => ("Syncing…".into(), BUSY),
            SyncStatus::Done(at) => (format!("Synced {}", crate::store::ago(*at, crate::store::now_ms())), OK),
            SyncStatus::Failed(e) => (e.clone(), theme::accent()),
        };
        let hidden = self.sync_key.read(cx).secret;
        let eye = div()
            .id("sync-key-eye")
            .flex_none()
            .size(u(34.))
            .rounded(u(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(gpui::svg().path(if hidden { "icons/eye.svg" } else { "icons/eye-off.svg" }).size(u(16.)).text_color(rgb(theme::muted())))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sync_key.update(cx, |i, cx| {
                    i.secret = !i.secret;
                    cx.notify();
                })
            }));
        let named = |name: &'static str| div().flex_1().min_w_0().flex().flex_col().gap(u(6.)).child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child(name));
        let sync = div()
            .w_full()
            .py(u(16.))
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .child(tile("icons/refresh.svg", 18.))
                    .child(label("SyncYomi", "Syncs library and progress. Use the same server and API key as on your phone."))
                    .child(status(sync_label, sync_dot)),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(u(12.))
                    .child(named("Server URL").child(self.sync_host.clone()))
                    .child(named("API key").child(div().flex().items_center().gap(u(6.)).child(div().flex_1().min_w_0().child(self.sync_key.clone())).child(eye)))
                    .child(action("sync-now", "icons/refresh.svg", "Sync now", true).h(u(40.)).on_click(cx.listener(|this, _, _, cx| this.sync_now(cx))))
                    .child(small_button("sync-qr-btn", if self.qr_open { "Hide QR" } else { "QR pair" }, self.qr_open).h(u(40.)).on_click(cx.listener(|this, _, _, cx| {
                        this.qr_open = !this.qr_open;
                        cx.notify();
                    }))),
            )
            .when(self.qr_open, |d| {
                let payload = serde_json::json!({
                    "host": self.sync_host.read(cx).text.trim(),
                    "key": self.sync_key.read(cx).text.trim(),
                }).to_string();
                let copy_payload = payload.clone();
                let qr_view = match crate::qr::encode(&payload) {
                    Ok(mat) => {
                        let cell = 4.0f32;
                        let side = mat.size as f32 * cell;
                        let rows = (0..mat.size).map(|y| {
                            div().flex().children((0..mat.size).map(|x| {
                                div().size(gpui::px(cell)).bg(rgb(if mat.get(x, y) { 0x000000 } else { 0xFFFFFF }))
                            }))
                        });
                        div()
                            .p(u(10.))
                            .rounded(u(8.))
                            .bg(rgb(0xFFFFFF))
                            .w(gpui::px(side + 20.))
                            .flex()
                            .flex_col()
                            .children(rows)
                            .into_any_element()
                    }
                    Err(e) => div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(e).into_any_element(),
                };
                d.child(
                    div()
                        .p(u(12.))
                        .rounded(u(10.))
                        .bg(rgb(theme::bg()))
                        .border_1()
                        .border_color(rgb(theme::rule()))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(14.))
                        .child(qr_view)
                        .child(
                            div()
                                .flex_1()
                                .min_w(u(200.))
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).child("Pair another device"))
                                .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Scan this QR code or copy the pairing JSON into your other device."))
                                .child(small_button("sync-qr-copy", "Copy pairing JSON", false).self_start().on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_payload.clone()));
                                })),
                        ),
                )
            })
            .when(insecure_http_url(&self.sync_host.read(cx).text), |d| {
                d.child(div().text_size(u(12.)).text_color(rgb(0xF59E0B)).child("Warning: plain http:// sends your X-API-Token unencrypted. Use https:// outside localhost."))
            });

        let backup = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap(u(12.))
            .child(tile("icons/archive.svg", 18.))
            .child(
                label("Backup", "Mihon .tachibk or versioned NanoYomi+ JSON (excludes secrets). Import auto-detects both.")
                    .when(!self.backup_note.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::accent_text())).child(self.backup_note.clone()))),
            )
            .child(action("backup-export", "icons/upload.svg", "Export", false).on_click(cx.listener(|this, _, _, cx| this.export_backup(cx))))
            .child(action("backup-export-json", "icons/upload.svg", "Export JSON", false).on_click(cx.listener(|this, _, _, cx| this.export_backup_json(cx))))
            .child(action("backup-import", "icons/download.svg", "Import", false).on_click(cx.listener(|this, _, _, cx| this.import_backup(cx))));
        let (bk_h, bk_keep, bk_last, bk_custom) = {
            let p = self.store.read(cx).prefs();
            (p.auto_backup_hours, if p.auto_backup_count == 0 { 5 } else { p.auto_backup_count }, p.last_auto_backup, !p.auto_backup_dir.is_empty())
        };
        let bk_dir = self.store.read(cx).backup_dir();
        let auto_backup_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(12.))
            .child(row(
                "Automatic backups",
                if bk_last > 0 { format!("Last automatic backup: {}.", crate::store::ago(bk_last, crate::store::now_ms())) } else { format!("Save timestamped .tachibk backups automatically while {} runs.", crate::ui::APP_NAME) },
                div().children([(0u32, "Off"), (24, "Daily"), (168, "Weekly")].map(|(h, lbl)| {
                    let store = self.store.clone();
                    small_button(("abk-h", h as usize), lbl, bk_h == h)
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_hours = h)))
                })),
            ))
            .child(row(
                "Backups to keep",
                "Oldest automatic backups are pruned automatically.",
                div()
                    .children([3u32, 5, 10].map(|n| {
                        let store = self.store.clone();
                        small_button(("abk-k", n as usize), n.to_string(), bk_keep == n)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_count = n)))
                    }))
                    .child(small_button("abk-now", "Backup now", true).on_click(cx.listener(|this, _, _, cx| {
                        match this.store.read(cx).prepare_auto_backup() {
                            Ok((bytes, dir, keep)) => {
                                this.auto_backup_note = "Saving backup…".into();
                                cx.notify();
                                cx.spawn(async move |this, cx| {
                                    let res = cx.background_executor().spawn(async move {
                                        crate::store::Store::write_auto_backup(bytes, dir, keep)
                                    }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        match res {
                                            Ok(p) => {
                                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |pr| pr.last_auto_backup = crate::store::now_ms()));
                                                this.auto_backup_note = format!("Saved {}", p.display());
                                            }
                                            Err(e) => this.auto_backup_note = e,
                                        }
                                        cx.notify();
                                    });
                                }).detach();
                            }
                            Err(e) => {
                                this.auto_backup_note = e;
                                cx.notify();
                            }
                        }
                    }))),
            ))
            .child(row(
                "Backup folder",
                bk_dir.display().to_string(),
                div()
                    .child(small_button("abk-open", "Open", false).on_click(move |_, _, _| crate::open_folder(&bk_dir)))
                    .child(small_button("abk-dir", "Change", false).on_click(cx.listener(|this, _, _, cx| this.pick_backup_dir(cx))))
                    .children(bk_custom.then(|| small_button("abk-reset", "Default", false).on_click({ let store = self.store.clone(); move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_backup_dir.clear())) }))),
            ))
            .when(!self.auto_backup_note.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::accent_text())).child(self.auto_backup_note.clone())));

        let trackers = crate::track::TRACKERS.into_iter().filter(|t| crate::track::configured(*t)).map(|tracker| {
            let user = self.store.read(cx).login(tracker).map(|l| l.user.clone());
            let waiting = self.signing_in == Some(tracker);
            let (note, dot) = match &user {
                Some(name) => (format!("Signed in as {name}"), OK),
                None if waiting && (crate::track::uses_password(tracker) || crate::track::uses_token(tracker)) => ("Signing in…".into(), BUSY),
                None if waiting => ("Waiting for the browser…".into(), BUSY),
                None => ("Not signed in".to_string(), theme::faint()),
            };
            let (plain, colour) = crate::track::icons(tracker);
            let logo = match &user {
                Some(_) => img(colour).flex_none().size(u(34.)).rounded(u(8.)).into_any_element(),
                // The plain art is black, so the SVGs are tinted grey here.
                None if plain.ends_with(".svg") => tile(plain, 24.).into_any_element(),
                None => img(plain).flex_none().size(u(34.)).rounded(u(8.)).into_any_element(),
            };
            let button = match user {
                Some(_) => action(("tracker-out", tracker as usize), "", "Sign out", false).on_click(cx.listener(move |this, _, _, cx| {
                    let old = this.store.read(cx).login(tracker).cloned();
                    this.store.update(cx, |s, cx| s.set_login(tracker, None, cx));
                    if let Some(login) = old {
                        std::thread::spawn(move || crate::track::revoke(tracker, &login));
                    }
                })),
                None => action(("tracker-in", tracker as usize), "", "Sign in", false).on_click(cx.listener(move |this, _, window, cx| {
                    if crate::track::uses_password(tracker) {
                        this.login_open = Some(tracker);
                        this.track_note.clear();
                        // Kitsu only signs in by email.
                        let hint = if tracker == crate::track::KITSU { "Email" } else { "Username" };
                        this.login_user.update(cx, |i, cx| {
                            i.placeholder = hint.into();
                            i.focus(window, cx)
                        });
                        this.login_pass.update(cx, |i, _| i.placeholder = "Password".into());
                        cx.notify();
                    } else if crate::track::uses_token(tracker) {
                        this.login_open = Some(tracker);
                        this.track_note.clear();
                        this.login_pass.update(cx, |i, cx| {
                            i.placeholder = "Access / Bearer token".into();
                            i.focus(window, cx)
                        });
                        cx.notify();
                    } else {
                        this.sign_in(tracker, cx)
                    }
                })),
            };
            let form = (self.login_open == Some(tracker) && user.is_none()).then(|| {
                let is_token = crate::track::uses_token(tracker);
                let help = crate::track::token_help(tracker);
                div()
                    .pb(u(12.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .when(!is_token, |d| d.child(div().flex_1().min_w(u(160.)).child(self.login_user.clone())))
                    .child(div().flex_1().min_w(u(220.)).child(self.login_pass.clone()))
                    .when_some(help, |d, (url, lbl)| {
                        d.child(small_button(("tracker-help", tracker as usize), lbl, false).on_click(move |_, _, cx| cx.open_url(url)))
                    })
                    .child(small_button("tracker-submit", "Sign in", true).on_click(cx.listener(|this, _, _, cx| this.password_sign_in(cx))))
                    .child(small_button("tracker-cancel", "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
                        this.login_open = None;
                        cx.notify();
                    })))
            });
            div()
                .w_full()
                .child(
                    div()
                        .py(u(12.))
                        .flex()
                        .items_center()
                        .gap(u(12.))
                        .child(logo)
                        .child(label(crate::track::name(tracker), ""))
                        .child(status(note, dot))
                        .child(button),
                )
                .children(form)
                .into_any_element()
        });

        let tracking = div()
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(card(trackers.collect()))
            .when(!self.track_note.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::accent_text())).child(self.track_note.clone())));

        let solver = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("Cloudflare solver", "Optional FlareSolverr or Byparr address, tried first."))
            .child(div().flex_none().w(u(340.)).child(self.solver.clone()));

        let one = |row: gpui::Div| card(vec![row.into_any_element()]);
        let many = |rows: Vec<gpui::Div>| card(rows.into_iter().map(IntoElement::into_any_element).collect());
        let data_dir = self.store.read(cx).dir();
        let local_open_dir = self.store.read(cx).local_dir();
        let adv_tools = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(label("App folders", "Open data, downloads, local source, or fonts folders.").min_w(u(240.)))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap(u(6.))
                            .child(small_button("adv-data", "Data", false).on_click({ let d = data_dir.clone(); move |_, _, _| crate::open_folder(&d) }))
                            .child(small_button("adv-dl", "Downloads", false).on_click(|_, _, _| {
                                if let Some(d) = crate::downloads::dir() {
                                    crate::open_folder(&d);
                                }
                            }))
                            .child(small_button("adv-local", "Local", false).on_click(move |_, _, _| crate::open_folder(&local_open_dir)))
                            .child(small_button("adv-fonts", "Fonts", false).on_click(|_, _, _| crate::open_folder(&fonts::dir()))),
                    ),
            )
            .child(div().font_family(fonts::mono()).text_size(u(12.)).text_color(rgb(theme::faint())).child(data_dir.display().to_string()));
        let dev_version = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap(u(12.))
            .child(label(format!("{} build", crate::ui::APP_NAME), format!("Development build v{} — automatic release update checks run in tagged release builds.", env!("CARGO_PKG_VERSION"))))
            .child(action("adv-repo", "", "GitHub", false).on_click(|_, _, cx| cx.open_url("https://github.com/rahulpxl6/NanoYomi")));
        let pure_black_on = self.store.read(cx).prefs().pure_black;
        let pure_black_row = row(
            "Pure black dark mode",
            "Use true black (#000000) backgrounds with any dark theme while keeping its accent and text colours.",
            div().child(crate::ui::toggle_switch("pure-black-sw", pure_black_on, None).on_click({
                let store = self.store.clone();
                move |_, _, cx| {
                    let next = !pure_black_on;
                    let (t, a) = store.update(cx, |s, cx| {
                        s.edit_prefs(cx, |p| p.pure_black = next);
                        (s.prefs().theme.clone(), s.prefs().accent.clone())
                    });
                    theme::set_pure_black(next);
                    theme::apply(&t, &a);
                    cx.refresh_windows();
                }
            })),
        );
        let rel_ts = self.store.read(cx).prefs().relative_timestamps;
        let rel_ts_row = toggle("Relative timestamps", "Show dates like '3 d ago' for recent chapters and history.", rel_ts, |p, v| p.relative_timestamps = v);
        let cur_dfmt = self.store.read(cx).prefs().date_format.clone();
        let date_fmt_row = row(
            "Date format",
            "Format used for older dates or when relative timestamps are off.",
            div().children([("", "YYYY-MM-DD"), ("dmy", "DD/MM/YYYY"), ("mdy", "MM/DD/YYYY"), ("short", "DD MMM YYYY")].map(|(k, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("dfmt-{k}")), lbl, cur_dfmt == k).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.date_format = k.into()));
                })
            })),
        );
        let preserve_pos = toggle("Preserve position on read", "Keep saved page progress when reopening or reading chapters already marked read.", prefs.preserve_position_on_read, |p, v| p.preserve_position_on_read = v);
        let hidden_btns = prefs.reader_hidden_buttons.clone();
        let bottom_btns_row = row(
            "Reader bottom buttons",
            "Choose which optional controls appear in the reader toolbar.",
            div().flex().flex_wrap().gap(u(6.)).children([("bookmark", "Bookmark"), ("auto_scroll", "Auto-scroll"), ("zoom", "Zoom")].map(|(k, lbl)| {
                let shown = !hidden_btns.iter().any(|b| b == k);
                let store = self.store.clone();
                small_button(SharedString::from(format!("rbtn-{k}")), lbl, shown).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                        if let Some(pos) = p.reader_hidden_buttons.iter().position(|b| b == k) {
                            p.reader_hidden_buttons.remove(pos);
                        } else {
                            p.reader_hidden_buttons.push(k.into());
                        }
                    }));
                })
            })),
        );
        let del_manual_row = toggle("Delete after manual mark read", "Remove downloaded chapters when you mark them read from a list.", prefs.auto_delete_on_manual_mark, |p, v| p.auto_delete_on_manual_mark = v);
        let excl_cats = prefs.auto_delete_excluded_cats.clone();
        let all_cats = self.store.read(cx).categories();
        let excluded_cats_row = (!all_cats.is_empty()).then(|| {
            row(
                "Exclude categories from auto-delete",
                "Downloads in these categories are kept even after chapters are marked read.",
                div().flex().flex_wrap().gap(u(6.)).children(all_cats.into_iter().map(|c| {
                    let on = excl_cats.contains(&c.id);
                    let id = c.id;
                    let store = self.store.clone();
                    small_button(SharedString::from(format!("adel-cat-{id}")), c.name, on).on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| {
                            if let Some(pos) = p.auto_delete_excluded_cats.iter().position(|x| *x == id) {
                                p.auto_delete_excluded_cats.remove(pos);
                            } else {
                                p.auto_delete_excluded_cats.push(id);
                            }
                        }));
                    })
                })),
            )
        });
        let track_mark_row = toggle("Update tracker when marked read", "Push chapter progress to linked trackers when marking chapters read manually.", prefs.track_on_mark_read, |p, v| p.track_on_mark_read = v);
        let track_sync_row = toggle("Two-way tracker sync", "Sync ahead progress from linked trackers into local read marks when refreshing.", prefs.track_two_way_sync, |p, v| p.track_two_way_sync = v);
        let discord_row = toggle("Discord Rich Presence", "Show what you're reading via local Discord IPC (no user token required).", prefs.discord_rpc, |p, v| {
            p.discord_rpc = v;
            if !v {
                crate::discord::clear();
            }
        });
        let discord_id_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("Discord Application ID", "Optional Discord developer app ID used for local Rich Presence handshakes."))
            .child(div().flex_none().w(u(340.)).child(self.discord_id_input.clone()));
        let ua_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("Custom User-Agent", "Optional User-Agent header override for site requests and challenges."))
            .child(div().flex_none().w(u(340.)).child(self.ua_input.clone()));
        let confirm_key = self.confirm_maint;
        let maint_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(label("Maintenance", "Reindex downloads, clean cached non-library entries, reset per-series reader overrides, or export your library. Destructive actions ask for a second click."))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(u(8.))
                            .child(crate::ui::action_button_compact("maint-reindex", "Reindex downloads", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_maint = None;
                                let count = crate::downloads::reindex();
                                this.maint_note = format!("Reindexed downloads: {count} chapter(s) found on disk.");
                                cx.notify();
                            })))
                            .child(crate::ui::action_button_compact("maint-export-csv", "Export CSV", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_maint = None;
                                this.maint_note = match this.store.read(cx).export_library_list(false) {
                                    Ok(p) => format!("Exported CSV to {}", p.display()),
                                    Err(e) => format!("Export failed: {e}"),
                                };
                                cx.notify();
                            })))
                            .child(crate::ui::action_button_compact("maint-export-md", "Export Markdown", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_maint = None;
                                this.maint_note = match this.store.read(cx).export_library_list(true) {
                                    Ok(p) => format!("Exported Markdown to {}", p.display()),
                                    Err(e) => format!("Export failed: {e}"),
                                };
                                cx.notify();
                            })))
                            .child(crate::ui::action_button_compact(
                                "maint-clear-db",
                                if confirm_key == Some("clear-db") { "Confirm clear DB?" } else { "Clear non-library DB" },
                                if confirm_key == Some("clear-db") { crate::ui::ButtonTone::Danger } else { crate::ui::ButtonTone::Secondary },
                            ).on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_maint != Some("clear-db") {
                                    this.confirm_maint = Some("clear-db");
                                    this.maint_note = "Click again to remove cached non-library series from the database.".into();
                                } else {
                                    this.confirm_maint = None;
                                    let removed = this.store.update(cx, |s, cx| s.clear_non_library(cx));
                                    this.maint_note = format!("Removed {removed} cached non-library series.");
                                }
                                cx.notify();
                            })))
                            .child(crate::ui::action_button_compact(
                                "maint-reset-reader",
                                if confirm_key == Some("reset-reader") { "Confirm reset overrides?" } else { "Reset reader overrides" },
                                if confirm_key == Some("reset-reader") { crate::ui::ButtonTone::Danger } else { crate::ui::ButtonTone::Secondary },
                            ).on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_maint != Some("reset-reader") {
                                    this.confirm_maint = Some("reset-reader");
                                    this.maint_note = "Click again to reset per-series reader settings across your library.".into();
                                } else {
                                    this.confirm_maint = None;
                                    let count = this.store.update(cx, |s, cx| s.reset_reader_overrides(cx));
                                    this.maint_note = format!("Reset per-series reader settings on {count} series.");
                                }
                                cx.notify();
                            })))
                            .child(crate::ui::action_button_compact(
                                "maint-refresh-covers",
                                if confirm_key == Some("refresh-covers") { "Confirm clear covers?" } else { "Refresh covers" },
                                if confirm_key == Some("refresh-covers") { crate::ui::ButtonTone::Danger } else { crate::ui::ButtonTone::Secondary },
                            ).on_click(cx.listener(|this, _, _, cx| {
                                if this.confirm_maint != Some("refresh-covers") {
                                    this.confirm_maint = Some("refresh-covers");
                                    this.maint_note = "Click again to clear cached covers and refetch artwork on next Library open.".into();
                                } else {
                                    this.confirm_maint = None;
                                    crate::covers::clear_cache();
                                    cx.emit(SettingsEvent::ClearCovers);
                                    this.disk_usage = None;
                                    this.maint_note = "Cleared cached covers and in-memory images. Reopen Library to refetch fresh artwork.".into();
                                }
                                cx.notify();
                            }))),
                    ),
            )
            .when(!self.maint_note.is_empty(), |d| {
                d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.maint_note.clone()))
            });
        let smart_scale_row = toggle("Smart scale on wide screens", "Keep vertical manhwa columns balanced on ultrawide desktop monitors.", prefs.reader_smart_scale, |p, v| p.reader_smart_scale = v);
        let invert_double_row = toggle("Invert double-page order", "Swap left and right pages in side-by-side spread mode.", prefs.reader_invert_double, |p, v| p.reader_invert_double = v);
        let center_margin_row = row(
            "Double-page center margin",
            "Gutter spacing between side-by-side pages in spread mode.",
            div().children([(0u32, "Auto"), (8, "8px"), (16, "16px"), (24, "24px"), (32, "32px")].map(|(v, lbl)| {
                let store = self.store.clone();
                small_button(("cmargin", v as usize), lbl, prefs.reader_center_margin == v).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_center_margin = v));
                })
            })),
        );
        let tap_overlay_row = toggle("Show tap zones overlay", "Show subtle guides for active click zones in paged and vertical modes.", prefs.reader_show_tap_zones, |p, v| p.reader_show_tap_zones = v);
        let time_fmt_row = row(
            "Time format",
            "Show clock times in History using 12-hour or 24-hour format.",
            div().children([("", "Off"), ("12h", "12-hour"), ("24h", "24-hour")].map(|(k, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("tfmt-{k}")), lbl, prefs.time_format == k).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.time_format = k.into()));
                })
            })),
        );
        let sidebar_row = row(
            "Sidebar navigation items",
            "Show or hide optional tabs from the left navigation rail.",
            div().flex().flex_wrap().gap(u(6.))
                .child(small_button("nav-upd", "Updates", !prefs.hide_updates_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_updates_nav = !p.hide_updates_nav)))))
                .child(small_button("nav-feed", "Feed", !prefs.hide_feed_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_feed_nav = !p.hide_feed_nav)))))
                .child(small_button("nav-hist", "History", !prefs.hide_history_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_history_nav = !p.hide_history_nav))))),
        );
        let empty_cats_row = toggle("Show empty categories", "Keep category tabs with zero matches visible while searching or filtering.", prefs.show_empty_categories, |p, v| p.show_empty_categories = v);
        let tag_sort_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("Tag priority sorting", "Comma-separated tags boosted first when using Library sort 'Tag priority'."))
            .child(div().flex_none().w(u(340.)).child(self.tag_sort_input.clone()));
        let redact_row = toggle("Redact sensitive headers in logs", "Mask Authorization, Cookie, and Bearer tokens in diagnostic errors.", !prefs.allow_unredacted_logs, |p, v| p.allow_unredacted_logs = !v);
        let webdav_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("WebDAV backup", "Upload or restore your .tachibk backup to Nextcloud, OwnCloud, or any WebDAV folder."))
            .child(
                div().flex().flex_wrap().gap(u(8.))
                    .child(div().w(u(320.)).child(self.webdav_url.clone()))
                    .child(div().w(u(170.)).child(self.webdav_user.clone()))
                    .child(div().w(u(170.)).child(self.webdav_pass.clone())),
            )
            .when(insecure_http_url(&self.webdav_url.read(cx).text), |d| {
                d.child(div().text_size(u(12.)).text_color(rgb(0xF59E0B)).child("Warning: plain http:// sends Basic Auth credentials unencrypted. Use https:// outside localhost."))
            })
            .child(
                div().flex().items_center().gap(u(8.))
                    .child(small_button("wd-upload", "Upload backup", true).on_click(cx.listener(|this, _, _, cx| {
                        let p = this.store.read(cx).prefs().clone();
                        let data = this.store.read(cx).backup().map(|(bytes, _)| bytes);
                        match data {
                            Ok(bytes) => {
                                this.webdav_note = "Uploading…".into();
                                cx.notify();
                                cx.spawn(async move |this, cx| {
                                    let res = cx.background_executor().spawn(async move {
                                        crate::webdav::upload(&p.webdav_url, &p.webdav_user, &p.webdav_pass, bytes)
                                    }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.webdav_note = res.unwrap_or_else(|e| e);
                                        cx.notify();
                                    });
                                }).detach();
                            }
                            Err(e) => { this.webdav_note = e; cx.notify(); }
                        }
                    })))
                    .child(small_button("wd-restore", "Restore backup", false).on_click(cx.listener(|this, _, _, cx| {
                        let p = this.store.read(cx).prefs().clone();
                        this.webdav_note = "Downloading…".into();
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move {
                                crate::webdav::download(&p.webdav_url, &p.webdav_user, &p.webdav_pass)
                            }).await;
                            let _ = this.update(cx, |this, cx| {
                                let ok = match res.and_then(|b| this.store.update(cx, |s, cx| s.restore(b, cx))) {
                                    Ok(n) => {
                                        this.webdav_note = format!("Restored {n} series from WebDAV.");
                                        true
                                    }
                                    Err(e) => {
                                        this.webdav_note = e;
                                        false
                                    }
                                };
                                if ok {
                                    crate::sync::run(this.store.clone(), cx);
                                }
                                cx.notify();
                            });
                        }).detach();
                    })))
                    .child(crate::ui::toggle_switch("wd-auto-sync", prefs.webdav_auto_sync, Some("Continuous sync (15m)".into())).on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.webdav_auto_sync = !p.webdav_auto_sync));
                    })))
                    .when(!self.webdav_note.is_empty(), |d| {
                        d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.webdav_note.clone()))
                    }),
            );
        let gdrive_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Google Drive backup", "Uses appDataFolder with your own OAuth access token (stored encrypted with Windows DPAPI)."))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(div().flex_1().min_w(u(260.)).child(self.gdrive_token_input.clone()))
                    .child(small_button("gd-oauth-help", "Get token", false).on_click(|_, _, cx| cx.open_url(crate::gdrive::OAUTH_HELP_URL)))
                    .child(small_button("gd-upload", "Upload", true).on_click(cx.listener(|this, _, _, cx| {
                        let tok = this.store.read(cx).prefs().gdrive_token.clone();
                        match this.store.read(cx).backup().map(|(b, _)| b) {
                            Ok(bytes) => {
                                this.gdrive_note = "Uploading…".into();
                                cx.notify();
                                cx.spawn(async move |this, cx| {
                                    let res = cx.background_executor().spawn(async move { crate::gdrive::upload(&tok, bytes) }).await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.gdrive_note = res.unwrap_or_else(|e| e);
                                        cx.notify();
                                    });
                                }).detach();
                            }
                            Err(e) => { this.gdrive_note = e; cx.notify(); }
                        }
                    })))
                    .child(small_button("gd-restore", "Restore", false).on_click(cx.listener(|this, _, _, cx| {
                        let tok = this.store.read(cx).prefs().gdrive_token.clone();
                        this.gdrive_note = "Downloading…".into();
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move { crate::gdrive::download(&tok) }).await;
                            let _ = this.update(cx, |this, cx| {
                                this.gdrive_note = match res.and_then(|b| this.store.update(cx, |s, cx| s.restore(b, cx))) {
                                    Ok(n) => format!("Restored {n} series from Google Drive."),
                                    Err(e) => e,
                                };
                                cx.notify();
                            });
                        }).detach();
                    }))),
            )
            .when(!self.gdrive_note.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.gdrive_note.clone())));
        let sh_kind = crate::selfhosted::ServerKind::from_key(&prefs.self_hosted_kind);
        let selfhosted_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Self-hosted server", "Connect Komga, Kavita, or Suwayomi-Server (credentials encrypted with Windows DPAPI)."))
            .child(
                div().flex().flex_wrap().gap(u(6.)).children([
                    crate::selfhosted::ServerKind::Komga,
                    crate::selfhosted::ServerKind::Kavita,
                    crate::selfhosted::ServerKind::Suwayomi,
                ].into_iter().map(|k| {
                    let store = self.store.clone();
                    small_button(SharedString::from(format!("sh-kind-{}", k.key())), k.label(), sh_kind == k).on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.self_hosted_kind = k.key().into()));
                    })
                })),
            )
            .child(
                div().flex().flex_wrap().gap(u(8.))
                    .child(div().w(u(260.)).child(self.sh_url_input.clone()))
                    .child(div().w(u(185.)).child(self.sh_user_input.clone()))
                    .child(div().w(u(210.)).child(self.sh_key_input.clone()))
                    .child(small_button("sh-test", "Test connection", true).on_click(cx.listener(|this, _, _, cx| {
                        let p = this.store.read(cx).prefs().clone();
                        let kind = crate::selfhosted::ServerKind::from_key(&p.self_hosted_kind);
                        this.sh_note = "Testing…".into();
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move {
                                crate::selfhosted::test_connection(kind, &p.self_hosted_url, &p.self_hosted_user, &p.self_hosted_key)
                            }).await;
                            let _ = this.update(cx, |this, cx| {
                                this.sh_note = res.unwrap_or_else(|e| e);
                                cx.notify();
                            });
                        }).detach();
                    }))),
            )
            .when(insecure_http_url(&self.sh_url_input.read(cx).text), |d| {
                d.child(div().text_size(u(12.)).text_color(rgb(0xF59E0B)).child("Warning: plain http:// sends credentials unencrypted outside localhost."))
            })
            .when(!self.sh_note.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.sh_note.clone())));
        let cbz_pw_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .items_center()
            .gap_4()
            .child(label("CBZ archive password", "Optional AES-256 password for newly downloaded and opened CBZ archives (encrypted with DPAPI)."))
            .child(div().flex_none().w(u(260.)).child(self.cbz_pw_input.clone()));
        let ocr_lang_row = row(
            "OCR language (Windows Media OCR)",
            "Language pack used when pressing T / OCR in the reader for Japanese/Korean raws.",
            div().flex().flex_wrap().gap(u(6.)).children([("", "Auto"), ("ja", "Japanese"), ("ko", "Korean"), ("en-US", "English")].into_iter().map(|(k, lbl)| {
                let store = self.store.clone();
                small_button(SharedString::from(format!("ocr-lang-{k}")), lbl, prefs.ocr_lang == k).on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.ocr_lang = k.into()));
                })
            })),
        );
        let doh_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(row(
                "DNS-over-HTTPS (DoH)",
                "Resolve extension domains over encrypted HTTPS DNS queries.",
                div().flex().flex_wrap().gap(u(6.)).children([("", "Off"), ("cloudflare", "Cloudflare"), ("google", "Google"), ("quad9", "Quad9"), ("adguard", "AdGuard"), ("custom", "Custom")].into_iter().map(|(k, lbl)| {
                    let store = self.store.clone();
                    small_button(SharedString::from(format!("doh-{k}")), lbl, prefs.doh_provider == k).on_click(move |_, window, cx| {
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.doh_provider = k.into()));
                        window.dispatch_action(Box::new(crate::ApplyNetwork), cx);
                    })
                })),
            ))
            .when(prefs.doh_provider == "custom", |d| {
                d.child(div().w(u(380.)).child(self.doh_url_input.clone()))
            });
        let data_saver_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(row(
                "Data Saver compression",
                "Re-compress large downloaded pages (>180 KB) and optionally route image requests through a WebP proxy.",
                div().flex().flex_wrap().items_center().gap(u(8.))
                    .child(crate::ui::toggle_switch("ds-toggle", prefs.data_saver, None).on_click(cx.listener(|this, _, window, cx| {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.data_saver = !p.data_saver));
                        window.dispatch_action(Box::new(crate::ApplyNetwork), cx);
                    })))
                    .children([(50u32, "50%"), (65, "65%"), (80, "80%")].into_iter().map(|(q, lbl)| {
                        let store = self.store.clone();
                        let cur_q = if prefs.data_saver_quality == 0 { 65 } else { prefs.data_saver_quality };
                        small_button(SharedString::from(format!("ds-q-{q}")), lbl, cur_q == q).on_click(move |_, window, cx| {
                            store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.data_saver_quality = q));
                            window.dispatch_action(Box::new(crate::ApplyNetwork), cx);
                        })
                    })),
            ))
            .when(prefs.data_saver, |d| d.child(div().w(u(380.)).child(self.ds_proxy_input.clone())));
        let clear_cookies_row = row(
            "Cookies & WebView data",
            "Wipes extension host cookies, per-site User-Agents, OkHttp cache, and WebView2 cache.",
            div().flex().items_center().gap(u(8.))
                .when(!self.cookie_note.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.cookie_note.clone())))
                .child(small_button("clear-cookies-btn", if self.confirm_maint == Some("cookies") { "Confirm clear?" } else { "Clear cookies" }, self.confirm_maint == Some("cookies")).on_click(cx.listener(|this, _, window, cx| {
                    if this.confirm_maint != Some("cookies") {
                        this.confirm_maint = Some("cookies");
                        return cx.notify();
                    }
                    this.confirm_maint = None;
                    window.dispatch_action(Box::new(crate::ClearHostCookies), cx);
                    this.cookie_note = "Cookies & WebView cache cleared.".into();
                    cx.notify();
                }))),
        );
        let mangadex_auth_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(label("MangaDex auto-renew auth", "Optional personal OAuth refresh token auto-renewed at launch (encrypted with DPAPI)."))
            .child(
                div().flex().flex_wrap().items_center().gap(u(8.))
                    .child(div().flex_1().min_w(u(260.)).child(self.md_rt_input.clone()))
                    .child(small_button("md-renew-btn", "Renew now", false).on_click(cx.listener(|this, _, _, cx| {
                        let rt = this.store.read(cx).prefs().mangadex_refresh_token.clone();
                        this.md_note = "Renewing…".into();
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move { crate::track::refresh_mangadex_auth(&rt) }).await;
                            let _ = this.update(cx, |this, cx| {
                                match res {
                                    Ok((_, new_rt, _)) => {
                                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.mangadex_refresh_token = new_rt));
                                        this.md_note = "MangaDex token renewed ✓".into();
                                    }
                                    Err(e) => this.md_note = e,
                                }
                                cx.notify();
                            });
                        }).detach();
                    })))
                    .when(!self.md_note.is_empty(), |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::accent_text())).child(self.md_note.clone()))),
            );
        let log_diag_row = row(
            "Log level & diagnostics",
            "Control in-memory log verbosity and export a redacted diagnostic .zip bundle.",
            div().flex().flex_wrap().items_center().gap(u(6.))
                .children(crate::diag::LEVELS.into_iter().map(|(k, lbl)| {
                    let store = self.store.clone();
                    let cur = if prefs.log_level.is_empty() { "info" } else { prefs.log_level.as_str() };
                    small_button(SharedString::from(format!("loglvl-{k}")), lbl, cur == k).on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.log_level = k.into()));
                    })
                }))
                .child(small_button("diag-export-btn", "Export bundle", true).on_click(cx.listener(|this, _, _, cx| {
                    let rx = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some("nanoyomi-plus-diagnostics.zip"));
                    let sys = serde_json::json!({
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH,
                        "version": env!("CARGO_PKG_VERSION"),
                        "library_count": this.store.read(cx).library().len(),
                        "theme": this.store.read(cx).prefs().theme,
                        "host_heap_mb": this.store.read(cx).prefs().host_heap_mb,
                    }).to_string();
                    let mut p = this.store.read(cx).prefs().clone();
                    p.webdav_pass.clear();
                    p.gdrive_token.clear();
                    p.self_hosted_key.clear();
                    p.cbz_password.clear();
                    p.mangadex_refresh_token.clear();
                    p.privacy_pin_hash.clear();
                    let p_json = serde_json::to_string_pretty(&p).unwrap_or_default();
                    cx.spawn(async move |this, cx| {
                        let Ok(Ok(Some(path))) = rx.await else { return };
                        let note = match crate::diag::export_bundle(&path, &sys, &p_json) {
                            Ok(()) => format!("Saved diagnostics to {}", path.display()),
                            Err(e) => format!("Couldn't export diagnostics: {e}"),
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.maint_note = note;
                            cx.notify();
                        });
                    }).detach();
                }))),
        );
        let sections: Vec<gpui::Div> = match self.page {
            0 => {
                let paged = [Some(reading), paged_mode.then_some(page_layout), (paged_mode && (double || layout_auto)).then_some(page_offset), (paged_mode && (double || layout_auto)).then_some(invert_double_row), (paged_mode && (double || layout_auto)).then_some(center_margin_row), Some(page_spacing), Some(split_row), Some(rotate_row), Some(crop_row)];
                let display = [Some(reader_bg), paged_mode.then_some(reader_scale), (!paged_mode).then_some(column_width), (!paged_mode).then_some(smart_scale_row), (!paged_mode).then_some(side_pad_row), Some(reader_brightness), Some(reader_tint), warm_row];
                let controls = [Some(tap_zones), Some(v_tap_row), Some(tap_inv_row), Some(tap_sml_row), Some(tap_overlay_row), paged_mode.then_some(zoom_start_row), Some(keep_zoom_row), Some(zoom_in_lock_row), Some(zoom_out_lock_row), (!paged_mode).then_some(auto_scroll), (!paged_mode).then_some(vzoom_row), Some(preload_row), Some(mark_pct_row), Some(skip_row), Some(reader_skip_duplicates), Some(preserve_pos), Some(always_tr_row), Some(force_hseek_row), Some(bottom_btns_row), Some(ocr_lang_row), Some(reader_hud)];
                vec![
                    section("Pages", "", many(paged.into_iter().flatten().collect())),
                    section("Webtoons & preloading", "", many(vec![webtoon, split_tall, aggressive, ahead])),
                    section("Display & colour", "", many(display.into_iter().flatten().collect())),
                    section("Controls", "", many(controls.into_iter().flatten().collect())),
                    section("Screen", "", one(fullscreen)),
                    section("Privacy", "", one(incognito)),
                ]
            }
            1 => vec![
                section("Theme", "Apply a built-in palette in a clean 3×4 grid, toggle Pure black overlay, override the accent, or create custom JSON themes.", many(vec![theme_picker, pure_black_row, accent_picker, custom_editor])),
                section("Dates & timestamps", "", many(vec![rel_ts_row, date_fmt_row, time_fmt_row])),
                section("Navigation & series page", "", many(vec![sidebar_row, series_page, adaptive_row])),
                section("Fonts", format!("Search all of Google Fonts, then click a font’s download icon before using it. It saves to the {} fonts folder.", crate::ui::APP_NAME), card(font_rows.collect())),
            ],
            2 => vec![
                section("Startup & layout", "", many(vec![startup, empty_cats_row, tag_sort_row, source_badges, extra_badges, mark_duplicates_read, scanlator_row, auto_link_row])),
                section("Library updates & local source", "", many(vec![fetch_metadata, fetch_chapters, auto_update_row, forecast, smart_updates, local_source_row])),
                section("Categories", "Shelves for your library. Choose a default for new series, hide shelves without deleting them, or drag to reorder. They sync with your phone through SyncYomi.", many(vec![categories, privacy_pin_row])),
                section("NSFW", "Based on the content warning each extension repo gives its extensions. A source the repo doesn't flag isn't hidden.", many(vec![nsfw_rows, nsfw_categories])),
            ],
            3 => {
                let mut dl_rows = vec![downloads, location, kind, cbz_pw_row, concurrency_row, page_conc_row, skip_retry_row, group_src_row, auto_delete_row, del_manual_row, auto_delete_keep_row, auto_del_remove_row];
                if let Some(ex) = excluded_cats_row {
                    dl_rows.push(ex);
                }
                dl_rows.push(badge);
                vec![
                    section("Downloads", "", many(dl_rows)),
                    section("Storage", "", many(vec![usage_bar, storage, pages])),
                ]
            }
            4 => vec![
                section("Tracking services", format!("Link a series from its page under Tracking. Chapters you read in {} then count on your list there.", crate::ui::APP_NAME), tracking),
                section("Tracking sync & Discord", "Optional progress syncing and local Discord Rich Presence.", many(vec![track_mark_row, track_sync_row, discord_row, discord_id_row])),
                div().w_full().child(one(sync)),
                section("Self-hosted servers", "Optional Komga, Kavita, or Suwayomi-Server connection.", one(selfhosted_card)),
                section("Backups", "Export/import Mihon .tachibk or JSON files, sync with WebDAV or Google Drive, or schedule automatic local backups.", many(vec![backup, webdav_card, gdrive_card, auto_backup_card])),
            ],
            _ => {
                let mut v = vec![if crate::update::current().is_some() {
                    section("Updates", "", card(updates))
                } else {
                    section("Updates", "", one(dev_version))
                }];
                v.push(section("Network & privacy", "", many(vec![solver, ua_row, doh_row, data_saver_row, mangadex_auth_row, clear_cookies_row, redact_row])));
                v.push(section("Extensions", "", one(heap)));
                v.push(section("Maintenance & tools", "", many(vec![log_diag_row, maint_row, adv_tools])));
                v
            }
        };
        let (title, about, _) = PAGES[self.page];
        let menu = div().flex_none().w(u(200.)).flex().flex_col().gap(u(2.)).children(PAGES.iter().enumerate().map(|(i, &(name, _, kanji))| {
            let on = self.search_query.is_empty() && i == self.page;
            item(("settings-page", i), ja(kanji, on, false), name.into(), on, false).on_click(cx.listener(move |this, _, _, cx| {
                this.page = i;
                this.search_query.clear();
                this.search.update(cx, |s, cx| s.clear(cx));
                this.scroll = Default::default(); // each page opens at the top
                cx.notify();
            }))
        }));
        let q = self.search_query.clone();
        let page = if !q.is_empty() {
            let hits: Vec<_> = SETTING_INDEX
                .iter()
                .filter(|(name, kw, pg)| {
                    let p = PAGES[*pg];
                    name.to_lowercase().contains(&q)
                        || kw.to_lowercase().contains(&q)
                        || p.0.to_lowercase().contains(&q)
                        || p.1.to_lowercase().contains(&q)
                })
                .collect();
            let body: AnyElement = if hits.is_empty() {
                div()
                    .p(u(20.))
                    .rounded(u(10.))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .bg(rgb(theme::panel_bg()))
                    .text_color(rgb(theme::muted()))
                    .child(format!("No settings match \"{q}\"."))
                    .into_any_element()
            } else {
                card(
                    hits.into_iter()
                        .enumerate()
                        .map(|(hi, &(name, kw, pg))| {
                            let pg_name = PAGES[pg].0;
                            div()
                                .id(("set-hit", hi))
                                .w_full()
                                .py(u(12.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(12.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(u(2.))
                                        .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(name))
                                        .child(div().text_size(u(12.)).text_color(rgb(theme::faint())).truncate().child(kw)),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .px(u(9.))
                                        .py(u(3.))
                                        .rounded(u(10.))
                                        .bg(rgb(theme::surface()))
                                        .border_1()
                                        .border_color(rgb(theme::line()))
                                        .font_family(fonts::mono())
                                        .text_size(u(11.))
                                        .text_color(rgb(theme::accent_text()))
                                        .child(pg_name),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.page = pg;
                                    this.search_query.clear();
                                    this.search.update(cx, |s, cx| s.clear(cx));
                                    this.scroll = Default::default();
                                    cx.notify();
                                }))
                                .into_any_element()
                        })
                        .collect(),
                )
                .into_any_element()
            };
            div()
                .w_full()
                .max_w(u(980.))
                .flex()
                .flex_col()
                .gap(u(20.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .child(div().text_size(u(24.)).font_weight(FontWeight::SEMIBOLD).child("Search results"))
                        .child(div().text_size(u(14.)).text_color(rgb(theme::muted())).child("Click any match to open its section.")),
                )
                .child(body)
        } else {
            div()
                .w_full()
                .max_w(u(980.))
                .flex()
                .flex_col()
                .gap(u(28.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .child(div().text_size(u(24.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(u(14.)).text_color(rgb(theme::muted())).child(about)),
                )
                .children(sections)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(u(24.))
            .pl(u(PAD))
            .pt(u(28.))
            .child(
                div()
                    .pr(u(PAD))
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(u(16.))
                    .child(heading("Settings", ""))
                    .child(div().w(u(320.)).max_w_full().child(self.search.clone())),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(u(32.))
                    .child(menu)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().id("settings-page").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).pr(u(PAD)).pb(u(40.)).child(page))
                            .child(crate::scrollbar(self.scroll.clone())),
                    ),
            )
    }
}

/// A title over a quieter line, taking the room its controls leave.
fn label(title: impl Into<SharedString>, note: impl Into<SharedString>) -> gpui::Div {
    let note: SharedString = note.into();
    div()
        .flex_1()
        .min_w(u(120.))
        .flex()
        .flex_col()
        .gap(u(4.))
        .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .when(!note.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(note)))
}

fn row(title: &'static str, note: impl Into<SharedString>, controls: gpui::Div) -> gpui::Div {
    let text = label(title, note).min_w(u(240.));
    div().w_full().py(u(14.)).flex().flex_wrap().items_center().gap_4().child(text).child(controls.flex_none().flex().gap(u(6.)))
}

/// A bordered box with a line between its rows.
fn card(rows: Vec<AnyElement>) -> gpui::Div {
    div().w_full().rounded(u(10.)).border_1().border_color(rgb(theme::border())).bg(rgb(theme::panel_bg())).children(
        rows.into_iter().enumerate().map(|(i, row)| div().w_full().px(u(16.)).when(i > 0, |d| d.border_t_1().border_color(rgb(theme::border()))).child(row)),
    )
}

/// A card under its own heading.
fn section(title: &'static str, note: impl Into<SharedString>, body: gpui::Div) -> gpui::Div {
    let note: SharedString = note.into();
    let head = div()
        .flex()
        .flex_col()
        .gap(u(2.))
        .child(div().text_size(u(16.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .when(!note.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(note)));
    div().w_full().flex().flex_col().gap(u(10.)).child(head).child(body)
}

fn tile(icon: &'static str, size: f32) -> gpui::Div {
    let icon = gpui::svg().path(icon).size(u(size)).text_color(rgb(theme::muted()));
    div().flex_none().size(u(34.)).rounded(u(8.)).bg(rgb(theme::surface())).flex().items_center().justify_center().child(icon)
}

/// A dot and a few words saying where things stand.
fn status(text: impl Into<SharedString>, dot: u32) -> gpui::Div {
    div()
        .min_w_0()
        .max_w(u(320.))
        .h(u(24.))
        .px(u(10.))
        .rounded(u(12.))
        .border_1()
        .border_color(rgb(theme::line()))
        .flex()
        .items_center()
        .gap(u(6.))
        .text_size(u(12.))
        .text_color(rgb(theme::muted()))
        .child(div().flex_none().size(u(6.)).rounded(u(3.)).bg(rgb(dot)))
        .child(div().min_w_0().truncate().child(text.into()))
}

/// A squared-off button for doing something, unlike the round ones that pick a value.
fn action(id: impl Into<gpui::ElementId>, icon: &'static str, text: &'static str, filled: bool) -> Stateful<gpui::Div> {
    let ink = if filled { theme::on(theme::accent()) } else { theme::text() };
    div()
        .id(id)
        .flex_none()
        .h(u(34.))
        .px(u(14.))
        .rounded(u(8.))
        .flex()
        .items_center()
        .gap(u(8.))
        .border_1()
        .text_size(u(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(ink))
        .cursor_pointer()
        .map(|d| match filled {
            true => d.bg(rgb(theme::accent())).border_color(rgb(theme::accent())).hover(|s| s.bg(rgb(theme::accent_text()))),
            false => d.bg(rgb(theme::surface())).border_color(rgb(theme::line())).hover(|s| s.bg(rgb(theme::hover()))),
        })
        .when(!icon.is_empty(), |d| d.child(gpui::svg().path(icon).flex_none().size(u(15.)).text_color(rgb(ink))))
        .child(text)
}

/// Saves a download setting and applies it to the queue straight away.
fn set_downloads(store: &Entity<Store>, cx: &mut gpui::App, f: impl FnOnce(&mut crate::store::Prefs)) {
    store.update(cx, |s, cx| s.edit_prefs(cx, f));
    let prefs = store.read(cx).prefs();
    crate::downloads::apply(&prefs.download_dir, prefs.download_format);
}

/// A checkbox row. A nested one is a compact line with its note beside the title. A locked one shows its state greyed out and can't be changed.
fn checkbox(id: impl Into<gpui::ElementId>, title: impl Into<gpui::SharedString>, note: &'static str, on: bool, locked: bool, nested: bool) -> gpui::Stateful<gpui::Div> {
    let line = u(22.);
    let title: gpui::SharedString = title.into();
    div()
        .id(id)
        .py(u(if nested { 5. } else { 6. }))
        .flex()
        .items_start()
        .gap(u(12.))
        .when(locked, |d| d.opacity(0.45))
        .when(!locked, |d| d.cursor_pointer())
        .child(
            div().flex_none().h(line).flex().items_center().child(
                div()
                    .size(u(18.))
                    .rounded(u(5.))
                    .border_1()
                    .border_color(rgb(if on { theme::accent() } else { theme::muted() }))
                    .when(on, |d| d.bg(rgb(theme::accent())))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| d.child(crate::check(13., theme::on(theme::accent())))),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(1.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(u(10.))
                        .line_height(line)
                        .child(div().text_size(u(if nested { 14. } else { 15. })).font_weight(if nested { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD }).child(title))
                        .when(nested && !note.is_empty(), |d| d.child(div().min_w_0().truncate().text_size(u(12.5)).text_color(rgb(theme::faint())).child(note))),
                )
                .when(!nested && !note.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(note))),
        )
}

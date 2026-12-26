//! The library on disk as SQLite, in typed tables. Only what extensions hand us stays opaque, as text: a series' manga details and chapter list.
//!
//! A field added to `Data`, `Series` or anything inside them has to be added here as well, or it is lost on restart.
//! The round trip test builds every struct without `..Default::default()`, so a new field stops it compiling until it is filled in, and then it fails until it is saved.

use super::{Category, ChapterProgress, Data, Progress, ReadEvent, ReaderPrefs, SavedSearch, Series, SeriesOverride, SessionStat, Track};
use crate::downloads::Format;
use crate::extensions::Repo;
use crate::sync::{Meta, Snapshot};
use crate::track::Login;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, Transaction, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;
type Chapters = Arc<Vec<Value>>;

/// The first layout, which is what `SCHEMA` creates for a new file.
const FIRST: i64 = 2;
/// Latest schema layout (`FIRST` + legacy SQL `MIGRATIONS` + v11 normalized `chapters` / `series_id`).
const LATEST: i64 = FIRST + MIGRATIONS.len() as i64 + 1;

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS chapter_progress (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, chapter TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, PRIMARY KEY (key, chapter)) WITHOUT ROWID;
     INSERT OR IGNORE INTO chapter_progress(key, chapter, page, pages)
     SELECT s.key, s.read_url, s.read_page, s.read_pages FROM series s
     WHERE s.read_url IS NOT NULL AND s.read_page IS NOT NULL AND s.read_pages IS NOT NULL AND s.read_pages > 0
       AND NOT EXISTS (SELECT 1 FROM marks m WHERE m.key = s.key AND m.kind = 0 AND m.chapter = s.read_url AND m.read = 0);",
    "ALTER TABLE trackers ADD COLUMN score_format TEXT NOT NULL DEFAULT '';",
    // Separate category ids with its position
    "CREATE TABLE categories_new (
        id INTEGER PRIMARY KEY,
        pos INTEGER NOT NULL UNIQUE,
        name TEXT NOT NULL,
        sort INTEGER NOT NULL UNIQUE,
        flags INTEGER NOT NULL,
        uid INTEGER NOT NULL,
        version INTEGER NOT NULL
    );
    INSERT INTO categories_new (id, pos, name, sort, flags, uid, version)
    SELECT sort + 1, pos, name, sort, flags, uid, version
    FROM categories;
    DROP TABLE categories;
    ALTER TABLE categories_new RENAME TO categories;",
    // Update category references to use id instead of order (all kinds, including sync snapshots)
    "
    DELETE FROM series_categories
    WHERE category NOT IN (
        SELECT sort FROM categories
    );

    UPDATE series_categories
    SET category = category + 1;

    DELETE FROM setting_items
    WHERE key = 'nsfw_categories'
    AND CAST(value AS INTEGER) NOT IN (
        SELECT sort FROM categories
    );

    UPDATE setting_items
    SET value = CAST(value AS INTEGER) + 1
    WHERE key = 'nsfw_categories';
    ",
    // Create a table that stores category order snapshot for each sync version
    "
    CREATE TABLE IF NOT EXISTS sent_category_orders (
        key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE,
        kind INTEGER NOT NULL,
        pos INTEGER NOT NULL,
        category_order INTEGER NOT NULL,
        PRIMARY KEY (key, kind, pos)
    ) WITHOUT ROWID;

    INSERT INTO sent_category_orders (key, kind, pos, category_order)
    SELECT sc.key, sc.kind, sc.pos, c.sort
    FROM series_categories sc
    JOIN categories c ON c.id = sc.category
    WHERE sc.kind != 0;
    ",
    "ALTER TABLE categories ADD COLUMN modified INTEGER NOT NULL DEFAULT 0;",
    // L2.1.1: enforce category uniqueness, split sync category snapshots for real FK, and add missing query indexes.
    "
    WITH dup_uids AS (
        SELECT id, ROW_NUMBER() OVER (PARTITION BY uid ORDER BY pos, id) AS rn
        FROM categories
        WHERE uid != 0
    )
    UPDATE categories SET uid = 0 WHERE id IN (SELECT id FROM dup_uids WHERE rn > 1);

    WITH dup_names AS (
        SELECT id, ROW_NUMBER() OVER (PARTITION BY name COLLATE NOCASE ORDER BY pos, id) AS rn
        FROM categories
    )
    UPDATE categories SET name = name || ' (' || id || ')' WHERE id IN (SELECT id FROM dup_names WHERE rn > 1);

    CREATE UNIQUE INDEX IF NOT EXISTS categories_uid ON categories(uid) WHERE uid != 0;
    CREATE UNIQUE INDEX IF NOT EXISTS categories_name_nocase ON categories(name COLLATE NOCASE);

    CREATE TABLE IF NOT EXISTS sent_categories (
        key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE,
        kind INTEGER NOT NULL,
        pos INTEGER NOT NULL,
        category INTEGER NOT NULL,
        PRIMARY KEY (key, kind, pos)
    ) WITHOUT ROWID;
    INSERT OR IGNORE INTO sent_categories (key, kind, pos, category)
    SELECT key, kind, pos, category FROM series_categories WHERE kind != 0;

    CREATE TABLE series_categories_new (
        key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE,
        kind INTEGER NOT NULL CHECK (kind = 0),
        pos INTEGER NOT NULL,
        category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
        PRIMARY KEY (key, kind, pos)
    ) WITHOUT ROWID;
    INSERT INTO series_categories_new (key, kind, pos, category)
    SELECT key, kind, pos, category FROM series_categories
    WHERE kind = 0 AND category IN (SELECT id FROM categories);
    DROP TABLE series_categories;
    ALTER TABLE series_categories_new RENAME TO series_categories;
    CREATE INDEX IF NOT EXISTS series_categories_category ON series_categories(category);

    CREATE TABLE IF NOT EXISTS read_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, url TEXT NOT NULL, chapter_url TEXT NOT NULL, chapter_name TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS reading_sessions (
        day TEXT NOT NULL, series_key TEXT NOT NULL, seconds INTEGER NOT NULL, pages INTEGER NOT NULL, chapters INTEGER NOT NULL, PRIMARY KEY (day, series_key)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS saved_searches (
        id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, name TEXT NOT NULL, query TEXT NOT NULL, filters_json TEXT NOT NULL, created_at INTEGER NOT NULL);

    CREATE INDEX IF NOT EXISTS read_events_series_at ON read_events(source, url, chapter_url, at DESC);
    CREATE INDEX IF NOT EXISTS reading_sessions_series ON reading_sessions(series_key);
    CREATE INDEX IF NOT EXISTS saved_searches_source_at ON saved_searches(source, created_at DESC);
    CREATE INDEX IF NOT EXISTS series_lib_source ON series(in_library, source);
    CREATE INDEX IF NOT EXISTS series_read_at ON series(read_at DESC);
    ",
    // L2.1.3: merge reader_prefs, reader_prefs_ext, and reader_prefs_ext2 into one table.
    "
    CREATE TABLE IF NOT EXISTS reader_prefs (
        key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE,
        mode TEXT NOT NULL DEFAULT '', double_page INTEGER, shift_pages INTEGER, page_gap INTEGER,
        bg TEXT NOT NULL DEFAULT '', scale TEXT NOT NULL DEFAULT '', column_w INTEGER
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS reader_prefs_ext (
        key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE,
        crop_borders INTEGER, split_wide INTEGER, side_padding INTEGER, warm_strength INTEGER
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS reader_prefs_ext2 (
        key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE,
        page_layout TEXT NOT NULL DEFAULT '', rotate_wide INTEGER
    ) WITHOUT ROWID;

    CREATE TABLE reader_prefs_new (
        key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE,
        mode TEXT NOT NULL DEFAULT '', double_page INTEGER, shift_pages INTEGER, page_gap INTEGER,
        bg TEXT NOT NULL DEFAULT '', scale TEXT NOT NULL DEFAULT '', column_w INTEGER,
        crop_borders INTEGER, split_wide INTEGER, side_padding INTEGER, warm_strength INTEGER,
        page_layout TEXT NOT NULL DEFAULT '', rotate_wide INTEGER
    ) WITHOUT ROWID;

    INSERT INTO reader_prefs_new (
        key, mode, double_page, shift_pages, page_gap, bg, scale, column_w,
        crop_borders, split_wide, side_padding, warm_strength, page_layout, rotate_wide
    )
    SELECT
        k.key,
        COALESCE(r.mode, ''), r.double_page, r.shift_pages, r.page_gap,
        COALESCE(r.bg, ''), COALESCE(r.scale, ''), r.column_w,
        e.crop_borders, e.split_wide, e.side_padding, e.warm_strength,
        COALESCE(e2.page_layout, ''), e2.rotate_wide
    FROM (
        SELECT key FROM reader_prefs
        UNION
        SELECT key FROM reader_prefs_ext
        UNION
        SELECT key FROM reader_prefs_ext2
    ) k
    LEFT JOIN reader_prefs r ON r.key = k.key
    LEFT JOIN reader_prefs_ext e ON e.key = k.key
    LEFT JOIN reader_prefs_ext2 e2 ON e2.key = k.key
    WHERE k.key IN (SELECT key FROM series);

    DROP TABLE reader_prefs_ext2;
    DROP TABLE reader_prefs_ext;
    DROP TABLE reader_prefs;
    ALTER TABLE reader_prefs_new RENAME TO reader_prefs;
    ",
];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value);
CREATE TABLE IF NOT EXISTS setting_items (key TEXT NOT NULL, sub TEXT NOT NULL, pos INTEGER NOT NULL, value, PRIMARY KEY (key, sub, pos)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS fonts (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS repos (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, name TEXT NOT NULL, key TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS categories (id INTEGER PRIMARY KEY, pos INTEGER NOT NULL UNIQUE, name TEXT NOT NULL, sort INTEGER NOT NULL UNIQUE, flags INTEGER NOT NULL, uid INTEGER NOT NULL, version INTEGER NOT NULL, modified INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS categories_uid ON categories(uid) WHERE uid != 0;
CREATE UNIQUE INDEX IF NOT EXISTS categories_name_nocase ON categories(name COLLATE NOCASE);
CREATE TABLE IF NOT EXISTS trackers (tracker INTEGER PRIMARY KEY, access TEXT NOT NULL, refresh TEXT NOT NULL, expires INTEGER NOT NULL, user TEXT NOT NULL, user_id INTEGER NOT NULL, score_format TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS series (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL UNIQUE, pos INTEGER NOT NULL, source TEXT NOT NULL, source_name TEXT NOT NULL, manga TEXT NOT NULL,
    in_library INTEGER NOT NULL, added_at INTEGER NOT NULL, scanlators_chosen INTEGER NOT NULL, independent_chapters INTEGER NOT NULL,
    history_cleared_at INTEGER NOT NULL, read_url TEXT, read_name TEXT, read_page INTEGER, read_pages INTEGER, read_at INTEGER,
    chapter_count INTEGER NOT NULL DEFAULT 0, unread_count INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS series_pos ON series(pos);
CREATE INDEX IF NOT EXISTS series_lib_source ON series(in_library, source);
CREATE INDEX IF NOT EXISTS series_read_at ON series(read_at DESC);
CREATE TABLE IF NOT EXISTS chapters (
    series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE,
    pos INTEGER NOT NULL,
    url TEXT NOT NULL,
    name TEXT,
    chapter_number REAL,
    scanlator TEXT,
    date_upload INTEGER,
    memo TEXT,
    extra TEXT,
    PRIMARY KEY (series_id, pos)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS chapters_series_url ON chapters(series_id, url);
CREATE TABLE IF NOT EXISTS hidden_scanlators (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, pos INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY (series_id, pos)) WITHOUT ROWID;
-- kind 0 is the series itself, 1 and 2 what the two sync files last saw, so the tables below hold all three.
CREATE TABLE IF NOT EXISTS sent (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL, in_library INTEGER NOT NULL, read_url TEXT, read_page INTEGER, read_at INTEGER, PRIMARY KEY (series_id, kind)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS marks (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL, chapter TEXT NOT NULL, read INTEGER NOT NULL, PRIMARY KEY (series_id, kind, chapter)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS bookmarks (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL, chapter TEXT NOT NULL, PRIMARY KEY (series_id, kind, chapter)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS chapter_progress (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, chapter TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, PRIMARY KEY (series_id, chapter)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS series_categories (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL CHECK (kind = 0), pos INTEGER NOT NULL, category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE, PRIMARY KEY (series_id, kind, pos)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS series_categories_category ON series_categories(category);
CREATE TABLE IF NOT EXISTS sent_categories (series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL, pos INTEGER NOT NULL, category INTEGER NOT NULL, PRIMARY KEY (series_id, kind, pos)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS sent_category_orders (
    series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    pos INTEGER NOT NULL,
    category_order INTEGER NOT NULL,
    PRIMARY KEY (series_id, kind, pos)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS tracks (
    series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE, kind INTEGER NOT NULL, pos INTEGER NOT NULL, tracker INTEGER NOT NULL, library_id INTEGER NOT NULL,
    media_id INTEGER NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL, last_read REAL NOT NULL, total INTEGER NOT NULL, score REAL NOT NULL, status INTEGER NOT NULL,
    started INTEGER NOT NULL, finished INTEGER NOT NULL, private INTEGER NOT NULL, PRIMARY KEY (series_id, kind, pos)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS reader_prefs (
    series_id INTEGER PRIMARY KEY REFERENCES series(id) ON DELETE CASCADE,
    mode TEXT NOT NULL DEFAULT '', double_page INTEGER, shift_pages INTEGER, page_gap INTEGER,
    bg TEXT NOT NULL DEFAULT '', scale TEXT NOT NULL DEFAULT '', column_w INTEGER,
    crop_borders INTEGER, split_wide INTEGER, side_padding INTEGER, warm_strength INTEGER,
    page_layout TEXT NOT NULL DEFAULT '', rotate_wide INTEGER) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS read_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, url TEXT NOT NULL, chapter_url TEXT NOT NULL, chapter_name TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS read_events_at ON read_events(at DESC);
CREATE INDEX IF NOT EXISTS read_events_series_at ON read_events(source, url, chapter_url, at DESC);
CREATE TABLE IF NOT EXISTS reading_sessions (
    day TEXT NOT NULL, series_key TEXT NOT NULL, seconds INTEGER NOT NULL, pages INTEGER NOT NULL, chapters INTEGER NOT NULL, PRIMARY KEY (day, series_key)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS reading_sessions_series ON reading_sessions(series_key);
CREATE TABLE IF NOT EXISTS series_overrides (
    key TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', author TEXT NOT NULL DEFAULT '', artist TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '', genre TEXT NOT NULL DEFAULT '', status INTEGER, cover_path TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '') WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS saved_searches (
    id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, name TEXT NOT NULL, query TEXT NOT NULL, filters_json TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS saved_searches_source_at ON saved_searches(source, created_at DESC);
";

/// Per-section in-process hashes so a save only diffs the child tables that actually changed
/// and hot progress writes never touch `sync`/`sync1` snapshots or unrelated marks.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct SeriesHashes {
    core: u64,
    hidden: u64,
    chapter_progress: u64,
    reader: u64,
    live_marks: u64,
    live_bookmarks: u64,
    live_categories: u64,
    live_tracks: u64,
    sync: u64,
    sync1: u64,
}

/// What a series row looks like on disk, so a save can skip what hasn't changed.
struct Saved {
    id: i64,
    pos: usize,
    hashes: SeriesHashes,
    /// `None` when chapters were lazily skipped and must not be overwritten on save.
    chapters: Option<Chapters>,
}

#[derive(Clone, Copy)]
enum LoadMode {
    All,
    LazyNonLibrary,
    #[cfg(test)]
    LazyAll,
}

struct ChapterRow {
    url: String,
    name: Option<String>,
    chapter_number: Option<f64>,
    scanlator: Option<String>,
    date_upload: Option<i64>,
    memo: Option<String>,
    extra: Option<String>,
}

/// Losslessly splits one chapter JSON object into normalized columns plus `extra` for any unknown/typed-mismatch/explicit-null fields.
fn encode_chapter(v: &Value) -> ChapterRow {
    let Some(obj) = v.as_object() else {
        let mut raw = serde_json::Map::new();
        raw.insert("__raw__".into(), v.clone());
        return ChapterRow {
            url: String::new(),
            name: None,
            chapter_number: None,
            scanlator: None,
            date_upload: None,
            memo: None,
            extra: Some(Value::Object(raw).to_string()),
        };
    };
    let mut extra = serde_json::Map::new();
    let mut url = String::new();
    let mut name = None;
    let mut chapter_number = None;
    let mut scanlator = None;
    let mut date_upload = None;
    let mut memo = None;
    for (k, val) in obj {
        match k.as_str() {
            "url" => match val.as_str() {
                Some(s) => url = s.to_owned(),
                None => {
                    extra.insert(k.clone(), val.clone());
                }
            },
            "name" => match val.as_str() {
                Some(s) => name = Some(s.to_owned()),
                None => {
                    extra.insert(k.clone(), val.clone());
                }
            },
            "chapterNumber" => match val.as_f64() {
                Some(n) if val.as_number().is_some_and(|num| num.is_f64()) && n.is_finite() => {
                    chapter_number = Some(n);
                }
                _ => {
                    extra.insert(k.clone(), val.clone());
                }
            },
            "scanlator" => match val.as_str() {
                Some(s) => scanlator = Some(s.to_owned()),
                None => {
                    extra.insert(k.clone(), val.clone());
                }
            },
            "dateUpload" => match val.as_i64() {
                Some(n) => date_upload = Some(n),
                None => {
                    extra.insert(k.clone(), val.clone());
                }
            },
            "memo" if val.is_object() => {
                memo = Some(val.to_string());
            }
            _ => {
                extra.insert(k.clone(), val.clone());
            }
        }
    }
    let extra = (!extra.is_empty()).then(|| Value::Object(extra).to_string());
    ChapterRow { url, name, chapter_number, scanlator, date_upload, memo, extra }
}

/// Reconstructs the exact chapter JSON object from normalized columns + `extra`.
fn decode_chapter(
    url: String,
    name: Option<String>,
    chapter_number: Option<f64>,
    scanlator: Option<String>,
    date_upload: Option<i64>,
    memo: Option<String>,
    extra: Option<String>,
) -> Res<Value> {
    let mut obj = match extra {
        Some(raw) => match serde_json::from_str::<Value>(&raw)? {
            Value::Object(mut m) => {
                if name.is_none()
                    && chapter_number.is_none()
                    && scanlator.is_none()
                    && date_upload.is_none()
                    && memo.is_none()
                    && m.len() == 1
                    && let Some(orig) = m.remove("__raw__")
                {
                    return Ok(orig);
                }
                m
            }
            other => return Ok(other),
        },
        None => serde_json::Map::new(),
    };
    if !obj.contains_key("url") {
        obj.insert("url".into(), Value::String(url));
    }
    if let Some(s) = name {
        obj.insert("name".into(), Value::String(s));
    }
    if let Some(n) = chapter_number
        && let Some(num) = serde_json::Number::from_f64(n)
    {
        obj.insert("chapterNumber".into(), Value::Number(num));
    }
    if let Some(s) = scanlator {
        obj.insert("scanlator".into(), Value::String(s));
    }
    if let Some(n) = date_upload {
        obj.insert("dateUpload".into(), Value::Number(n.into()));
    }
    if let Some(m) = memo {
        obj.insert("memo".into(), serde_json::from_str(&m)?);
    }
    Ok(Value::Object(obj))
}

fn write_chapters(tx: &Transaction, series_id: i64, list: &[Value]) -> Res<()> {
    tx.prepare_cached("DELETE FROM chapters WHERE series_id = ?1")?.execute([series_id])?;
    let mut ins = tx.prepare_cached(
        "INSERT INTO chapters(series_id, pos, url, name, chapter_number, scanlator, date_upload, memo, extra)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    for (pos, ch) in list.iter().enumerate() {
        let row = encode_chapter(ch);
        ins.execute(params![
            series_id,
            pos as i64,
            row.url,
            row.name,
            row.chapter_number,
            row.scanlator,
            row.date_upload,
            row.memo,
            row.extra,
        ])?;
    }
    Ok(())
}

pub struct Db {
    path: PathBuf,
    conn: Option<Connection>,
    closed: bool,
    series: HashMap<String, Saved>,
    groups: HashMap<&'static str, u64>,
    preserved_secrets: HashMap<String, String>,
}

/// A row key per series, counting repeats so two with the same source and url, or none, both survive.
fn keys(series: &[Series]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    series
        .iter()
        .map(|s| {
            let base = format!("{}\u{1}{}", s.source, s.url());
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n == 1 { base } else { format!("{base}\u{1}{n}") }
        })
        .collect()
}

/// Copies the library to `to` as a consistent snapshot, atomically replacing the last one only once the new one checks out.
pub fn backup(from: &Path, to: &Path) -> Res<()> {
    if !from.is_file() {
        return Err(format!("backup source does not exist: {}", from.display()).into());
    }
    let tmp = to.with_extension("bak.new");
    let _ = std::fs::remove_file(&tmp);
    let result = (|| -> Res<()> {
        let src = Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        src.execute("VACUUM INTO ?1", params![tmp.to_string_lossy()])?;
        drop(src);
        let check = Connection::open(&tmp)?;
        let verdict: String = check.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        drop(check);
        if verdict != "ok" {
            return Err(format!("the copy failed its check: {verdict}").into());
        }
        // Rename replaces `to` atomically without deleting the last good backup first.
        crate::fs_util::rename_retry(&tmp, to)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn flag(v: bool) -> Sql {
    Sql::Integer(v as i64)
}

fn int(v: i64) -> Sql {
    Sql::Integer(v)
}

fn text(v: &str) -> Sql {
    Sql::Text(v.into())
}

/// What `Data` keeps outside the series, as rows. The lists and maps are rows of `setting_items`, a map's empty entries marked by position -1.
#[derive(Debug, Default)]
struct Settings {
    scalars: Vec<(&'static str, Sql)>,
    items: Vec<(&'static str, String, i64, Sql)>,
    fonts: Vec<(String, String)>,
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Pages => "pages",
        Format::Cbz => "cbz",
    }
}

fn settings(d: &Data) -> Settings {
    settings_inner(d, false, None)
}

fn settings_protected(d: &Data, preserved: &HashMap<String, String>) -> Settings {
    settings_inner(d, true, Some(preserved))
}

fn settings_inner(d: &Data, encrypt: bool, preserved: Option<&HashMap<String, String>>) -> Settings {
    let sec = |field: &str, v: &str| {
        if encrypt {
            if v.is_empty()
                && let Some(raw) = preserved.and_then(|m| m.get(field))
            {
                return text(raw);
            }
            text(&crate::security::protect_secret(v))
        } else {
            text(v)
        }
    };
    let json_pref = |field: &str, encoded: String, default_json: &str| {
        if encrypt
            && encoded == default_json
            && let Some(raw) = preserved.and_then(|m| m.get(field))
        {
            return text(raw);
        }
        text(&encoded)
    };
    let default_lib_opts = serde_json::to_string(&crate::store::LibraryOptions::default()).expect("serializable default library settings");
    let (p, n, s) = (&d.prefs, &d.prefs.nsfw, &d.sync);
    let opt = |v: Option<u32>| v.map_or(Sql::Null, |v| int(v as i64));
    let mut out = Settings {
        scalars: vec![
            ("host_heap_mb", opt(p.host_heap_mb)),
            ("vertical_reader", flag(p.vertical_reader)),
            ("right_to_left", flag(p.right_to_left)),
            ("double_page", flag(p.double_page)),
            ("shift_pages", flag(p.shift_pages)),
            ("page_gap", int(p.page_gap as i64)),
            ("sidebar_collapsed", flag(p.sidebar_collapsed)),
            ("auto_download", flag(p.auto_download)),
            ("reader_fullscreen", flag(p.reader_fullscreen)),
            ("chapters_oldest_first", flag(p.chapters_oldest_first)),
            ("hide_cover_hero", flag(p.hide_cover_hero)),
            ("updates_off", flag(p.updates_off)),
            ("migrate_skip_chapters", flag(p.migrate_skip_chapters)),
            ("migrate_skip_categories", flag(p.migrate_skip_categories)),
            ("migrate_delete_downloads", flag(p.migrate_delete_downloads)),
            ("last_update_check", int(p.last_update_check)),
            ("dismissed_update", text(&p.dismissed_update)),
            ("download_dir", text(&p.download_dir)),
            ("start_on", text(&p.start_on)),
            ("download_format", text(format_name(p.download_format))),
            ("download_badge", flag(p.download_badge)),
            ("nsfw.all", flag(n.all)),
            ("nsfw.mixed", flag(n.mixed)),
            ("nsfw.library", flag(n.library)),
            ("nsfw.updates", flag(n.updates)),
            ("nsfw.history", flag(n.history)),
            ("nsfw.downloaded", flag(n.downloaded)),
            ("nsfw.sources", flag(n.sources)),
            ("nsfw.extensions", flag(n.extensions)),
            ("theme", text(&p.theme)),
            ("accent", text(&p.accent)),
            ("adaptive_accent", flag(p.adaptive_accent)),
            ("library_filter", text(&p.library_filter)),
            ("library_sort", text(&p.library_sort)),
            ("library_reversed", flag(p.library_reversed)),
            ("library_display", text(&p.library_display)),
            ("library_card_size", text(&p.library_card_size)),
            ("category_tabs", flag(p.category_tabs)),
            ("default_category", p.default_category.map_or(Sql::Null, int)),
            ("show_source_badge", flag(p.show_source_badge)),
            ("history_list", flag(p.history_list)),
            ("reader_bg", text(&p.reader_bg)),
            ("reader_scale", text(&p.reader_scale)),
            ("reader_column_w", int(p.reader_column_w as i64)),
            ("reader_hud", flag(p.reader_hud)),
            ("reader_brightness", int(p.reader_brightness as i64)),
            ("reader_tint", text(&p.reader_tint)),
            ("reader_tap_zones", text(&p.reader_tap_zones)),
            ("auto_scroll_speed", int(p.auto_scroll_speed as i64)),
            ("updates_view", text(&p.updates_view)),
            ("hide_unread_badge", flag(p.hide_unread_badge)),
            ("show_lang_badge", flag(p.show_lang_badge)),
            ("show_status_badge", flag(p.show_status_badge)),
            ("reader_crop_borders", flag(p.reader_crop_borders)),
            ("reader_split_wide", flag(p.reader_split_wide)),
            ("reader_keep_zoom", flag(p.reader_keep_zoom)),
            ("reader_zoom_start", text(&p.reader_zoom_start)),
            ("reader_preload", int(p.reader_preload as i64)),
            ("reader_mark_read_pct", int(p.reader_mark_read_pct as i64)),
            ("reader_side_padding", int(p.reader_side_padding as i64)),
            ("reader_disable_vertical_zoom", flag(p.reader_disable_vertical_zoom)),
            ("reader_warm_strength", int(p.reader_warm_strength as i64)),
            ("reader_skip_read", flag(p.reader_skip_read)),
            ("reader_skip_duplicates", flag(p.reader_skip_duplicates)),
            ("skip_fetch_metadata", flag(p.skip_fetch_metadata)),
            ("skip_fetch_chapters", flag(p.skip_fetch_chapters)),
            ("smart_updates", flag(p.smart_updates)),
            ("aggressive_pages", flag(p.aggressive_pages)),
            ("split_tall", flag(p.split_tall)),
            ("auto_webtoon", flag(p.auto_webtoon)),
            ("chapter_numbers", flag(p.chapter_numbers)),
            ("show_excluded_updates", flag(p.show_excluded_updates)),
            ("download_ahead", int(p.download_ahead as i64)),
            ("chapter_filter", text(&p.chapter_filter)),
            ("library_options", json_pref("json:library_options", serde_json::to_string(&p.library_options).expect("serializable library settings"), &default_lib_opts)),
            ("mark_duplicates_read", flag(p.mark_duplicates_read)),
            ("hide_library_feed", flag(p.hide_library_feed)),
            ("hide_library_browse", flag(p.hide_library_browse)),
            ("reader_skip_filtered", flag(p.reader_skip_filtered)),
            ("auto_delete_read", flag(p.auto_delete_read)),
            ("auto_delete_keep_bookmarked", flag(p.auto_delete_keep_bookmarked)),
            ("download_concurrency", int(p.download_concurrency as i64)),
            ("auto_backup_hours", int(p.auto_backup_hours as i64)),
            ("auto_backup_count", int(p.auto_backup_count as i64)),
            ("auto_backup_dir", text(&p.auto_backup_dir)),
            ("last_auto_backup", int(p.last_auto_backup)),
            ("auto_update_hours", int(p.auto_update_hours as i64)),
            ("last_library_update", int(p.last_library_update)),
            ("update_skip_completed", flag(p.update_skip_completed)),
            ("update_skip_with_unread", flag(p.update_skip_with_unread)),
            ("update_skip_not_started", flag(p.update_skip_not_started)),
            ("local_dir", text(&p.local_dir)),
            ("scanlator_display", text(&p.scanlator_display)),
            ("auto_link_tracker", flag(p.auto_link_tracker)),
            ("privacy_pin_hash", text(&p.privacy_pin_hash)),
            ("custom_themes_json", text(&p.custom_themes_json)),
            ("pure_black", flag(p.pure_black)),
            ("relative_timestamps", flag(p.relative_timestamps)),
            ("date_format", text(&p.date_format)),
            ("custom_user_agent", text(&p.custom_user_agent)),
            ("auto_delete_on_manual_mark", flag(p.auto_delete_on_manual_mark)),
            ("auto_delete_excluded_cats", json_pref("json:auto_delete_excluded_cats", serde_json::to_string(&p.auto_delete_excluded_cats).expect("serializable categories"), "[]")),
            ("reader_hidden_buttons", json_pref("json:reader_hidden_buttons", serde_json::to_string(&p.reader_hidden_buttons).expect("serializable buttons"), "[]")),
            ("preserve_position_on_read", flag(p.preserve_position_on_read)),
            ("track_on_mark_read", flag(p.track_on_mark_read)),
            ("track_two_way_sync", flag(p.track_two_way_sync)),
            ("discord_rpc", flag(p.discord_rpc)),
            ("discord_client_id", text(&p.discord_client_id)),
            ("tag_sort_tags", text(&p.tag_sort_tags)),
            ("show_empty_categories", flag(p.show_empty_categories)),
            ("reader_smart_scale", flag(p.reader_smart_scale)),
            ("reader_invert_double", flag(p.reader_invert_double)),
            ("reader_center_margin", int(p.reader_center_margin as i64)),
            ("reader_show_tap_zones", flag(p.reader_show_tap_zones)),
            ("time_format", text(&p.time_format)),
            ("hide_updates_nav", flag(p.hide_updates_nav)),
            ("hide_history_nav", flag(p.hide_history_nav)),
            ("hide_feed_nav", flag(p.hide_feed_nav)),
            ("allow_unredacted_logs", flag(p.allow_unredacted_logs)),
            ("webdav_url", text(&p.webdav_url)),
            ("webdav_user", text(&p.webdav_user)),
            ("webdav_pass", sec("webdav_pass", &p.webdav_pass)),
            ("reader_page_layout", text(&p.reader_page_layout)),
            ("reader_rotate_wide", flag(p.reader_rotate_wide)),
            ("reader_disable_zoom_in", flag(p.reader_disable_zoom_in)),
            ("reader_disable_zoom_out", flag(p.reader_disable_zoom_out)),
            ("reader_tap_invert", flag(p.reader_tap_invert)),
            ("reader_tap_smaller", flag(p.reader_tap_smaller)),
            ("reader_vertical_tap_zones", text(&p.reader_vertical_tap_zones)),
            ("reader_always_transition", flag(p.reader_always_transition)),
            ("reader_force_horizontal_seekbar", flag(p.reader_force_horizontal_seekbar)),
            ("download_page_concurrency", int(p.download_page_concurrency as i64)),
            ("download_skip_queue_retry", flag(p.download_skip_queue_retry)),
            ("download_group_by_source", flag(p.download_group_by_source)),
            ("auto_delete_on_remove", flag(p.auto_delete_on_remove)),
            ("trusted_extensions", json_pref("json:trusted_extensions", serde_json::to_string(&p.trusted_extensions).expect("serializable trusted extensions"), "[]")),
            ("history_panorama", flag(p.history_panorama)),
            ("app_lock_enabled", flag(p.app_lock_enabled)),
            ("app_lock_idle_mins", int(p.app_lock_idle_mins as i64)),
            ("app_lock_hello", flag(p.app_lock_hello)),
            ("cbz_password", sec("cbz_password", &p.cbz_password)),
            ("gdrive_token", sec("gdrive_token", &p.gdrive_token)),
            ("webdav_auto_sync", flag(p.webdav_auto_sync)),
            ("webdav_last_sync", int(p.webdav_last_sync)),
            ("self_hosted_kind", text(&p.self_hosted_kind)),
            ("self_hosted_url", text(&p.self_hosted_url)),
            ("self_hosted_user", text(&p.self_hosted_user)),
            ("self_hosted_key", sec("self_hosted_key", &p.self_hosted_key)),
            ("doh_provider", text(&p.doh_provider)),
            ("doh_url", text(&p.doh_url)),
            ("proxy_url", sec("proxy_url", &p.proxy_url)),
            ("use_native_certs", flag(p.use_native_certs)),
            ("allow_insecure_http", flag(p.allow_insecure_http)),
            ("data_saver", flag(p.data_saver)),
            ("data_saver_quality", int(p.data_saver_quality as i64)),
            ("data_saver_proxy", text(&p.data_saver_proxy)),
            ("log_level", text(&p.log_level)),
            ("mangadex_refresh_token", sec("mangadex_refresh_token", &p.mangadex_refresh_token)),
            ("ocr_lang", text(&p.ocr_lang)),
            ("app_icon_mode", text(&p.app_icon_mode)),
            ("app_icon_shape", text(&p.app_icon_shape)),
            ("app_icon_glyph", text(&p.app_icon_glyph)),
            ("app_icon_fixed_accent", flag(p.app_icon_fixed_accent)),
            ("zoom", d.zoom.map_or(Sql::Null, |z| Sql::Real(z as f64))),
            ("solver_url", text(&d.solver_url)),
            ("page_cache_mb", opt(d.page_cache_mb)),
            ("categories_changed", flag(d.categories_changed)),
            ("sync.host", text(&s.host)),
            ("sync.key", sec("sync.key", &s.key)),
            ("sync.device_id", text(&s.device_id)),
            ("sync.cursor", int(s.cursor)),
            ("sync.v1_etag", text(&s.v1_etag)),
        ],
        ..Default::default()
    };
    let mut list = |key: &'static str, sub: &str, values: Vec<Sql>| {
        if values.is_empty() {
            out.items.push((key, sub.to_string(), -1, Sql::Null));
        }
        out.items.extend(values.into_iter().enumerate().map(|(i, v)| (key, sub.to_string(), i as i64, v)));
    };
    let strings = |v: &[String]| v.iter().map(|s| text(s)).collect::<Vec<_>>();
    // A plain list that is empty needs no marker, only the entries of a map do.
    for (key, values) in [("source_order", strings(&p.source_order)), ("pinned", strings(&p.pinned)), ("nsfw_sources", strings(&p.nsfw_sources)), ("mixed_sources", strings(&p.mixed_sources)), ("deleted_categories", strings(&d.deleted_categories))] {
        if !values.is_empty() {
            list(key, "", values);
        }
    }
    if !p.nsfw_categories.is_empty() {
        list("nsfw_categories", "", p.nsfw_categories.iter().map(|c| int(*c)).collect());
    }
    if !p.hidden_categories.is_empty() {
        list("hidden_categories", "", p.hidden_categories.iter().map(|c| int(*c)).collect());
    }
    if !d.deleted_category_uids.is_empty() {
        list("deleted_category_uids", "", d.deleted_category_uids.iter().map(|u| int(*u)).collect());
    }
    for (key, map) in [("languages", &d.languages), ("sites", &d.sites)] {
        for (name, values) in map {
            list(key, name, strings(values));
        }
    }
    out.fonts = p.fonts.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    out.items.sort_by(|a, b| (a.0, &a.1, a.2).cmp(&(b.0, &b.1, b.2)));
    out.fonts.sort();
    out
}

fn parse_json_pref<T: serde::de::DeserializeOwned + Default>(
    scalars: &HashMap<String, Sql>,
    key: &str,
    preserved: &mut HashMap<String, String>,
) -> T {
    match scalars.get(key) {
        None | Some(Sql::Null) => T::default(),
        Some(Sql::Text(raw)) if raw.trim().is_empty() => T::default(),
        Some(Sql::Text(raw)) => match serde_json::from_str::<T>(raw) {
            Ok(val) => val,
            Err(err) => {
                let msg = format!("Corrupt JSON setting '{key}': {err}; preserving raw value in DB.");
                tracing::error!(target: "store", "{msg}");
                crate::diag::record(1, "store", &msg);
                preserved.insert(format!("json:{key}"), raw.clone());
                T::default()
            }
        },
        Some(other) => {
            let msg = format!("Unexpected SQL type for JSON setting '{key}': {other:?}");
            tracing::error!(target: "store", "{msg}");
            crate::diag::record(1, "store", &msg);
            T::default()
        }
    }
}

/// Reads settings back over the defaults, so a key this version doesn't know about yet keeps its default.
fn apply_settings(
    d: &mut Data,
    scalars: HashMap<String, Sql>,
    items: Vec<(String, String, Sql)>,
    fonts: Vec<(String, String)>,
    preserved: &mut HashMap<String, String>,
) {
    let on = |k: &str, d: bool| match scalars.get(k) {
        Some(Sql::Integer(v)) => *v != 0,
        _ => d,
    };
    let num = |k: &str, d: i64| match scalars.get(k) {
        Some(Sql::Integer(v)) => *v,
        _ => d,
    };
    let opt = |k: &str, d: Option<u32>| match scalars.get(k) {
        Some(Sql::Integer(v)) => u32::try_from(*v).ok(),
        Some(Sql::Null) => None,
        _ => d,
    };
    let txt = |k: &str, d: &str| match scalars.get(k) {
        Some(Sql::Text(v)) => v.clone(),
        _ => d.to_string(),
    };
    let p = &mut d.prefs;
    p.host_heap_mb = opt("host_heap_mb", p.host_heap_mb);
    p.vertical_reader = on("vertical_reader", p.vertical_reader);
    p.right_to_left = on("right_to_left", p.right_to_left);
    p.double_page = on("double_page", p.double_page);
    p.shift_pages = on("shift_pages", p.shift_pages);
    p.page_gap = num("page_gap", p.page_gap as i64).max(0) as u32;
    p.sidebar_collapsed = on("sidebar_collapsed", p.sidebar_collapsed);
    p.auto_download = on("auto_download", p.auto_download);
    p.reader_fullscreen = on("reader_fullscreen", p.reader_fullscreen);
    p.chapters_oldest_first = on("chapters_oldest_first", p.chapters_oldest_first);
    p.hide_cover_hero = on("hide_cover_hero", p.hide_cover_hero);
    p.updates_off = on("updates_off", p.updates_off);
    p.migrate_skip_chapters = on("migrate_skip_chapters", p.migrate_skip_chapters);
    p.migrate_skip_categories = on("migrate_skip_categories", p.migrate_skip_categories);
    p.migrate_delete_downloads = on("migrate_delete_downloads", p.migrate_delete_downloads);
    p.last_update_check = num("last_update_check", p.last_update_check);
    p.dismissed_update = txt("dismissed_update", &p.dismissed_update);
    p.download_dir = txt("download_dir", &p.download_dir);
    p.start_on = txt("start_on", &p.start_on);
    p.download_badge = on("download_badge", p.download_badge);
    p.download_format = match scalars.get("download_format") {
        Some(Sql::Text(v)) if v == "cbz" => Format::Cbz,
        Some(Sql::Text(_)) => Format::Pages,
        _ => p.download_format,
    };
    let n = &mut p.nsfw;
    n.all = on("nsfw.all", n.all);
    n.mixed = on("nsfw.mixed", n.mixed);
    n.library = on("nsfw.library", n.library);
    n.updates = on("nsfw.updates", n.updates);
    n.history = on("nsfw.history", n.history);
    n.downloaded = on("nsfw.downloaded", n.downloaded);
    n.sources = on("nsfw.sources", n.sources);
    n.extensions = on("nsfw.extensions", n.extensions);
    p.theme = txt("theme", &p.theme);
    p.accent = txt("accent", &p.accent);
    p.adaptive_accent = on("adaptive_accent", p.adaptive_accent);
    p.library_filter = txt("library_filter", &p.library_filter);
    p.library_sort = txt("library_sort", &p.library_sort);
    p.library_reversed = on("library_reversed", p.library_reversed);
    p.library_display = txt("library_display", &p.library_display);
    p.library_card_size = txt("library_card_size", &p.library_card_size);
    p.category_tabs = on("category_tabs", p.category_tabs);
    p.default_category = match scalars.get("default_category") {
        Some(Sql::Integer(v)) => Some(*v),
        Some(Sql::Null) => None,
        _ => p.default_category,
    };
    p.show_source_badge = on("show_source_badge", p.show_source_badge);
    p.history_list = on("history_list", p.history_list);
    p.reader_bg = txt("reader_bg", &p.reader_bg);
    p.reader_scale = txt("reader_scale", &p.reader_scale);
    p.reader_column_w = num("reader_column_w", p.reader_column_w as i64).max(0) as u32;
    p.reader_hud = on("reader_hud", p.reader_hud);
    p.reader_brightness = num("reader_brightness", p.reader_brightness as i64).max(0) as u32;
    p.reader_tint = txt("reader_tint", &p.reader_tint);
    p.reader_tap_zones = txt("reader_tap_zones", &p.reader_tap_zones);
    p.auto_scroll_speed = num("auto_scroll_speed", p.auto_scroll_speed as i64).max(0) as u32;
    p.updates_view = txt("updates_view", &p.updates_view);
    p.hide_unread_badge = on("hide_unread_badge", p.hide_unread_badge);
    p.show_lang_badge = on("show_lang_badge", p.show_lang_badge);
    p.show_status_badge = on("show_status_badge", p.show_status_badge);
    p.reader_crop_borders = on("reader_crop_borders", p.reader_crop_borders);
    p.reader_split_wide = on("reader_split_wide", p.reader_split_wide);
    p.reader_keep_zoom = on("reader_keep_zoom", p.reader_keep_zoom);
    p.reader_zoom_start = txt("reader_zoom_start", &p.reader_zoom_start);
    p.reader_preload = num("reader_preload", p.reader_preload as i64).max(0) as u32;
    p.reader_mark_read_pct = num("reader_mark_read_pct", p.reader_mark_read_pct as i64).max(0) as u32;
    p.reader_side_padding = num("reader_side_padding", p.reader_side_padding as i64).max(0) as u32;
    p.reader_disable_vertical_zoom = on("reader_disable_vertical_zoom", p.reader_disable_vertical_zoom);
    p.reader_warm_strength = num("reader_warm_strength", p.reader_warm_strength as i64).max(0) as u32;
    p.reader_skip_read = on("reader_skip_read", p.reader_skip_read);
    p.reader_skip_duplicates = on("reader_skip_duplicates", p.reader_skip_duplicates);
    p.skip_fetch_metadata = on("skip_fetch_metadata", p.skip_fetch_metadata);
    p.skip_fetch_chapters = on("skip_fetch_chapters", p.skip_fetch_chapters);
    p.smart_updates = on("smart_updates", p.smart_updates);
    p.aggressive_pages = on("aggressive_pages", p.aggressive_pages);
    p.split_tall = on("split_tall", p.split_tall);
    p.auto_webtoon = on("auto_webtoon", p.auto_webtoon);
    p.chapter_numbers = on("chapter_numbers", p.chapter_numbers);
    p.show_excluded_updates = on("show_excluded_updates", p.show_excluded_updates);
    p.download_ahead = num("download_ahead", p.download_ahead as i64).clamp(0, 5) as u32;
    p.chapter_filter = txt("chapter_filter", &p.chapter_filter);
    p.library_options = parse_json_pref(&scalars, "library_options", preserved);
    p.mark_duplicates_read = on("mark_duplicates_read", p.mark_duplicates_read);
    p.hide_library_feed = on("hide_library_feed", p.hide_library_feed);
    p.hide_library_browse = on("hide_library_browse", p.hide_library_browse);
    p.reader_skip_filtered = on("reader_skip_filtered", p.reader_skip_filtered);
    p.auto_delete_read = on("auto_delete_read", p.auto_delete_read);
    p.auto_delete_keep_bookmarked = on("auto_delete_keep_bookmarked", p.auto_delete_keep_bookmarked);
    p.download_concurrency = num("download_concurrency", p.download_concurrency as i64).max(0) as u32;
    p.auto_backup_hours = num("auto_backup_hours", p.auto_backup_hours as i64).max(0) as u32;
    p.auto_backup_count = num("auto_backup_count", p.auto_backup_count as i64).max(0) as u32;
    p.auto_backup_dir = txt("auto_backup_dir", &p.auto_backup_dir);
    p.last_auto_backup = num("last_auto_backup", p.last_auto_backup);
    p.auto_update_hours = num("auto_update_hours", p.auto_update_hours as i64).max(0) as u32;
    p.last_library_update = num("last_library_update", p.last_library_update);
    p.update_skip_completed = on("update_skip_completed", p.update_skip_completed);
    p.update_skip_with_unread = on("update_skip_with_unread", p.update_skip_with_unread);
    p.update_skip_not_started = on("update_skip_not_started", p.update_skip_not_started);
    p.local_dir = txt("local_dir", &p.local_dir);
    p.scanlator_display = txt("scanlator_display", &p.scanlator_display);
    p.auto_link_tracker = on("auto_link_tracker", p.auto_link_tracker);
    p.privacy_pin_hash = txt("privacy_pin_hash", &p.privacy_pin_hash);
    p.custom_themes_json = txt("custom_themes_json", &p.custom_themes_json);
    p.pure_black = on("pure_black", p.pure_black);
    p.relative_timestamps = on("relative_timestamps", p.relative_timestamps);
    p.date_format = txt("date_format", &p.date_format);
    p.custom_user_agent = txt("custom_user_agent", &p.custom_user_agent);
    p.auto_delete_on_manual_mark = on("auto_delete_on_manual_mark", p.auto_delete_on_manual_mark);
    p.auto_delete_excluded_cats = parse_json_pref(&scalars, "auto_delete_excluded_cats", preserved);
    p.reader_hidden_buttons = parse_json_pref(&scalars, "reader_hidden_buttons", preserved);
    p.preserve_position_on_read = on("preserve_position_on_read", p.preserve_position_on_read);
    p.track_on_mark_read = on("track_on_mark_read", p.track_on_mark_read);
    p.track_two_way_sync = on("track_two_way_sync", p.track_two_way_sync);
    p.discord_rpc = on("discord_rpc", p.discord_rpc);
    p.discord_client_id = txt("discord_client_id", &p.discord_client_id);
    p.tag_sort_tags = txt("tag_sort_tags", &p.tag_sort_tags);
    p.show_empty_categories = on("show_empty_categories", p.show_empty_categories);
    p.reader_smart_scale = on("reader_smart_scale", p.reader_smart_scale);
    p.reader_invert_double = on("reader_invert_double", p.reader_invert_double);
    p.reader_center_margin = num("reader_center_margin", p.reader_center_margin as i64).clamp(0, 48) as u32;
    p.reader_show_tap_zones = on("reader_show_tap_zones", p.reader_show_tap_zones);
    p.time_format = txt("time_format", &p.time_format);
    p.hide_updates_nav = on("hide_updates_nav", p.hide_updates_nav);
    p.hide_history_nav = on("hide_history_nav", p.hide_history_nav);
    p.hide_feed_nav = on("hide_feed_nav", p.hide_feed_nav);
    p.allow_unredacted_logs = on("allow_unredacted_logs", p.allow_unredacted_logs);
    p.trusted_extensions = parse_json_pref(&scalars, "trusted_extensions", preserved);
    p.webdav_url = txt("webdav_url", &p.webdav_url);
    p.webdav_user = txt("webdav_user", &p.webdav_user);
    let mut dec = |field: &str, current: &str| {
        let raw = txt(field, current);
        match crate::security::unprotect_secret_checked(&raw) {
            Ok(plain) => plain,
            Err(err) => {
                crate::diag::record(1, "security", &format!("Could not decrypt {field}: {err}; preserving encrypted value in DB."));
                preserved.insert(field.to_string(), raw);
                String::new()
            }
        }
    };
    p.webdav_pass = dec("webdav_pass", &p.webdav_pass);
    p.reader_page_layout = txt("reader_page_layout", &p.reader_page_layout);
    p.reader_rotate_wide = on("reader_rotate_wide", p.reader_rotate_wide);
    p.reader_disable_zoom_in = on("reader_disable_zoom_in", p.reader_disable_zoom_in);
    p.reader_disable_zoom_out = on("reader_disable_zoom_out", p.reader_disable_zoom_out);
    p.reader_tap_invert = on("reader_tap_invert", p.reader_tap_invert);
    p.reader_tap_smaller = on("reader_tap_smaller", p.reader_tap_smaller);
    p.reader_vertical_tap_zones = txt("reader_vertical_tap_zones", &p.reader_vertical_tap_zones);
    p.reader_always_transition = on("reader_always_transition", p.reader_always_transition);
    p.reader_force_horizontal_seekbar = on("reader_force_horizontal_seekbar", p.reader_force_horizontal_seekbar);
    p.download_page_concurrency = num("download_page_concurrency", p.download_page_concurrency as i64).clamp(0, 3) as u32;
    p.download_skip_queue_retry = on("download_skip_queue_retry", p.download_skip_queue_retry);
    p.download_group_by_source = on("download_group_by_source", p.download_group_by_source);
    p.auto_delete_on_remove = on("auto_delete_on_remove", p.auto_delete_on_remove);
    p.history_panorama = on("history_panorama", p.history_panorama);
    p.app_lock_enabled = on("app_lock_enabled", p.app_lock_enabled);
    p.app_lock_idle_mins = num("app_lock_idle_mins", p.app_lock_idle_mins as i64).clamp(0, 240) as u32;
    p.app_lock_hello = on("app_lock_hello", p.app_lock_hello);
    p.cbz_password = dec("cbz_password", &p.cbz_password);
    p.gdrive_token = dec("gdrive_token", &p.gdrive_token);
    p.webdav_auto_sync = on("webdav_auto_sync", p.webdav_auto_sync);
    p.webdav_last_sync = num("webdav_last_sync", p.webdav_last_sync);
    p.self_hosted_kind = txt("self_hosted_kind", &p.self_hosted_kind);
    p.self_hosted_url = txt("self_hosted_url", &p.self_hosted_url);
    p.self_hosted_user = txt("self_hosted_user", &p.self_hosted_user);
    p.self_hosted_key = dec("self_hosted_key", &p.self_hosted_key);
    p.doh_provider = txt("doh_provider", &p.doh_provider);
    p.doh_url = txt("doh_url", &p.doh_url);
    p.proxy_url = dec("proxy_url", &p.proxy_url);
    p.use_native_certs = on("use_native_certs", p.use_native_certs);
    p.allow_insecure_http = on("allow_insecure_http", p.allow_insecure_http);
    p.data_saver = on("data_saver", p.data_saver);
    p.data_saver_quality = num("data_saver_quality", p.data_saver_quality as i64).clamp(0, 95) as u32;
    p.data_saver_proxy = txt("data_saver_proxy", &p.data_saver_proxy);
    p.log_level = txt("log_level", &p.log_level);
    p.mangadex_refresh_token = dec("mangadex_refresh_token", &p.mangadex_refresh_token);
    p.ocr_lang = txt("ocr_lang", &p.ocr_lang);
    p.app_icon_mode = txt("app_icon_mode", &p.app_icon_mode);
    p.app_icon_shape = txt("app_icon_shape", &p.app_icon_shape);
    p.app_icon_glyph = txt("app_icon_glyph", &p.app_icon_glyph);
    p.app_icon_fixed_accent = on("app_icon_fixed_accent", p.app_icon_fixed_accent);
    d.zoom = match scalars.get("zoom") {
        Some(Sql::Real(z)) => Some(*z as f32),
        Some(Sql::Null) => None,
        _ => d.zoom,
    };
    d.solver_url = txt("solver_url", &d.solver_url);
    d.page_cache_mb = opt("page_cache_mb", d.page_cache_mb);
    d.categories_changed = on("categories_changed", d.categories_changed);
    d.sync.host = txt("sync.host", &d.sync.host);
    d.sync.key = dec("sync.key", &d.sync.key);
    d.sync.device_id = txt("sync.device_id", &d.sync.device_id);
    d.sync.cursor = num("sync.cursor", d.sync.cursor);
    d.sync.v1_etag = txt("sync.v1_etag", &d.sync.v1_etag);
    d.prefs.fonts = fonts.into_iter().collect();
    for (key, sub, value) in items {
        let word = || if let Sql::Text(t) = &value { Some(t.clone()) } else { None };
        match key.as_str() {
            "source_order" => d.prefs.source_order.extend(word()),
            "pinned" => d.prefs.pinned.extend(word()),
            "nsfw_sources" => d.prefs.nsfw_sources.extend(word()),
            "mixed_sources" => d.prefs.mixed_sources.extend(word()),
            "deleted_categories" => d.deleted_categories.extend(word()),
            "nsfw_categories" => {
                if let Sql::Integer(c) = value {
                    d.prefs.nsfw_categories.push(c);
                }
            }
            "hidden_categories" => {
                if let Sql::Integer(c) = value {
                    d.prefs.hidden_categories.push(c);
                }
            }
            "deleted_category_uids" => {
                if let Sql::Integer(u) = value {
                    d.deleted_category_uids.push(u);
                }
            }
            "languages" | "sites" => {
                let map = if key == "languages" { &mut d.languages } else { &mut d.sites };
                let entry = map.entry(sub).or_default();
                entry.extend(word());
            }
            _ => {}
        }
    }
}

struct Part<'a> {
    marks: &'a mut BTreeMap<String, bool>,
    bookmarks: &'a mut BTreeSet<String>,
    categories: &'a mut Vec<i64>,
    tracks: &'a mut Vec<Track>,
}

fn part(s: &mut Series, kind: i64) -> Option<Part<'_>> {
    match kind {
        0 => Some(Part { marks: &mut s.marks, bookmarks: &mut s.bookmarks, categories: &mut s.categories, tracks: &mut s.tracks }),
        1 | 2 => {
            let m = if kind == 1 { s.sync.as_mut() } else { s.sync1.as_mut() }?;
            Some(Part { marks: &mut m.sent.marks, bookmarks: &mut m.sent.bookmarks, categories: &mut m.sent.categories, tracks: &mut m.sent.tracks })
        }
        _ => None,
    }
}

fn hash_value(h: &mut DefaultHasher, v: &Value) {
    match v {
        Value::Null => 0u8.hash(h),
        Value::Bool(b) => {
            1u8.hash(h);
            b.hash(h);
        }
        Value::Number(n) => {
            2u8.hash(h);
            if let Some(i) = n.as_i64() {
                0u8.hash(h);
                i.hash(h);
            } else if let Some(u) = n.as_u64() {
                1u8.hash(h);
                u.hash(h);
            } else if let Some(f) = n.as_f64() {
                2u8.hash(h);
                f.to_bits().hash(h);
            }
        }
        Value::String(s) => {
            3u8.hash(h);
            s.hash(h);
        }
        Value::Array(arr) => {
            4u8.hash(h);
            arr.len().hash(h);
            for item in arr {
                hash_value(h, item);
            }
        }
        Value::Object(map) => {
            5u8.hash(h);
            map.len().hash(h);
            for (k, item) in map {
                k.hash(h);
                hash_value(h, item);
            }
        }
    }
}

fn hash_tracks(tracks: &[Track]) -> u64 {
    let mut h = DefaultHasher::new();
    tracks.len().hash(&mut h);
    for t in tracks {
        t.tracker.hash(&mut h);
        t.library_id.hash(&mut h);
        t.media_id.hash(&mut h);
        t.url.hash(&mut h);
        t.title.hash(&mut h);
        t.last_read.to_bits().hash(&mut h);
        t.total.hash(&mut h);
        t.score.to_bits().hash(&mut h);
        t.status.hash(&mut h);
        t.started.hash(&mut h);
        t.finished.hash(&mut h);
        t.private.hash(&mut h);
    }
    h.finish()
}

fn hash_snapshot(meta: &Option<Meta>) -> u64 {
    let mut h = DefaultHasher::new();
    match meta {
        None => 0u8.hash(&mut h),
        Some(m) => {
            let x = &m.sent;
            1u8.hash(&mut h);
            x.in_library.hash(&mut h);
            x.progress.hash(&mut h);
            x.marks.hash(&mut h);
            x.bookmarks.hash(&mut h);
            x.categories.hash(&mut h);
            x.category_orders.hash(&mut h);
            hash_tracks(&x.tracks).hash(&mut h);
        }
    }
    h.finish()
}

fn hash_reader(r: &Option<ReaderPrefs>) -> u64 {
    let mut h = DefaultHasher::new();
    match r.as_ref().filter(|p| !p.is_empty()) {
        None => 0u8.hash(&mut h),
        Some(p) => {
            1u8.hash(&mut h);
            p.mode.hash(&mut h);
            p.double_page.hash(&mut h);
            p.shift_pages.hash(&mut h);
            p.page_gap.hash(&mut h);
            p.bg.hash(&mut h);
            p.scale.hash(&mut h);
            p.column_w.hash(&mut h);
            p.crop_borders.hash(&mut h);
            p.split_wide.hash(&mut h);
            p.side_padding.hash(&mut h);
            p.warm_strength.hash(&mut h);
            p.page_layout.hash(&mut h);
            p.rotate_wide.hash(&mut h);
        }
    }
    h.finish()
}

fn hash_of<T: Hash>(v: &T) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn hash_chapter_progress(map: &BTreeMap<String, ChapterProgress>) -> u64 {
    let mut h = DefaultHasher::new();
    map.len().hash(&mut h);
    for (k, p) in map {
        k.hash(&mut h);
        p.page.hash(&mut h);
        p.pages.hash(&mut h);
    }
    h.finish()
}

/// Computes independent hashes for core columns, each live child table, and each sync snapshot.
fn series_hashes(s: &Series) -> SeriesHashes {
    let mut core = DefaultHasher::new();
    s.source.hash(&mut core);
    s.source_name.hash(&mut core);
    hash_value(&mut core, &s.manga);
    s.in_library.hash(&mut core);
    s.added_at.hash(&mut core);
    s.scanlators_chosen.hash(&mut core);
    s.independent_chapters.hash(&mut core);
    s.history_cleared_at.hash(&mut core);
    match &s.progress {
        None => 0u8.hash(&mut core),
        Some(p) => {
            1u8.hash(&mut core);
            p.chapter_url.hash(&mut core);
            p.chapter_name.hash(&mut core);
            p.page.hash(&mut core);
            p.pages.hash(&mut core);
            p.at.hash(&mut core);
        }
    }
    SeriesHashes {
        core: core.finish(),
        hidden: hash_of(&s.hidden_scanlators),
        chapter_progress: hash_chapter_progress(&s.chapter_progress),
        reader: hash_reader(&s.reader),
        live_marks: hash_of(&s.marks),
        live_bookmarks: hash_of(&s.bookmarks),
        live_categories: hash_of(&s.categories),
        live_tracks: hash_tracks(&s.tracks),
        sync: hash_snapshot(&s.sync),
        sync1: hash_snapshot(&s.sync1),
    }
}

fn sync_marks(tx: &Transaction, series_id: i64, kind: i64, marks: &BTreeMap<String, bool>, is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashMap<String, bool> = tx
            .prepare_cached("SELECT chapter, read FROM marks WHERE series_id = ?1 AND kind = ?2")?
            .query_map(params![series_id, kind], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut del = tx.prepare_cached("DELETE FROM marks WHERE series_id = ?1 AND kind = ?2 AND chapter = ?3")?;
        for ch in existing.keys() {
            if !marks.contains_key(ch) {
                del.execute(params![series_id, kind, ch])?;
            }
        }
        let mut up = tx.prepare_cached(
            "INSERT INTO marks(series_id, kind, chapter, read) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(series_id, kind, chapter) DO UPDATE SET read = excluded.read",
        )?;
        for (ch, &read) in marks {
            if existing.get(ch) != Some(&read) {
                up.execute(params![series_id, kind, ch, read])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached("INSERT INTO marks(series_id, kind, chapter, read) VALUES(?1, ?2, ?3, ?4)")?;
    for (ch, &read) in marks {
        ins.execute(params![series_id, kind, ch, read])?;
    }
    Ok(())
}

fn sync_bookmarks(tx: &Transaction, series_id: i64, kind: i64, bookmarks: &BTreeSet<String>, is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashSet<String> = tx
            .prepare_cached("SELECT chapter FROM bookmarks WHERE series_id = ?1 AND kind = ?2")?
            .query_map(params![series_id, kind], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let mut del = tx.prepare_cached("DELETE FROM bookmarks WHERE series_id = ?1 AND kind = ?2 AND chapter = ?3")?;
        for ch in &existing {
            if !bookmarks.contains(ch) {
                del.execute(params![series_id, kind, ch])?;
            }
        }
        let mut ins = tx.prepare_cached("INSERT OR IGNORE INTO bookmarks(series_id, kind, chapter) VALUES(?1, ?2, ?3)")?;
        for ch in bookmarks {
            if !existing.contains(ch) {
                ins.execute(params![series_id, kind, ch])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached("INSERT INTO bookmarks(series_id, kind, chapter) VALUES(?1, ?2, ?3)")?;
    for ch in bookmarks {
        ins.execute(params![series_id, kind, ch])?;
    }
    Ok(())
}

fn sync_chapter_progress(tx: &Transaction, series_id: i64, map: &BTreeMap<String, ChapterProgress>, is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashMap<String, (i64, i64)> = tx
            .prepare_cached("SELECT chapter, page, pages FROM chapter_progress WHERE series_id = ?1")?
            .query_map([series_id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<Result<_, _>>()?;
        let mut del = tx.prepare_cached("DELETE FROM chapter_progress WHERE series_id = ?1 AND chapter = ?2")?;
        for ch in existing.keys() {
            if !map.contains_key(ch) {
                del.execute(params![series_id, ch])?;
            }
        }
        let mut up = tx.prepare_cached(
            "INSERT INTO chapter_progress(series_id, chapter, page, pages) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(series_id, chapter) DO UPDATE SET page = excluded.page, pages = excluded.pages",
        )?;
        for (ch, p) in map {
            let pair = (p.page as i64, p.pages as i64);
            if existing.get(ch) != Some(&pair) {
                up.execute(params![series_id, ch, pair.0, pair.1])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached("INSERT INTO chapter_progress(series_id, chapter, page, pages) VALUES(?1, ?2, ?3, ?4)")?;
    for (ch, p) in map {
        ins.execute(params![series_id, ch, p.page as i64, p.pages as i64])?;
    }
    Ok(())
}

fn sync_hidden_scanlators(tx: &Transaction, series_id: i64, list: &[String], is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashMap<i64, String> = tx
            .prepare_cached("SELECT pos, name FROM hidden_scanlators WHERE series_id = ?1")?
            .query_map([series_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        tx.prepare_cached("DELETE FROM hidden_scanlators WHERE series_id = ?1 AND pos >= ?2")?
            .execute(params![series_id, list.len() as i64])?;
        let mut up = tx.prepare_cached(
            "INSERT INTO hidden_scanlators(series_id, pos, name) VALUES(?1, ?2, ?3)
             ON CONFLICT(series_id, pos) DO UPDATE SET name = excluded.name",
        )?;
        for (i, name) in list.iter().enumerate() {
            let pos = i as i64;
            if existing.get(&pos).map(String::as_str) != Some(name.as_str()) {
                up.execute(params![series_id, pos, name])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached("INSERT INTO hidden_scanlators(series_id, pos, name) VALUES(?1, ?2, ?3)")?;
    for (i, name) in list.iter().enumerate() {
        ins.execute(params![series_id, i as i64, name])?;
    }
    Ok(())
}

fn sync_i64_pos_table(tx: &Transaction, table: &str, col: &str, series_id: i64, kind: i64, vals: &[i64], is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashMap<i64, i64> = tx
            .prepare_cached(&format!("SELECT pos, {col} FROM {table} WHERE series_id = ?1 AND kind = ?2"))?
            .query_map(params![series_id, kind], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        tx.prepare_cached(&format!("DELETE FROM {table} WHERE series_id = ?1 AND kind = ?2 AND pos >= ?3"))?
            .execute(params![series_id, kind, vals.len() as i64])?;
        let mut up = tx.prepare_cached(&format!(
            "INSERT INTO {table}(series_id, kind, pos, {col}) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(series_id, kind, pos) DO UPDATE SET {col} = excluded.{col}"
        ))?;
        for (i, &v) in vals.iter().enumerate() {
            let pos = i as i64;
            if existing.get(&pos) != Some(&v) {
                up.execute(params![series_id, kind, pos, v])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached(&format!("INSERT INTO {table}(series_id, kind, pos, {col}) VALUES(?1, ?2, ?3, ?4)"))?;
    for (i, &v) in vals.iter().enumerate() {
        ins.execute(params![series_id, kind, i as i64, v])?;
    }
    Ok(())
}

fn track_eq(a: &Track, b: &Track) -> bool {
    a.tracker == b.tracker
        && a.library_id == b.library_id
        && a.media_id == b.media_id
        && a.url == b.url
        && a.title == b.title
        && a.last_read.to_bits() == b.last_read.to_bits()
        && a.total == b.total
        && a.score.to_bits() == b.score.to_bits()
        && a.status == b.status
        && a.started == b.started
        && a.finished == b.finished
        && a.private == b.private
}

fn sync_tracks(tx: &Transaction, series_id: i64, kind: i64, tracks: &[Track], is_new: bool) -> Res<()> {
    if !is_new {
        let existing: HashMap<i64, Track> = tx
            .prepare_cached(
                "SELECT pos, tracker, library_id, media_id, url, title, last_read, total, score, status, started, finished, private
                 FROM tracks WHERE series_id = ?1 AND kind = ?2",
            )?
            .query_map(params![series_id, kind], |r| {
                Ok((
                    r.get(0)?,
                    Track {
                        tracker: r.get(1)?,
                        library_id: r.get(2)?,
                        media_id: r.get(3)?,
                        url: r.get(4)?,
                        title: r.get(5)?,
                        last_read: r.get::<_, f64>(6)? as f32,
                        total: r.get(7)?,
                        score: r.get::<_, f64>(8)? as f32,
                        status: r.get(9)?,
                        started: r.get(10)?,
                        finished: r.get(11)?,
                        private: r.get(12)?,
                    },
                ))
            })?
            .collect::<Result<_, _>>()?;
        tx.prepare_cached("DELETE FROM tracks WHERE series_id = ?1 AND kind = ?2 AND pos >= ?3")?
            .execute(params![series_id, kind, tracks.len() as i64])?;
        let mut up = tx.prepare_cached(
            "INSERT INTO tracks(series_id, kind, pos, tracker, library_id, media_id, url, title, last_read, total, score, status, started, finished, private)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(series_id, kind, pos) DO UPDATE SET
                tracker = excluded.tracker, library_id = excluded.library_id, media_id = excluded.media_id, url = excluded.url, title = excluded.title,
                last_read = excluded.last_read, total = excluded.total, score = excluded.score, status = excluded.status,
                started = excluded.started, finished = excluded.finished, private = excluded.private",
        )?;
        for (i, t) in tracks.iter().enumerate() {
            let pos = i as i64;
            if existing.get(&pos).is_none_or(|old| !track_eq(old, t)) {
                up.execute(params![series_id, kind, pos, t.tracker, t.library_id, t.media_id, t.url, t.title, t.last_read as f64, t.total, t.score as f64, t.status, t.started, t.finished, t.private])?;
            }
        }
        return Ok(());
    }
    let mut ins = tx.prepare_cached(
        "INSERT INTO tracks(series_id, kind, pos, tracker, library_id, media_id, url, title, last_read, total, score, status, started, finished, private)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?;
    for (i, t) in tracks.iter().enumerate() {
        ins.execute(params![series_id, kind, i as i64, t.tracker, t.library_id, t.media_id, t.url, t.title, t.last_read as f64, t.total, t.score as f64, t.status, t.started, t.finished, t.private])?;
    }
    Ok(())
}

fn sync_reader_prefs(tx: &Transaction, series_id: i64, reader: &Option<ReaderPrefs>, is_new: bool) -> Res<()> {
    match reader.as_ref().filter(|r| !r.is_empty()) {
        None => {
            if !is_new {
                tx.prepare_cached("DELETE FROM reader_prefs WHERE series_id = ?1")?.execute([series_id])?;
            }
        }
        Some(r) => {
            tx.prepare_cached(
                "INSERT INTO reader_prefs(
                    series_id, mode, double_page, shift_pages, page_gap, bg, scale, column_w,
                    crop_borders, split_wide, side_padding, warm_strength, page_layout, rotate_wide
                 ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(series_id) DO UPDATE SET
                    mode = excluded.mode, double_page = excluded.double_page, shift_pages = excluded.shift_pages, page_gap = excluded.page_gap,
                    bg = excluded.bg, scale = excluded.scale, column_w = excluded.column_w, crop_borders = excluded.crop_borders,
                    split_wide = excluded.split_wide, side_padding = excluded.side_padding, warm_strength = excluded.warm_strength,
                    page_layout = excluded.page_layout, rotate_wide = excluded.rotate_wide",
            )?
            .execute(params![
                series_id,
                r.mode,
                r.double_page.map(i64::from),
                r.shift_pages.map(i64::from),
                r.page_gap.map(i64::from),
                r.bg,
                r.scale,
                r.column_w.map(i64::from),
                r.crop_borders.map(i64::from),
                r.split_wide.map(i64::from),
                r.side_padding.map(i64::from),
                r.warm_strength.map(i64::from),
                r.page_layout,
                r.rotate_wide.map(i64::from),
            ])?;
        }
    }
    Ok(())
}

fn sync_sent(tx: &Transaction, series_id: i64, kind: i64, meta: Option<&Meta>, is_new: bool) -> Res<()> {
    let Some(meta) = meta else {
        if !is_new {
            for table in ["sent", "marks", "bookmarks", "sent_categories", "sent_category_orders", "tracks"] {
                tx.prepare_cached(&format!("DELETE FROM {table} WHERE series_id = ?1 AND kind = ?2"))?
                    .execute(params![series_id, kind])?;
            }
        }
        return Ok(());
    };
    let x = &meta.sent;
    let p = x.progress.as_ref();
    tx.prepare_cached(
        "INSERT INTO sent(series_id, kind, in_library, read_url, read_page, read_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(series_id, kind) DO UPDATE SET
            in_library = excluded.in_library, read_url = excluded.read_url, read_page = excluded.read_page, read_at = excluded.read_at
         WHERE in_library != excluded.in_library OR read_url IS NOT excluded.read_url
            OR read_page IS NOT excluded.read_page OR read_at IS NOT excluded.read_at",
    )?
    .execute(params![series_id, kind, x.in_library, p.map(|p| p.0.as_str()), p.map(|p| p.1 as i64), p.map(|p| p.2)])?;
    sync_marks(tx, series_id, kind, &x.marks, is_new)?;
    sync_bookmarks(tx, series_id, kind, &x.bookmarks, is_new)?;
    sync_i64_pos_table(tx, "sent_categories", "category", series_id, kind, &x.categories, is_new)?;
    sync_i64_pos_table(tx, "sent_category_orders", "category_order", series_id, kind, &x.category_orders, is_new)?;
    sync_tracks(tx, series_id, kind, &x.tracks, is_new)?;
    Ok(())
}

/// Inserts a new series or updates only the changed core columns and child tables via delta upserts.
fn write_series_delta(
    tx: &Transaction,
    key: &str,
    pos: usize,
    s: &Series,
    new_h: &SeriesHashes,
    old: Option<&Saved>,
) -> Res<(i64, bool)> {
    let is_new = old.is_none();
    let old_h = old.map(|o| &o.hashes);
    let core_changed = old_h.is_none_or(|h| h.core != new_h.core);
    let counts_dirty = s.chapters_loaded
        && old_h.is_none_or(|h| h.core != new_h.core || h.hidden != new_h.hidden || h.live_marks != new_h.live_marks);
    let mut changed = false;

    let series_id = if core_changed {
        changed = true;
        let read = s.progress.as_ref();
        let (ch_count, unread_count) = if s.chapters_loaded {
            (s.chapters.len() as i64, s.stats().unread as i64)
        } else {
            (s.chapter_count as i64, s.unread_count as i64)
        };
        tx.prepare_cached(
            "INSERT INTO series(
                key, pos, source, source_name, manga, in_library, added_at, scanlators_chosen, independent_chapters, history_cleared_at,
                read_url, read_name, read_page, read_pages, read_at, chapter_count, unread_count
             )
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(key) DO UPDATE SET
                pos = excluded.pos, source = excluded.source, source_name = excluded.source_name, manga = excluded.manga, in_library = excluded.in_library,
                added_at = excluded.added_at, scanlators_chosen = excluded.scanlators_chosen, independent_chapters = excluded.independent_chapters, history_cleared_at = excluded.history_cleared_at,
                read_url = excluded.read_url, read_name = excluded.read_name, read_page = excluded.read_page, read_pages = excluded.read_pages, read_at = excluded.read_at,
                chapter_count = CASE WHEN ?18 THEN excluded.chapter_count ELSE series.chapter_count END,
                unread_count = CASE WHEN ?18 THEN excluded.unread_count ELSE series.unread_count END
             RETURNING id",
        )?
        .query_row(params![
            key,
            pos as i64,
            s.source,
            s.source_name,
            s.manga.to_string(),
            s.in_library,
            s.added_at,
            s.scanlators_chosen,
            s.independent_chapters,
            s.history_cleared_at,
            read.map(|p| p.chapter_url.as_str()),
            read.map(|p| p.chapter_name.as_str()),
            read.map(|p| p.page as i64),
            read.map(|p| p.pages as i64),
            read.map(|p| p.at),
            ch_count,
            unread_count,
            s.chapters_loaded,
        ], |r| r.get(0))?
    } else {
        let o = old.unwrap();
        if o.pos != pos {
            tx.prepare_cached("UPDATE series SET pos = ?2 WHERE id = ?1")?.execute(params![o.id, pos as i64])?;
            changed = true;
        }
        if counts_dirty {
            tx.prepare_cached(
                "UPDATE series SET chapter_count = ?2, unread_count = ?3
                 WHERE id = ?1 AND (chapter_count != ?2 OR unread_count != ?3)",
            )?
            .execute(params![o.id, s.chapters.len() as i64, s.stats().unread as i64])?;
        }
        o.id
    };

    if old_h.is_none_or(|h| h.hidden != new_h.hidden)
        && (!is_new || !s.hidden_scanlators.is_empty())
    {
        sync_hidden_scanlators(tx, series_id, &s.hidden_scanlators, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.chapter_progress != new_h.chapter_progress)
        && (!is_new || !s.chapter_progress.is_empty())
    {
        sync_chapter_progress(tx, series_id, &s.chapter_progress, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.reader != new_h.reader)
        && (!is_new || s.reader.as_ref().is_some_and(|r| !r.is_empty()))
    {
        sync_reader_prefs(tx, series_id, &s.reader, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.live_marks != new_h.live_marks)
        && (!is_new || !s.marks.is_empty())
    {
        sync_marks(tx, series_id, 0, &s.marks, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.live_bookmarks != new_h.live_bookmarks)
        && (!is_new || !s.bookmarks.is_empty())
    {
        sync_bookmarks(tx, series_id, 0, &s.bookmarks, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.live_categories != new_h.live_categories)
        && (!is_new || !s.categories.is_empty())
    {
        sync_i64_pos_table(tx, "series_categories", "category", series_id, 0, &s.categories, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.live_tracks != new_h.live_tracks)
        && (!is_new || !s.tracks.is_empty())
    {
        sync_tracks(tx, series_id, 0, &s.tracks, is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.sync != new_h.sync)
        && (!is_new || s.sync.is_some())
    {
        sync_sent(tx, series_id, 1, s.sync.as_ref(), is_new)?;
        changed |= !is_new;
    }
    if old_h.is_none_or(|h| h.sync1 != new_h.sync1)
        && (!is_new || s.sync1.is_some())
    {
        sync_sent(tx, series_id, 2, s.sync1.as_ref(), is_new)?;
        changed |= !is_new;
    }
    Ok((series_id, changed))
}

/// Replaces the rows of the small tables, which are cheap enough to rewrite whole when any of them changes.
fn write_group(tx: &Transaction, group: &str, d: &Data, preserved: &HashMap<String, String>) -> Res<()> {
    match group {
        "settings" => {
            let s = settings_protected(d, preserved);
            for t in ["settings", "setting_items", "fonts"] {
                tx.execute(&format!("DELETE FROM {t}"), [])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO settings(key, value) VALUES(?1, ?2)")?;
            for (k, v) in &s.scalars {
                put.execute(params![k, v])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO setting_items(key, sub, pos, value) VALUES(?1, ?2, ?3, ?4)")?;
            for (k, sub, pos, v) in &s.items {
                put.execute(params![k, sub, pos, v])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO fonts(key, value) VALUES(?1, ?2)")?;
            for (k, v) in &s.fonts {
                put.execute(params![k, v])?;
            }
        }
        "repos" => {
            tx.execute("DELETE FROM repos", [])?;
            let mut put = tx.prepare_cached("INSERT INTO repos(pos, url, name, key) VALUES(?1, ?2, ?3, ?4)")?;
            for (i, r) in d.repos.iter().enumerate() {
                put.execute(params![i as i64, r.url, r.name, r.key])?;
            }
        }
        "categories" => {
            // Upsert instead of DELETE-all so ON DELETE CASCADE never wipes surviving series_categories rows.
            let keep: HashSet<i64> = d.categories.iter().map(|c| c.id).collect();
            let existing: Vec<i64> = tx
                .prepare("SELECT id FROM categories")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut del = tx.prepare_cached("DELETE FROM categories WHERE id = ?1")?;
            for id in &existing {
                if !keep.contains(id) {
                    del.execute(params![id])?;
                }
            }
            let min_ord: i64 = tx.query_row("SELECT COALESCE(MIN(MIN(pos, sort)), 0) FROM categories", [], |r| r.get(0))?;
            let park_base = min_ord.min(0) - 1;
            let mut park = tx.prepare_cached("UPDATE categories SET pos = ?2, sort = ?2, name = ?3, uid = 0 WHERE id = ?1")?;
            for (idx, id) in existing.iter().filter(|id| keep.contains(id)).enumerate() {
                let slot = park_base - idx as i64;
                park.execute(params![id, slot, format!("\u{1}tmp\u{1}{id}")])?;
            }
            let mut put = tx.prepare_cached(
                "INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET pos = excluded.pos, name = excluded.name, sort = excluded.sort, flags = excluded.flags, uid = excluded.uid, version = excluded.version, modified = excluded.modified",
            )?;
            for (i, c) in d.categories.iter().enumerate() {
                put.execute(params![c.id, i as i64, c.name, c.order, c.flags, c.uid, c.version, c.modified])?;
            }
        }
        _ => {
            tx.execute("DELETE FROM trackers", [])?;
            let mut put = tx.prepare_cached("INSERT INTO trackers(tracker, access, refresh, expires, user, user_id, score_format) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for (id, l) in &d.trackers {
                let access = if l.access.is_empty()
                    && let Some(raw) = preserved.get(&format!("tracker:{id}:access"))
                {
                    raw.clone()
                } else {
                    crate::security::protect_secret(&l.access)
                };
                let refresh = if l.refresh.is_empty()
                    && let Some(raw) = preserved.get(&format!("tracker:{id}:refresh"))
                {
                    raw.clone()
                } else {
                    crate::security::protect_secret(&l.refresh)
                };
                put.execute(params![id, access, refresh, l.expires, l.user, l.user_id, l.score_format])?;
            }
        }
    }
    Ok(())
}

fn hash_sql(h: &mut DefaultHasher, v: &Sql) {
    match v {
        Sql::Null => 0u8.hash(h),
        Sql::Integer(i) => {
            1u8.hash(h);
            i.hash(h);
        }
        Sql::Real(f) => {
            2u8.hash(h);
            f.to_bits().hash(h);
        }
        Sql::Text(t) => {
            3u8.hash(h);
            t.hash(h);
        }
        Sql::Blob(b) => {
            4u8.hash(h);
            b.hash(h);
        }
    }
}

/// Typed zero-allocation group hashes — never formats plaintext secrets with `{:?}`.
fn group_hashes(d: &Data) -> [(&'static str, u64); 4] {
    let mut sh = DefaultHasher::new();
    let s = settings(d);
    s.scalars.len().hash(&mut sh);
    for (k, v) in &s.scalars {
        k.hash(&mut sh);
        hash_sql(&mut sh, v);
    }
    s.items.len().hash(&mut sh);
    for (k, sub, pos, v) in &s.items {
        k.hash(&mut sh);
        sub.hash(&mut sh);
        pos.hash(&mut sh);
        hash_sql(&mut sh, v);
    }
    s.fonts.hash(&mut sh);

    let mut rh = DefaultHasher::new();
    d.repos.len().hash(&mut rh);
    for r in &d.repos {
        r.url.hash(&mut rh);
        r.name.hash(&mut rh);
        r.key.hash(&mut rh);
    }

    let mut ch = DefaultHasher::new();
    d.categories.len().hash(&mut ch);
    for c in &d.categories {
        c.id.hash(&mut ch);
        c.name.hash(&mut ch);
        c.order.hash(&mut ch);
        c.flags.hash(&mut ch);
        c.uid.hash(&mut ch);
        c.version.hash(&mut ch);
        c.modified.hash(&mut ch);
    }

    let mut th = DefaultHasher::new();
    d.trackers.len().hash(&mut th);
    for (id, l) in &d.trackers {
        id.hash(&mut th);
        l.access.hash(&mut th);
        l.refresh.hash(&mut th);
        l.expires.hash(&mut th);
        l.user.hash(&mut th);
        l.user_id.hash(&mut th);
        l.score_format.hash(&mut th);
    }

    [
        ("settings", sh.finish()),
        ("repos", rh.finish()),
        ("categories", ch.finish()),
        ("trackers", th.finish()),
    ]
}

/// Opens a dedicated read-only WAL-compatible connection for non-blocking async queries.
pub fn open_readonly(path: &Path) -> Res<Connection> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(Duration::from_millis(5000))?;
    conn.pragma_update(None, "query_only", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(conn)
}

pub fn load_chapters_conn(conn: &Connection, key: &str) -> Res<Chapters> {
    let series_id: i64 = conn.query_row("SELECT id FROM series WHERE key = ?1", [key], |r| r.get(0))?;
    let mut stmt = conn.prepare_cached(
        "SELECT url, name, chapter_number, scanlator, date_upload, memo, extra
         FROM chapters WHERE series_id = ?1 ORDER BY pos",
    )?;
    let rows = stmt.query_map([series_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;
    let mut list = Vec::new();
    for row in rows {
        let (url, name, num, scanlator, date, memo, extra) = row?;
        list.push(decode_chapter(url, name, num, scanlator, date, memo, extra)?);
    }
    Ok(Arc::new(list))
}

pub fn read_events_conn(conn: &Connection, limit: usize) -> Res<Vec<ReadEvent>> {
    let rows = conn
        .prepare_cached("SELECT id, source, url, chapter_url, chapter_name, page, pages, at FROM read_events ORDER BY at DESC LIMIT ?1")?
        .query_map(params![limit as i64], |r| {
            Ok(ReadEvent {
                id: r.get(0)?,
                source: r.get(1)?,
                url: r.get(2)?,
                chapter_url: r.get(3)?,
                chapter_name: r.get(4)?,
                page: r.get::<_, i64>(5)?.max(0) as usize,
                pages: r.get::<_, i64>(6)?.max(0) as usize,
                at: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn session_stats_conn(conn: &Connection) -> Res<Vec<SessionStat>> {
    let rows = conn
        .prepare_cached("SELECT day, series_key, seconds, pages, chapters FROM reading_sessions ORDER BY day DESC")?
        .query_map([], |r| {
            Ok(SessionStat {
                day: r.get(0)?,
                series_key: r.get(1)?,
                seconds: r.get::<_, i64>(2)?.max(0) as u64,
                pages: r.get::<_, i64>(3)?.max(0) as u64,
                chapters: r.get::<_, i64>(4)?.max(0) as u64,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Whether a newer Nano wrote this library, so this one can't read it. Opens read-only.
pub fn too_new(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(conn) = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return false;
    };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
        .is_ok_and(|v| v > LATEST)
}

fn pre_migration_backup_path(path: &Path, from_version: i64) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".pre-v{from_version}.bak"));
    path.with_file_name(name)
}

/// L2.1.2: upgrades layout 10 to layout 11 — surrogate `series.id` PK, normalized `chapters`,
/// `series_id` FK across all 10 child tables, and materialized `chapter_count`/`unread_count`.
/// Caller must disable `foreign_keys` before starting the transaction and re-enable + check after commit.
fn migrate_to_v11(tx: &Transaction) -> Res<()> {
    tx.execute_batch(
        "CREATE TABLE series_new (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            key TEXT NOT NULL UNIQUE, pos INTEGER NOT NULL, source TEXT NOT NULL, source_name TEXT NOT NULL, manga TEXT NOT NULL,
            in_library INTEGER NOT NULL, added_at INTEGER NOT NULL, scanlators_chosen INTEGER NOT NULL, independent_chapters INTEGER NOT NULL,
            history_cleared_at INTEGER NOT NULL, read_url TEXT, read_name TEXT, read_page INTEGER, read_pages INTEGER, read_at INTEGER,
            chapter_count INTEGER NOT NULL DEFAULT 0, unread_count INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO series_new(
            key, pos, source, source_name, manga, in_library, added_at, scanlators_chosen, independent_chapters,
            history_cleared_at, read_url, read_name, read_page, read_pages, read_at
        )
        SELECT
            key, pos, source, source_name, manga, in_library, added_at, scanlators_chosen, independent_chapters,
            history_cleared_at, read_url, read_name, read_page, read_pages, read_at
        FROM series ORDER BY pos, key;

        CREATE TABLE chapters_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            pos INTEGER NOT NULL,
            url TEXT NOT NULL,
            name TEXT,
            chapter_number REAL,
            scanlator TEXT,
            date_upload INTEGER,
            memo TEXT,
            extra TEXT,
            PRIMARY KEY (series_id, pos)
        ) WITHOUT ROWID;

        CREATE TABLE hidden_scanlators_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            pos INTEGER NOT NULL, name TEXT NOT NULL,
            PRIMARY KEY (series_id, pos)
        ) WITHOUT ROWID;
        INSERT INTO hidden_scanlators_new(series_id, pos, name)
        SELECT s.id, t.pos, t.name FROM hidden_scanlators t JOIN series_new s ON s.key = t.key;

        CREATE TABLE sent_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, in_library INTEGER NOT NULL, read_url TEXT, read_page INTEGER, read_at INTEGER,
            PRIMARY KEY (series_id, kind)
        ) WITHOUT ROWID;
        INSERT INTO sent_new(series_id, kind, in_library, read_url, read_page, read_at)
        SELECT s.id, t.kind, t.in_library, t.read_url, t.read_page, t.read_at FROM sent t JOIN series_new s ON s.key = t.key;

        CREATE TABLE marks_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, chapter TEXT NOT NULL, read INTEGER NOT NULL,
            PRIMARY KEY (series_id, kind, chapter)
        ) WITHOUT ROWID;
        INSERT INTO marks_new(series_id, kind, chapter, read)
        SELECT s.id, t.kind, t.chapter, t.read FROM marks t JOIN series_new s ON s.key = t.key;

        CREATE TABLE bookmarks_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, chapter TEXT NOT NULL,
            PRIMARY KEY (series_id, kind, chapter)
        ) WITHOUT ROWID;
        INSERT INTO bookmarks_new(series_id, kind, chapter)
        SELECT s.id, t.kind, t.chapter FROM bookmarks t JOIN series_new s ON s.key = t.key;

        CREATE TABLE chapter_progress_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            chapter TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL,
            PRIMARY KEY (series_id, chapter)
        ) WITHOUT ROWID;
        INSERT INTO chapter_progress_new(series_id, chapter, page, pages)
        SELECT s.id, t.chapter, t.page, t.pages FROM chapter_progress t JOIN series_new s ON s.key = t.key;

        CREATE TABLE series_categories_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL CHECK (kind = 0), pos INTEGER NOT NULL,
            category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
            PRIMARY KEY (series_id, kind, pos)
        ) WITHOUT ROWID;
        INSERT INTO series_categories_new(series_id, kind, pos, category)
        SELECT s.id, t.kind, t.pos, t.category FROM series_categories t
        JOIN series_new s ON s.key = t.key
        WHERE t.kind = 0 AND t.category IN (SELECT id FROM categories);

        CREATE TABLE sent_categories_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, pos INTEGER NOT NULL, category INTEGER NOT NULL,
            PRIMARY KEY (series_id, kind, pos)
        ) WITHOUT ROWID;
        INSERT INTO sent_categories_new(series_id, kind, pos, category)
        SELECT s.id, t.kind, t.pos, t.category FROM sent_categories t JOIN series_new s ON s.key = t.key;

        CREATE TABLE sent_category_orders_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, pos INTEGER NOT NULL, category_order INTEGER NOT NULL,
            PRIMARY KEY (series_id, kind, pos)
        ) WITHOUT ROWID;
        INSERT INTO sent_category_orders_new(series_id, kind, pos, category_order)
        SELECT s.id, t.kind, t.pos, t.category_order FROM sent_category_orders t JOIN series_new s ON s.key = t.key;

        CREATE TABLE tracks_new (
            series_id INTEGER NOT NULL REFERENCES series_new(id) ON DELETE CASCADE,
            kind INTEGER NOT NULL, pos INTEGER NOT NULL, tracker INTEGER NOT NULL, library_id INTEGER NOT NULL,
            media_id INTEGER NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL, last_read REAL NOT NULL, total INTEGER NOT NULL,
            score REAL NOT NULL, status INTEGER NOT NULL, started INTEGER NOT NULL, finished INTEGER NOT NULL, private INTEGER NOT NULL,
            PRIMARY KEY (series_id, kind, pos)
        ) WITHOUT ROWID;
        INSERT INTO tracks_new(series_id, kind, pos, tracker, library_id, media_id, url, title, last_read, total, score, status, started, finished, private)
        SELECT s.id, t.kind, t.pos, t.tracker, t.library_id, t.media_id, t.url, t.title, t.last_read, t.total, t.score, t.status, t.started, t.finished, t.private
        FROM tracks t JOIN series_new s ON s.key = t.key;

        CREATE TABLE reader_prefs_new (
            series_id INTEGER PRIMARY KEY REFERENCES series_new(id) ON DELETE CASCADE,
            mode TEXT NOT NULL DEFAULT '', double_page INTEGER, shift_pages INTEGER, page_gap INTEGER,
            bg TEXT NOT NULL DEFAULT '', scale TEXT NOT NULL DEFAULT '', column_w INTEGER,
            crop_borders INTEGER, split_wide INTEGER, side_padding INTEGER, warm_strength INTEGER,
            page_layout TEXT NOT NULL DEFAULT '', rotate_wide INTEGER
        ) WITHOUT ROWID;
        INSERT INTO reader_prefs_new(
            series_id, mode, double_page, shift_pages, page_gap, bg, scale, column_w,
            crop_borders, split_wide, side_padding, warm_strength, page_layout, rotate_wide
        )
        SELECT
            s.id, t.mode, t.double_page, t.shift_pages, t.page_gap, t.bg, t.scale, t.column_w,
            t.crop_borders, t.split_wide, t.side_padding, t.warm_strength, t.page_layout, t.rotate_wide
        FROM reader_prefs t JOIN series_new s ON s.key = t.key;",
    )?;

    // Gather marks and hidden_scanlators per series_id so materialized unread_count matches Series::stats().
    let mut marks_by_id: HashMap<i64, BTreeMap<String, bool>> = HashMap::new();
    {
        let mut stmt = tx.prepare("SELECT series_id, chapter, read FROM marks_new WHERE kind = 0")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?;
        for row in rows {
            let (id, ch, read) = row?;
            marks_by_id.entry(id).or_default().insert(ch, read);
        }
    }
    let mut hidden_by_id: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut stmt = tx.prepare("SELECT series_id, name FROM hidden_scanlators_new ORDER BY series_id, pos")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, name) = row?;
            hidden_by_id.entry(id).or_default().push(name);
        }
    }
    let series_meta: Vec<(i64, bool, Option<String>)> = {
        let mut stmt = tx.prepare("SELECT id, scanlators_chosen, read_url FROM series_new")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let meta_by_id: HashMap<i64, (bool, Option<String>)> = series_meta.into_iter().map(|(id, c, u)| (id, (c, u))).collect();

    // Expand JSON chapters blobs into normalized rows and materialize chapter_count / unread_count.
    let blobs: Vec<(i64, String)> = {
        let mut stmt = tx.prepare("SELECT s.id, c.list FROM chapters c JOIN series_new s ON s.key = c.key")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    {
        let mut ins = tx.prepare_cached(
            "INSERT INTO chapters_new(series_id, pos, url, name, chapter_number, scanlator, date_upload, memo, extra)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut upd = tx.prepare_cached("UPDATE series_new SET chapter_count = ?2, unread_count = ?3 WHERE id = ?1")?;
        for (series_id, list_json) in blobs {
            let list: Vec<Value> = serde_json::from_str(&list_json)?;
            for (pos, ch) in list.iter().enumerate() {
                let row = encode_chapter(ch);
                ins.execute(params![
                    series_id,
                    pos as i64,
                    row.url,
                    row.name,
                    row.chapter_number,
                    row.scanlator,
                    row.date_upload,
                    row.memo,
                    row.extra,
                ])?;
            }
            let (chosen, read_url) = meta_by_id.get(&series_id).cloned().unwrap_or((false, None));
            let mut s = Series::new(String::new(), String::new(), Value::Null);
            s.scanlators_chosen = chosen;
            s.hidden_scanlators = hidden_by_id.remove(&series_id).unwrap_or_default();
            s.marks = marks_by_id.remove(&series_id).unwrap_or_default();
            if let Some(chapter_url) = read_url {
                s.progress = Some(Progress { chapter_url, chapter_name: String::new(), page: 0, pages: 0, at: 0 });
            }
            let ch_count = list.len();
            s.chapters = Arc::new(list);
            let unread = s.stats().unread;
            upd.execute(params![series_id, ch_count as i64, unread as i64])?;
        }
    }

    tx.execute_batch(
        "DROP TABLE reader_prefs;
         DROP TABLE tracks;
         DROP TABLE sent_category_orders;
         DROP TABLE sent_categories;
         DROP TABLE series_categories;
         DROP TABLE chapter_progress;
         DROP TABLE bookmarks;
         DROP TABLE marks;
         DROP TABLE sent;
         DROP TABLE hidden_scanlators;
         DROP TABLE chapters;
         DROP TABLE series;

         ALTER TABLE series_new RENAME TO series;
         ALTER TABLE chapters_new RENAME TO chapters;
         ALTER TABLE hidden_scanlators_new RENAME TO hidden_scanlators;
         ALTER TABLE sent_new RENAME TO sent;
         ALTER TABLE marks_new RENAME TO marks;
         ALTER TABLE bookmarks_new RENAME TO bookmarks;
         ALTER TABLE chapter_progress_new RENAME TO chapter_progress;
         ALTER TABLE series_categories_new RENAME TO series_categories;
         ALTER TABLE sent_categories_new RENAME TO sent_categories;
         ALTER TABLE sent_category_orders_new RENAME TO sent_category_orders;
         ALTER TABLE tracks_new RENAME TO tracks;
         ALTER TABLE reader_prefs_new RENAME TO reader_prefs;

         CREATE INDEX IF NOT EXISTS series_pos ON series(pos);
         CREATE INDEX IF NOT EXISTS series_lib_source ON series(in_library, source);
         CREATE INDEX IF NOT EXISTS series_read_at ON series(read_at DESC);
         CREATE INDEX IF NOT EXISTS chapters_series_url ON chapters(series_id, url);
         CREATE INDEX IF NOT EXISTS series_categories_category ON series_categories(category);",
    )?;
    Ok(())
}

/// Brings a file up to `LATEST` (running SQL `MIGRATIONS` and v11 normalization), or creates it fresh.
fn prepare_current(conn: &mut Connection, db_path: Option<&Path>) -> Res<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0))?;
    if tables == 0 {
        conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    } else {
        if !(FIRST..=LATEST).contains(&version) {
            return Err(format!("this library is laid out for another version of Nano (layout {version}, this one reads {FIRST} to {LATEST})").into());
        }
        if version < LATEST
            && let Some(path) = db_path
            && path.is_file()
        {
            let snap = pre_migration_backup_path(path, version);
            backup(path, &snap)?;
        }
        for (i, sql) in MIGRATIONS.iter().enumerate() {
            let to = FIRST + 1 + i as i64;
            if version < to {
                let tx = conn.transaction()?;
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", to)?;
                tx.commit()?;
            }
        }
        if version < LATEST {
            conn.pragma_update(None, "foreign_keys", "OFF")?;
            let mig_res = (|| -> Res<()> {
                let tx = conn.transaction()?;
                migrate_to_v11(&tx)?;
                tx.pragma_update(None, "user_version", LATEST)?;
                tx.commit()?;
                Ok(())
            })();
            let _ = conn.pragma_update(None, "foreign_keys", "ON");
            mig_res?;
            let fk_err: Option<String> = conn
                .query_row("PRAGMA foreign_key_check", [], |r| r.get::<_, String>(0))
                .ok();
            if let Some(tbl) = fk_err {
                return Err(format!("foreign key violation after v11 migration in {tbl}").into());
            }
        }
    }
    let tx = conn.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.pragma_update(None, "user_version", LATEST)?;
    tx.commit()?;
    if tables > 0 {
        let av: i64 = conn.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        if av != 2 {
            conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
            conn.execute_batch("VACUUM;")?;
        }
    }
    let _ = conn.execute_batch("PRAGMA optimize;");
    Ok(())
}

/// Brings a file up to the latest layout for SQL-only step tests.
#[cfg(test)]
fn prepare(conn: &mut Connection, db_path: Option<&Path>, steps: &[&str]) -> Res<()> {
    let latest = FIRST + steps.len() as i64;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0))?;
    if tables == 0 {
        conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    } else {
        if !(FIRST..=latest).contains(&version) {
            return Err(format!("this library is laid out for another version of Nano (layout {version}, this one reads {FIRST} to {latest})").into());
        }
        if version < latest
            && let Some(path) = db_path
            && path.is_file()
        {
            let snap = pre_migration_backup_path(path, version);
            backup(path, &snap)?;
        }
        for (i, sql) in steps.iter().enumerate() {
            let to = FIRST + 1 + i as i64;
            if version < to {
                let tx = conn.transaction()?;
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", to)?;
                tx.commit()?;
            }
        }
    }
    let tx = conn.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.pragma_update(None, "user_version", latest)?;
    tx.commit()?;
    if tables > 0 {
        let av: i64 = conn.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        if av != 2 {
            conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
            conn.execute_batch("VACUUM;")?;
        }
    }
    let _ = conn.execute_batch("PRAGMA optimize;");
    Ok(())
}

impl Db {
    pub fn new(path: PathBuf) -> Self {
        Db { path, conn: None, closed: false, series: HashMap::new(), groups: HashMap::new(), preserved_secrets: HashMap::new() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Checkpoints the WAL into the main database file and drops the connection handle permanently,
    /// preventing late detached saves from reopening `library.db` during shutdown.
    pub fn checkpoint_and_close(&mut self) {
        self.closed = true;
        if let Some(conn) = self.conn.take() {
            let _ = conn.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }

    fn open(&mut self) -> Res<&mut Connection> {
        if self.closed {
            return Err("database is closed for shutdown".into());
        }
        if self.conn.is_none() {
            let existed = self.path.is_file() && std::fs::metadata(&self.path).is_ok_and(|m| m.len() > 0);
            let mut conn = Connection::open(&self.path)?;
            conn.busy_timeout(Duration::from_millis(5000))?;
            // Must run before `journal_mode = WAL`, which writes page 1 and locks in auto_vacuum = 0.
            if !existed {
                conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
            }
            let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
            conn.pragma_update(None, "foreign_keys", "ON")?;
            conn.pragma_update(None, "cache_size", -16384i64)?;
            conn.pragma_update(None, "temp_store", "MEMORY")?;
            conn.pragma_update(None, "journal_size_limit", 67_108_864i64)?;
            if existed {
                let verdict: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
                if verdict != "ok" {
                    return Err(format!("database integrity check failed: {verdict}").into());
                }
            }
            prepare_current(&mut conn, Some(&self.path))?;
            self.conn = Some(conn);
        }
        Ok(self.conn.as_mut().unwrap())
    }

    /// Reads everything back including all normalized chapters, or None when there is no database yet.
    pub fn load(&mut self) -> Res<Option<Data>> {
        self.load_with_mode(LoadMode::All)
    }

    /// Reads metadata and library series chapters eagerly while skipping non-library chapters until opened.
    pub fn load_lazy_non_library(&mut self) -> Res<Option<Data>> {
        self.load_with_mode(LoadMode::LazyNonLibrary)
    }

    /// Reads series metadata and materialized counts without loading any chapters rows.
    #[cfg(test)]
    pub fn load_lazy(&mut self) -> Res<Option<Data>> {
        self.load_with_mode(LoadMode::LazyAll)
    }

    /// Loads normalized chapters for one series on demand and records the `Arc` in `self.series` so re-save is a no-op.
    pub fn load_chapters_for(&mut self, key: &str) -> Res<Chapters> {
        let cached_id = self.series.get(key).map(|s| s.id);
        let arc = {
            let conn = self.open()?;
            let series_id = match cached_id {
                Some(id) => id,
                None => conn.query_row("SELECT id FROM series WHERE key = ?1", [key], |r| r.get::<_, i64>(0))?,
            };
            let mut stmt = conn.prepare_cached(
                "SELECT url, name, chapter_number, scanlator, date_upload, memo, extra
                 FROM chapters WHERE series_id = ?1 ORDER BY pos",
            )?;
            let rows = stmt.query_map([series_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })?;
            let mut list = Vec::new();
            for row in rows {
                let (url, name, num, scanlator, date, memo, extra) = row?;
                list.push(decode_chapter(url, name, num, scanlator, date, memo, extra)?);
            }
            Arc::new(list)
        };
        if let Some(saved) = self.series.get_mut(key) {
            saved.chapters = Some(arc.clone());
        }
        Ok(arc)
    }

    fn load_with_mode(&mut self, mode: LoadMode) -> Res<Option<Data>> {
        if !self.exists() {
            return Ok(None);
        }
        let conn = self.open()?;
        let mut data = Data::default();
        let mut hashes = HashMap::new();
        let mut preserved = HashMap::new();
        {
            let scalars: HashMap<String, Sql> = conn.prepare("SELECT key, value FROM settings")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            let items: Vec<(String, String, Sql)> = conn.prepare("SELECT key, sub, value FROM setting_items ORDER BY key, sub, pos")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            let fonts: Vec<(String, String)> = conn.prepare("SELECT key, value FROM fonts")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            apply_settings(&mut data, scalars, items, fonts, &mut preserved);
            data.repos = conn.prepare("SELECT url, name, key FROM repos ORDER BY pos")?.query_map([], |r| Ok(Repo { url: r.get(0)?, name: r.get(1)?, key: r.get(2)? }))?.collect::<Result<_, _>>()?;
            data.categories = conn
                .prepare("SELECT id, name, sort, flags, uid, version, modified FROM categories ORDER BY pos")?
                .query_map([], |r| Ok(Category {id: r.get(0)?, name: r.get(1)?, order: r.get(2)?, flags: r.get(3)?, uid: r.get(4)?, version: r.get(5)?, modified: r.get(6)? }))?
                .collect::<Result<_, _>>()?;
            let tracker_rows: Vec<(i64, String, String, i64, String, i64, String)> = conn
                .prepare("SELECT tracker, access, refresh, expires, user, user_id, score_format FROM trackers")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
                .collect::<Result<_, _>>()?;
            for (id, raw_access, raw_refresh, expires, user, user_id, score_format) in tracker_rows {
                let access = match crate::security::unprotect_secret_checked(&raw_access) {
                    Ok(plain) => plain,
                    Err(err) => {
                        crate::diag::record(1, "security", &format!("Could not decrypt tracker {id} access token: {err}; preserving encrypted value in DB."));
                        preserved.insert(format!("tracker:{id}:access"), raw_access);
                        String::new()
                    }
                };
                let refresh = match crate::security::unprotect_secret_checked(&raw_refresh) {
                    Ok(plain) => plain,
                    Err(err) => {
                        crate::diag::record(1, "security", &format!("Could not decrypt tracker {id} refresh token: {err}; preserving encrypted value in DB."));
                        preserved.insert(format!("tracker:{id}:refresh"), raw_refresh);
                        String::new()
                    }
                };
                data.trackers.insert(id, Login { access, refresh, expires, user, user_id, score_format });
            }
            for (group, h) in group_hashes(&data) {
                hashes.insert(group, h);
            }
        }
        let mut keys: Vec<String> = vec![];
        let mut ids: Vec<i64> = vec![];
        {
            let mut stmt = conn.prepare(
                "SELECT id, key, source, source_name, manga, in_library, added_at, scanlators_chosen, independent_chapters, history_cleared_at,
                        read_url, read_name, read_page, read_pages, read_at, chapter_count, unread_count
                 FROM series ORDER BY pos",
            )?;
            let rows = stmt.query_map([], |r| {
                let mut s = Series::new(r.get(2)?, r.get(3)?, Value::Null);
                s.in_library = r.get(5)?;
                s.added_at = r.get(6)?;
                s.scanlators_chosen = r.get(7)?;
                s.independent_chapters = r.get(8)?;
                s.history_cleared_at = r.get(9)?;
                if let Some(chapter_url) = r.get::<_, Option<String>>(10)? {
                    s.progress = Some(Progress {
                        chapter_url,
                        chapter_name: r.get(11)?,
                        page: r.get::<_, i64>(12)?.max(0) as usize,
                        pages: r.get::<_, i64>(13)?.max(0) as usize,
                        at: r.get(14)?,
                    });
                }
                s.chapter_count = r.get::<_, i64>(15)?.max(0) as usize;
                s.unread_count = r.get::<_, i64>(16)?.max(0) as usize;
                s.chapters_loaded = match mode {
                    LoadMode::All => true,
                    LoadMode::LazyNonLibrary => s.in_library,
                    #[cfg(test)]
                    LoadMode::LazyAll => false,
                };
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(4)?, s))
            })?;
            for row in rows {
                let (id, key, manga, mut s) = row?;
                s.manga = serde_json::from_str(&manga)?;
                ids.push(id);
                keys.push(key);
                data.series.push(s);
            }
        }
        let index: HashMap<i64, usize> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        match mode {
            #[cfg(test)]
            LoadMode::LazyAll => {}
            LoadMode::All | LoadMode::LazyNonLibrary => {
                let sql = if matches!(mode, LoadMode::All) {
                    "SELECT series_id, url, name, chapter_number, scanlator, date_upload, memo, extra FROM chapters ORDER BY series_id, pos"
                } else {
                    "SELECT c.series_id, c.url, c.name, c.chapter_number, c.scanlator, c.date_upload, c.memo, c.extra
                     FROM chapters c JOIN series s ON s.id = c.series_id WHERE s.in_library != 0 ORDER BY c.series_id, c.pos"
                };
                let mut grouped: HashMap<i64, Vec<Value>> = HashMap::new();
                for row in conn.prepare(sql)?.query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<f64>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                    ))
                })? {
                    let (sid, url, name, num, scanlator, date, memo, extra) = row?;
                    if index.contains_key(&sid) {
                        grouped.entry(sid).or_default().push(decode_chapter(url, name, num, scanlator, date, memo, extra)?);
                    }
                }
                for (sid, list) in grouped {
                    if let Some(&i) = index.get(&sid) {
                        data.series[i].chapters = Arc::new(list);
                    }
                }
            }
        }
        for row in conn.prepare("SELECT series_id, pos, name FROM hidden_scanlators ORDER BY series_id, pos")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(2)?)))? {
            let (sid, name) = row?;
            if let Some(&i) = index.get(&sid) {
                data.series[i].hidden_scanlators.push(name);
            }
        }
        for row in conn.prepare("SELECT series_id, kind, in_library, read_url, read_page, read_at FROM sent")?.query_map([], |r| {
            let progress = match r.get::<_, Option<String>>(3)? {
                Some(url) => Some((url, r.get::<_, i64>(4)?.max(0) as usize, r.get::<_, i64>(5)?)),
                None => None,
            };
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, Snapshot { in_library: r.get(2)?, progress, ..Default::default() }))
        })? {
            let (sid, kind, snapshot) = row?;
            if let Some(&i) = index.get(&sid) {
                let s = &mut data.series[i];
                match kind {
                    1 => s.sync = Some(Meta { sent: snapshot }),
                    2 => s.sync1 = Some(Meta { sent: snapshot }),
                    _ => {}
                }
            }
        }
        for row in conn.prepare("SELECT series_id, kind, chapter, read FROM marks")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?)))? {
            let (sid, kind, chapter, read) = row?;
            if let Some(p) = index.get(&sid).and_then(|&i| part(&mut data.series[i], kind)) {
                p.marks.insert(chapter, read);
            }
        }
        for row in conn.prepare("SELECT series_id, kind, chapter FROM bookmarks")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
            let (sid, kind, chapter) = row?;
            if let Some(p) = index.get(&sid).and_then(|&i| part(&mut data.series[i], kind)) {
                p.bookmarks.insert(chapter);
            }
        }
        for row in conn.prepare("SELECT series_id, chapter, page, pages FROM chapter_progress")?.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
        })? {
            let (sid, chapter, page, pages) = row?;
            if let Some(&i) = index.get(&sid) {
                data.series[i].chapter_progress.insert(chapter, ChapterProgress { page: page.max(0) as usize, pages: pages.max(0) as usize });
            }
        }
        for row in conn.prepare("SELECT series_id, kind, category FROM series_categories ORDER BY series_id, kind, pos")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
            let (sid, kind, category) = row?;
            if let Some(p) = index.get(&sid).and_then(|&i| part(&mut data.series[i], kind)) {
                p.categories.push(category);
            }
        }
        for row in conn.prepare("SELECT series_id, kind, category FROM sent_categories ORDER BY series_id, kind, pos")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
            let (sid, kind, category) = row?;
            if let Some(p) = index.get(&sid).and_then(|&i| part(&mut data.series[i], kind)) {
                p.categories.push(category);
            }
        }
        for row in conn.prepare("SELECT series_id, kind, category_order FROM sent_category_orders ORDER BY series_id, kind, pos")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?,)))? {
            let (sid, kind, category_order) = row?;

            if let Some(&i) = index.get(&sid) {
                let s = &mut data.series[i];

                let snapshot = match kind {
                    1 => s.sync.as_mut().map(|m| &mut m.sent),
                    2 => s.sync1.as_mut().map(|m| &mut m.sent),
                    _ => None,
                };

                if let Some(snapshot) = snapshot {
                    snapshot.category_orders.push(category_order);
                }
            }
        }
        for row in conn
            .prepare("SELECT series_id, kind, tracker, library_id, media_id, url, title, last_read, total, score, status, started, finished, private FROM tracks ORDER BY series_id, kind, pos")?
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    Track {
                        tracker: r.get(2)?,
                        library_id: r.get(3)?,
                        media_id: r.get(4)?,
                        url: r.get(5)?,
                        title: r.get(6)?,
                        last_read: r.get::<_, f64>(7)? as f32,
                        total: r.get(8)?,
                        score: r.get::<_, f64>(9)? as f32,
                        status: r.get(10)?,
                        started: r.get(11)?,
                        finished: r.get(12)?,
                        private: r.get(13)?,
                    },
                ))
            })?
        {
            let (sid, kind, t) = row?;
            if let Some(p) = index.get(&sid).and_then(|&i| part(&mut data.series[i], kind)) {
                p.tracks.push(t);
            }
        }
        for row in conn
            .prepare(
                "SELECT series_id, mode, double_page, shift_pages, page_gap, bg, scale, column_w,
                        crop_borders, split_wide, side_padding, warm_strength, page_layout, rotate_wide
                 FROM reader_prefs",
            )?
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    ReaderPrefs {
                        mode: r.get(1)?,
                        double_page: r.get::<_, Option<i64>>(2)?.map(|v| v != 0),
                        shift_pages: r.get::<_, Option<i64>>(3)?.map(|v| v != 0),
                        page_gap: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u32),
                        bg: r.get(5)?,
                        scale: r.get(6)?,
                        column_w: r.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
                        crop_borders: r.get::<_, Option<i64>>(8)?.map(|v| v != 0),
                        split_wide: r.get::<_, Option<i64>>(9)?.map(|v| v != 0),
                        side_padding: r.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u32),
                        warm_strength: r.get::<_, Option<i64>>(11)?.map(|v| v.max(0) as u32),
                        page_layout: r.get(12)?,
                        rotate_wide: r.get::<_, Option<i64>>(13)?.map(|v| v != 0),
                    },
                ))
            })?
        {
            let (sid, rp) = row?;
            if let Some(&i) = index.get(&sid) {
                data.series[i].reader = Some(rp);
            }
        }
        let mut saved = HashMap::new();
        for (pos, ((&id, key), s)) in ids.iter().zip(keys.iter()).zip(data.series.iter()).enumerate() {
            saved.insert(key.clone(), Saved { id, pos, hashes: series_hashes(s), chapters: s.chapters_loaded.then(|| s.chapters.clone()) });
        }
        self.groups = hashes;
        self.series = saved;
        self.preserved_secrets = preserved;
        Ok(Some(data))
    }

    /// Writes what changed since the last save and answers how many rows that took.
    pub fn save(&mut self, mut data: Data) -> Res<usize> {
        let series = std::mem::take(&mut data.series);
        let keys = keys(&series);
        let hashes: Vec<SeriesHashes> = series.iter().map(series_hashes).collect();
        let groups = group_hashes(&data);
        let (old_series, old_groups) = (std::mem::take(&mut self.series), std::mem::take(&mut self.groups));
        match self.write(&data, &groups, &series, &keys, &hashes, &old_series, &old_groups) {
            Ok((writes, next_series)) => {
                self.series = next_series;
                self.groups = groups.into_iter().collect();
                Ok(writes)
            }
            Err(e) => {
                // The transaction rolled back, so disk still matches what it was before.
                self.series = old_series;
                self.groups = old_groups;
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        data: &Data,
        groups: &[(&'static str, u64); 4],
        series: &[Series],
        keys: &[String],
        hashes: &[SeriesHashes],
        old_series: &HashMap<String, Saved>,
        old_groups: &HashMap<&'static str, u64>,
    ) -> Res<(usize, HashMap<String, Saved>)> {
        self.open()?;
        let conn = self.conn.as_mut().unwrap();
        let tx = conn.transaction()?;
        let mut writes = 0;
        for (group, h) in groups {
            if old_groups.get(group) != Some(h) {
                write_group(&tx, group, data, &self.preserved_secrets)?;
                writes += 1;
            }
        }
        let mut next_series = HashMap::with_capacity(series.len());
        {
            let mut upd_counts = tx.prepare_cached("UPDATE series SET chapter_count = ?2, unread_count = ?3 WHERE id = ?1")?;
            for (pos, ((s, key), &new_h)) in series.iter().zip(keys).zip(hashes).enumerate() {
                let old = old_series.get(key);
                let (series_id, row_changed) = write_series_delta(&tx, key, pos, s, &new_h, old)?;
                if row_changed {
                    writes += 1;
                }
                let ch_changed = s.chapters_loaded
                    && match old {
                        Some(o) => match o.chapters.as_ref() {
                            Some(old_ch) => !Arc::ptr_eq(old_ch, &s.chapters),
                            None => true,
                        },
                        None => !s.chapters.is_empty(),
                    };
                if ch_changed {
                    write_chapters(&tx, series_id, &s.chapters)?;
                    upd_counts.execute(params![series_id, s.chapters.len() as i64, s.stats().unread as i64])?;
                    writes += 1;
                }
                let saved_ch = if s.chapters_loaded {
                    Some(s.chapters.clone())
                } else {
                    old.and_then(|o| o.chapters.clone())
                };
                next_series.insert(key.clone(), Saved { id: series_id, pos, hashes: new_h, chapters: saved_ch });
            }
        }
        let gone: Vec<i64> = old_series.iter().filter(|(k, _)| !next_series.contains_key(*k)).map(|(_, o)| o.id).collect();
        for sid in gone {
            tx.execute("DELETE FROM series WHERE id = ?1", params![sid])?;
            writes += 1;
        }
        tx.commit()?;
        prune_preserved_secrets(&mut self.preserved_secrets, data, groups.iter().map(|(g, _)| *g));
        Ok((writes, next_series))
    }

    /// Saves only changed settings/repos/categories/trackers without cloning or hashing series.
    pub fn save_groups(&mut self, meta: &Data) -> Res<usize> {
        let groups = group_hashes(meta);
        let old_groups = std::mem::take(&mut self.groups);
        self.open()?;
        let conn = self.conn.as_mut().unwrap();
        let res = (|| -> Res<usize> {
            let tx = conn.transaction()?;
            let mut writes = 0;
            for (group, h) in &groups {
                if old_groups.get(group) != Some(h) {
                    write_group(&tx, group, meta, &self.preserved_secrets)?;
                    writes += 1;
                }
            }
            tx.commit()?;
            Ok(writes)
        })();
        match res {
            Ok(writes) => {
                prune_preserved_secrets(&mut self.preserved_secrets, meta, groups.iter().map(|(g, _)| *g));
                self.groups = groups.into_iter().collect();
                Ok(writes)
            }
            Err(e) => {
                self.groups = old_groups;
                Err(e)
            }
        }
    }

    /// Saves only changed metadata groups and a subset of uniquely keyed series rows.
    pub fn save_subset(&mut self, meta: Option<&Data>, mut changed: Vec<(usize, Series)>) -> Res<usize> {
        let groups = meta.map(group_hashes);
        let mut updates: Vec<(usize, String, SeriesHashes, Series)> = Vec::with_capacity(changed.len());
        for (pos, s) in changed.drain(..) {
            let key = format!("{}\u{1}{}", s.source, s.url());
            let new_h = series_hashes(&s);
            updates.push((pos, key, new_h, s));
        }
        let old_groups = std::mem::take(&mut self.groups);
        let old_series = std::mem::take(&mut self.series);
        self.open()?;
        let conn = self.conn.as_mut().unwrap();
        let res = (|| -> Res<(usize, Vec<(String, Saved)>)> {
            let tx = conn.transaction()?;
            let mut writes = 0;
            if let (Some(data), Some(groups)) = (meta, &groups) {
                for (group, h) in groups {
                    if old_groups.get(group) != Some(h) {
                        write_group(&tx, group, data, &self.preserved_secrets)?;
                        writes += 1;
                    }
                }
            }
            let mut saved_entries = Vec::with_capacity(updates.len());
            {
                let mut upd_counts = tx.prepare_cached("UPDATE series SET chapter_count = ?2, unread_count = ?3 WHERE id = ?1")?;
                for (pos, key, new_h, s) in &updates {
                    let old = old_series.get(key);
                    let (series_id, row_changed) = write_series_delta(&tx, key, *pos, s, new_h, old)?;
                    if row_changed {
                        writes += 1;
                    }
                    let ch_changed = s.chapters_loaded
                        && match old {
                            Some(o) => match o.chapters.as_ref() {
                                Some(old_ch) => !Arc::ptr_eq(old_ch, &s.chapters),
                                None => true,
                            },
                            None => !s.chapters.is_empty(),
                        };
                    if ch_changed {
                        write_chapters(&tx, series_id, &s.chapters)?;
                        upd_counts.execute(params![series_id, s.chapters.len() as i64, s.stats().unread as i64])?;
                        writes += 1;
                    }
                    let saved_ch = if s.chapters_loaded {
                        Some(s.chapters.clone())
                    } else {
                        old.and_then(|o| o.chapters.clone())
                    };
                    saved_entries.push((key.clone(), Saved { id: series_id, pos: *pos, hashes: *new_h, chapters: saved_ch }));
                }
            }
            tx.commit()?;
            Ok((writes, saved_entries))
        })();
        self.series = old_series;
        match res {
            Ok((writes, saved_entries)) => {
                if let (Some(data), Some(groups)) = (meta, &groups) {
                    prune_preserved_secrets(&mut self.preserved_secrets, data, groups.iter().map(|(g, _)| *g));
                    self.groups = groups.iter().copied().collect();
                } else {
                    self.groups = old_groups;
                }
                for (k, v) in saved_entries {
                    self.series.insert(k, v);
                }
                Ok(writes)
            }
            Err(e) => {
                self.groups = old_groups;
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_read_event(&mut self, source: &str, url: &str, chapter_url: &str, chapter_name: &str, page: usize, pages: usize, at: i64) -> Res<()> {
        let conn = self.open()?;
        // Collapse consecutive updates to the same chapter on the same day into one log row.
        let latest: Option<(i64, String, String, String, i64)> = conn
            .query_row(
                "SELECT id, source, url, chapter_url, at FROM read_events ORDER BY at DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .ok();
        let day = crate::manga::ymd(at);
        match latest {
            Some((id, ls, lu, lc, lat)) if ls == source && lu == url && lc == chapter_url && crate::manga::ymd(lat) == day => {
                conn.execute(
                    "UPDATE read_events SET chapter_name = ?1, page = ?2, pages = ?3, at = ?4 WHERE id = ?5",
                    params![chapter_name, page as i64, pages as i64, at, id],
                )?;
            }
            _ => {
                conn.execute(
                    "INSERT INTO read_events(source, url, chapter_url, chapter_name, page, pages, at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![source, url, chapter_url, chapter_name, page as i64, pages as i64, at],
                )?;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn read_events(&mut self, limit: usize) -> Res<Vec<ReadEvent>> {
        if !self.exists() {
            return Ok(vec![]);
        }
        let conn = self.open()?;
        read_events_conn(conn, limit)
    }

    pub fn read_events_by_ids(&mut self, ids: &[i64]) -> Res<Vec<ReadEvent>> {
        if ids.is_empty() || !self.exists() {
            return Ok(vec![]);
        }
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT id, source, url, chapter_url, chapter_name, page, pages, at FROM read_events WHERE id = ?1")?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match stmt.query_row(params![id], |r| {
                Ok(ReadEvent {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    url: r.get(2)?,
                    chapter_url: r.get(3)?,
                    chapter_name: r.get(4)?,
                    page: r.get::<_, i64>(5)?.max(0) as usize,
                    pages: r.get::<_, i64>(6)?.max(0) as usize,
                    at: r.get(7)?,
                })
            }) {
                Ok(ev) => out.push(ev),
                Err(rusqlite::Error::QueryReturnedNoRows) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(out)
    }

    pub fn all_read_events(&mut self) -> Res<Vec<ReadEvent>> {
        if !self.exists() {
            return Ok(vec![]);
        }
        let conn = self.open()?;
        let rows = conn
            .prepare("SELECT id, source, url, chapter_url, chapter_name, page, pages, at FROM read_events ORDER BY at DESC")?
            .query_map([], |r| {
                Ok(ReadEvent {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    url: r.get(2)?,
                    chapter_url: r.get(3)?,
                    chapter_name: r.get(4)?,
                    page: r.get::<_, i64>(5)?.max(0) as usize,
                    pages: r.get::<_, i64>(6)?.max(0) as usize,
                    at: r.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn restore_read_events(&mut self, events: &[ReadEvent]) -> Res<()> {
        if events.is_empty() {
            return Ok(());
        }
        let tx = self.open()?.transaction()?;
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO read_events(id, source, url, chapter_url, chapter_name, page, pages, at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for e in events {
                ins.execute(params![e.id, e.source, e.url, e.chapter_url, e.chapter_name, e.page as i64, e.pages as i64, e.at])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_read_events(&mut self, ids: &[i64]) -> Res<()> {
        if ids.is_empty() || !self.exists() { return Ok(()) }
        let tx = self.open()?.transaction()?;
        {
            let mut delete = tx.prepare("DELETE FROM read_events WHERE id = ?1")?;
            for id in ids {
                delete.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clear_read_events(&mut self) -> Res<()> {
        if !self.exists() {
            return Ok(());
        }
        self.open()?.execute("DELETE FROM read_events", [])?;
        Ok(())
    }

    pub fn record_session(&mut self, day: &str, series_key: &str, seconds: u64, pages: u64, chapters: u64) -> Res<()> {
        let conn = self.open()?;
        conn.execute(
            "INSERT INTO reading_sessions(day, series_key, seconds, pages, chapters) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(day, series_key) DO UPDATE SET seconds = seconds + excluded.seconds, pages = pages + excluded.pages, chapters = chapters + excluded.chapters",
            params![day, series_key, seconds as i64, pages as i64, chapters as i64],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn session_stats(&mut self) -> Res<Vec<SessionStat>> {
        if !self.exists() {
            return Ok(vec![]);
        }
        let conn = self.open()?;
        session_stats_conn(conn)
    }

    pub fn load_overrides(&mut self) -> Res<HashMap<(String, String), SeriesOverride>> {
        if !self.exists() {
            return Ok(HashMap::new());
        }
        let conn = self.open()?;
        let mut out = HashMap::new();
        let mut stmt = conn.prepare("SELECT key, title, author, artist, description, genre, status, cover_path, notes FROM series_overrides")?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                SeriesOverride {
                    title: r.get(1)?,
                    author: r.get(2)?,
                    artist: r.get(3)?,
                    description: r.get(4)?,
                    genre: r.get(5)?,
                    status: r.get(6)?,
                    cover_path: r.get(7)?,
                    notes: r.get(8)?,
                },
            ))
        })? {
            let (k, ov) = row?;
            if let Some((src, url)) = k.split_once('\u{1}') {
                out.insert((src.to_string(), url.to_string()), ov);
            }
        }
        Ok(out)
    }

    pub fn set_override(&mut self, key: &str, ov: &SeriesOverride) -> Res<()> {
        let conn = self.open()?;
        if ov.is_empty() {
            conn.execute("DELETE FROM series_overrides WHERE key = ?1", params![key])?;
        } else {
            conn.execute(
                "INSERT INTO series_overrides(key, title, author, artist, description, genre, status, cover_path, notes)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(key) DO UPDATE SET title = excluded.title, author = excluded.author, artist = excluded.artist,
                    description = excluded.description, genre = excluded.genre, status = excluded.status, cover_path = excluded.cover_path, notes = excluded.notes",
                params![key, ov.title, ov.author, ov.artist, ov.description, ov.genre, ov.status, ov.cover_path, ov.notes],
            )?;
        }
        Ok(())
    }

    pub fn load_saved_searches(&mut self) -> Res<Vec<SavedSearch>> {
        if !self.exists() {
            return Ok(vec![]);
        }
        let conn = self.open()?;
        let rows = conn
            .prepare("SELECT id, source, name, query, filters_json, created_at FROM saved_searches ORDER BY created_at DESC, id DESC")?
            .query_map([], |r| {
                Ok(SavedSearch {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    name: r.get(2)?,
                    query: r.get(3)?,
                    filters_json: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn add_saved_search(&mut self, source: &str, name: &str, query: &str, filters_json: &str, created_at: i64) -> Res<i64> {
        let conn = self.open()?;
        conn.execute(
            "INSERT INTO saved_searches(source, name, query, filters_json, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![source, name, query, filters_json, created_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn remove_saved_search(&mut self, id: i64) -> Res<()> {
        if !self.exists() {
            return Ok(());
        }
        self.open()?.execute("DELETE FROM saved_searches WHERE id = ?1", params![id])?;
        Ok(())
    }
}

fn prune_preserved_secrets<'a>(preserved: &mut HashMap<String, String>, d: &Data, groups: impl IntoIterator<Item = &'a str>) {
    for group in groups {
        match group {
            "settings" => {
                for (field, val) in [
                    ("webdav_pass", d.prefs.webdav_pass.as_str()),
                    ("cbz_password", d.prefs.cbz_password.as_str()),
                    ("gdrive_token", d.prefs.gdrive_token.as_str()),
                    ("self_hosted_key", d.prefs.self_hosted_key.as_str()),
                    ("mangadex_refresh_token", d.prefs.mangadex_refresh_token.as_str()),
                    ("proxy_url", d.prefs.proxy_url.as_str()),
                    ("sync.key", d.sync.key.as_str()),
                ] {
                    if !val.is_empty() {
                        preserved.remove(field);
                    }
                }
                for (field, current, default) in [
                    (
                        "json:library_options",
                        serde_json::to_string(&d.prefs.library_options).ok(),
                        serde_json::to_string(&crate::store::LibraryOptions::default()).ok(),
                    ),
                    (
                        "json:auto_delete_excluded_cats",
                        serde_json::to_string(&d.prefs.auto_delete_excluded_cats).ok(),
                        Some("[]".to_string()),
                    ),
                    (
                        "json:reader_hidden_buttons",
                        serde_json::to_string(&d.prefs.reader_hidden_buttons).ok(),
                        Some("[]".to_string()),
                    ),
                    (
                        "json:trusted_extensions",
                        serde_json::to_string(&d.prefs.trusted_extensions).ok(),
                        Some("[]".to_string()),
                    ),
                ] {
                    if current.is_some() && current != default {
                        preserved.remove(field);
                    }
                }
            }
            "trackers" => {
                for (id, l) in &d.trackers {
                    if !l.access.is_empty() {
                        preserved.remove(&format!("tracker:{id}:access"));
                    }
                    if !l.refresh.is_empty() {
                        preserved.remove(&format!("tracker:{id}:refresh"));
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Progress, Series};
    use super::*;
    use serde_json::json;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nano-db-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn series(url: &str, chapters: usize) -> Series {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": url, "title": url }));
        s.chapters = Arc::new((0..chapters).rev().map(|i| json!({ "url": format!("{url}/c{i}"), "name": format!("Ch.{i}") })).collect());
        s
    }

    fn data() -> Data {
        let mut d = Data::default();
        let mut a = series("/a", 5);
        a.in_library = true;
        a.progress = Some(Progress { chapter_url: "/a/c1".into(), chapter_name: "Ch.1".into(), page: 2, pages: 9, at: 100 });
        a.marks.insert("/a/c0".into(), true);
        d.series = vec![a, series("/b", 3), series("", 0), series("", 2)];
        d.zoom = Some(1.5);
        d
    }

    /// Every struct is spelled out with no `..Default::default()`, so adding a field to any of them stops this compiling until it is given a value here.
    /// Every value differs from its default, so the round trip fails for a field this file doesn't save.
    fn full() -> Data {
        use crate::{downloads::Format, extensions::Repo, store::{Nsfw, Prefs}, sync::{Config, Meta, Snapshot}, track::Login};
        let track = |n: i64| Track { tracker: n, library_id: n + 1, media_id: n + 2, url: format!("/t{n}"), title: format!("T{n}"), last_read: 1.5, total: n + 3, score: 7.5, status: n + 4, started: n + 5, finished: n + 6, private: true };
        let snapshot = |n: i64| Snapshot {
            in_library: true,
            progress: Some((format!("/s{n}/c1"), n as usize + 2, n + 300)),
            marks: [(format!("/s{n}/c1"), true), (format!("/s{n}/c2"), false)].into(),
            bookmarks: [format!("/s{n}/c3")].into(),
            categories: vec![n + 1, n + 2],
            category_orders: vec![n, n + 1],
            tracks: vec![track(n)],
        };
        let series = Series {
            source: "9".into(),
            source_name: "Source".into(),
            manga: json!({ "url": "/full", "title": "Full", "extra": { "nested": [1, 2] } }),
            in_library: true,
            added_at: 11,
            chapters: Arc::new(vec![json!({ "url": "/full/c1", "name": "Ch.1", "scanlator": "Group" })]),
            progress: Some(Progress { chapter_url: "/full/c1".into(), chapter_name: "Ch.1".into(), page: 4, pages: 20, at: 12 }),
            hidden_scanlators: vec!["Group".into(), "Other".into()],
            scanlators_chosen: true,
            sync: Some(Meta { sent: snapshot(10) }),
            sync1: Some(Meta { sent: snapshot(20) }),
            marks: [("/full/c1".to_string(), true), ("/full/c2".to_string(), false)].into(),
            bookmarks: ["/full/c1".to_string(), "/full/c2".to_string()].into(),
            categories: vec![2],
            tracks: vec![track(1), track(2)],
            independent_chapters: false,
            history_cleared_at: 13,
            chapter_progress: [("/full/c1".to_string(), ChapterProgress { page: 4, pages: 20 })].into(),
            reader: Some(ReaderPrefs { mode: "rtl".into(), double_page: Some(true), shift_pages: Some(false), page_gap: Some(8), bg: "black".into(), scale: "width".into(), column_w: Some(1100), crop_borders: Some(true), split_wide: Some(true), side_padding: Some(10), warm_strength: Some(40), page_layout: "auto".into(), rotate_wide: Some(true) }),
            chapter_count: 1,
            unread_count: 0,
            chapters_loaded: true,
        };
        Data {
            series: vec![series],
            languages: [("1".to_string(), vec!["en".to_string(), "ja".to_string()]), ("2".to_string(), vec![])].into(),
            sites: [("3".to_string(), vec!["a.example".to_string()]), ("4".to_string(), vec![])].into(),
            zoom: Some(1.25),
            solver_url: "http://solver".into(),
            page_cache_mb: Some(512),
            prefs: Prefs {
                incognito: false,
                host_heap_mb: Some(2048),
                vertical_reader: true,
                right_to_left: true,
                double_page: true,
                shift_pages: true,
                page_gap: 16,
                sidebar_collapsed: true,
                auto_download: true,
                fonts: [("ui".to_string(), "Inter".to_string())].into(),
                reader_fullscreen: true,
                chapters_oldest_first: true,
                hide_cover_hero: true,
                updates_off: true,
                migrate_skip_chapters: true,
                migrate_skip_categories: true,
                migrate_delete_downloads: true,
                last_update_check: 14,
                dismissed_update: "0.9.9".into(),
                source_order: vec!["2".into(), "1".into()],
                pinned: vec!["p.two".into(), "p.one".into()],
                download_dir: "/dl".into(),
                start_on: "history".into(),
                download_format: Format::Cbz,
                download_badge: true,
                nsfw: Nsfw { all: true, mixed: true, library: true, updates: true, history: true, downloaded: true, sources: true, extensions: true },
                nsfw_sources: vec!["5".into(), "6".into()],
                mixed_sources: vec!["7".into()],
                nsfw_categories: vec![2],
                theme: "catppuccin-mocha".into(),
                accent: "violet".into(),
                adaptive_accent: true,
                library_filter: "unread".into(),
                library_sort: "title".into(),
                library_reversed: true,
                library_display: "compact".into(),
                library_card_size: "large".into(),
                category_tabs: true,
                default_category: Some(2),
                hidden_categories: vec![2],
                show_source_badge: true,
                history_list: true,
                reader_bg: "auto".into(),
                reader_scale: "width".into(),
                reader_column_w: 1100,
                reader_hud: true,
                reader_brightness: 85,
                reader_tint: "warm".into(),
                reader_tap_zones: "kindle".into(),
                auto_scroll_speed: 110,
                updates_view: "grouped".into(),
                hide_unread_badge: true,
                show_lang_badge: true,
                show_status_badge: true,
                reader_crop_borders: true,
                reader_split_wide: true,
                reader_keep_zoom: true,
                reader_zoom_start: "top".into(),
                reader_preload: 5,
                reader_mark_read_pct: 90,
                reader_side_padding: 10,
                reader_disable_vertical_zoom: true,
                reader_warm_strength: 40,
                reader_skip_read: true,
                reader_skip_duplicates: true,
                skip_fetch_metadata: true,
                skip_fetch_chapters: true,
                smart_updates: true,
                aggressive_pages: true,
                split_tall: true,
                auto_webtoon: true,
                chapter_numbers: true,
                show_excluded_updates: true,
                download_ahead: 3,
                chapter_filter: "Unread".into(),
                library_options: crate::store::LibraryOptions {
                    group: "Sources".into(),
                    separate_views: true,
                    categories: [(42, crate::store::CategoryView { sort: "total".into(), ..Default::default() })].into(),
                    times: [("key".into(), crate::store::FetchTimes { checked: 24, fetched: 12 })].into(),
                    recent_sources: vec!["source".into()],
                    ..Default::default()
                },
                mark_duplicates_read: true,
                hide_library_feed: true,
                hide_library_browse: true,
                reader_skip_filtered: true,
                auto_delete_read: true,
                auto_delete_keep_bookmarked: true,
                pure_black: true,
                relative_timestamps: true,
                date_format: "dmy".into(),
                custom_user_agent: "KuroYomi/1.0".into(),
                auto_delete_on_manual_mark: true,
                auto_delete_excluded_cats: vec![2, 5],
                reader_hidden_buttons: vec!["bookmark".into()],
                preserve_position_on_read: true,
                track_on_mark_read: true,
                track_two_way_sync: true,
                discord_rpc: true,
                discord_client_id: "12345".into(),
                tag_sort_tags: "Action, Manhwa".into(),
                show_empty_categories: true,
                reader_smart_scale: true,
                reader_invert_double: true,
                reader_center_margin: 16,
                reader_show_tap_zones: true,
                time_format: "12h".into(),
                hide_updates_nav: true,
                hide_history_nav: true,
                hide_feed_nav: true,
                allow_unredacted_logs: true,
                webdav_url: "https://dav.example.com".into(),
                webdav_user: "u".into(),
                webdav_pass: "p".into(),
                download_concurrency: 4,
                auto_backup_hours: 24,
                auto_backup_count: 7,
                auto_backup_dir: "/bk".into(),
                last_auto_backup: 18,
                auto_update_hours: 12,
                last_library_update: 19,
                update_skip_completed: true,
                update_skip_with_unread: true,
                update_skip_not_started: true,
                local_dir: "/local".into(),
                scanlator_display: "title".into(),
                auto_link_tracker: true,
                privacy_pin_hash: "abc".into(),
                custom_themes_json: "[{\"id\":\"c\"}]".into(),
                reader_page_layout: "auto".into(),
                reader_rotate_wide: true,
                reader_disable_zoom_in: true,
                reader_disable_zoom_out: true,
                reader_tap_invert: true,
                reader_tap_smaller: true,
                reader_vertical_tap_zones: "kindle".into(),
                reader_always_transition: true,
                reader_force_horizontal_seekbar: true,
                download_page_concurrency: 3,
                download_skip_queue_retry: true,
                download_group_by_source: true,
                auto_delete_on_remove: true,
                trusted_extensions: vec!["eu.kanade.tachiyomi.extension.en.localtest".into()],
                history_panorama: true,
                app_lock_enabled: true,
                app_lock_idle_mins: 15,
                app_lock_hello: true,
                cbz_password: "secret-cbz-pw".into(),
                gdrive_token: "secret-gdrive-tok".into(),
                webdav_auto_sync: true,
                webdav_last_sync: 99,
                self_hosted_kind: "kavita".into(),
                self_hosted_url: "https://kavita.example.com".into(),
                self_hosted_user: "reader".into(),
                self_hosted_key: "secret-sh-key".into(),
                doh_provider: "cloudflare".into(),
                doh_url: "https://dns.example.com/dns-query".into(),
                proxy_url: "socks5h://proxy.example.com:1080".into(),
                use_native_certs: true,
                allow_insecure_http: true,
                data_saver: true,
                data_saver_quality: 70,
                data_saver_proxy: "https://wsrv.nl/".into(),
                log_level: "debug".into(),
                mangadex_refresh_token: "secret-md-rt".into(),
                ocr_lang: "ja".into(),
                app_icon_mode: "light".into(),
                app_icon_shape: "glyph".into(),
                app_icon_glyph: "kuro".into(),
                app_icon_fixed_accent: true,
            },
            sync: Config { host: "http://sync".into(), key: "k".into(), device_id: "d".into(), cursor: 15, v1_etag: "e".into() },
            repos: vec![Repo { url: "https://r.example/index.json".into(), name: "R".into(), key: "ab".repeat(32) }],
            categories: vec![Category { id: 2, name: "Reading".into(), order: 1, flags: 2, uid: 3, version: 4, modified: 5 }],
            categories_changed: true,
            deleted_categories: vec!["Old".into(), "Older".into()],
            deleted_category_uids: vec![7, 8],
            trackers: [(1, Login { access: "a".into(), refresh: "r".into(), expires: 16, user: "u".into(), user_id: 17, score_format: "POINT_100".into() })].into(),
        }
    }

    #[test]
    fn every_field_survives_a_round_trip() {
        let path = dir("full").join("library.db");
        let d = full();
        Db::new(path.clone()).save(d.clone()).unwrap();
        let back = Db::new(path.clone()).load().unwrap().unwrap();
        assert_eq!(json_of(&back), json_of(&d), "a field was not saved, add it to db.rs");
        // And once more through a library that was already loaded, which saves nothing it didn't change.
        let mut db = Db::new(path.clone());
        let loaded = db.load().unwrap().unwrap();
        assert_eq!(db.save(loaded).unwrap(), 0);

        #[cfg(windows)]
        {
            let raw_bytes = std::fs::read(&path).unwrap();
            let raw_lossy = String::from_utf8_lossy(&raw_bytes);
            assert!(!raw_lossy.contains("secret-cbz-pw"));
            assert!(!raw_lossy.contains("secret-gdrive-tok"));
            assert!(!raw_lossy.contains("secret-sh-key"));
            assert!(!raw_lossy.contains("secret-md-rt"));
            let conn = Connection::open(&path).unwrap();
            let stored_key: String = conn.query_row("SELECT value FROM settings WHERE key = 'sync.key'", [], |r| r.get(0)).unwrap();
            assert!(stored_key.starts_with("dpapi:"));
            let stored_tr: String = conn.query_row("SELECT access FROM trackers LIMIT 1", [], |r| r.get(0)).unwrap();
            assert!(stored_tr.starts_with("dpapi:"));
        }
    }

    fn json_of(d: &Data) -> Value {
        serde_json::to_value(d).unwrap()
    }

    #[test]
    fn everything_survives_a_round_trip_including_repeated_keys() {
        let path = dir("round").join("library.db");
        let d = data();
        Db::new(path.clone()).save(d.clone()).unwrap();
        let back = Db::new(path).load().unwrap().unwrap();
        assert_eq!(json_of(&back), json_of(&d));
        assert_eq!(back.series.len(), 4);
        assert_eq!(back.series[3].chapters.len(), 2);
    }

    #[test]
    fn a_save_writes_only_what_changed() {
        let path = dir("incremental").join("library.db");
        let mut db = Db::new(path.clone());
        let d = data();
        assert!(db.save(d.clone()).unwrap() > 0);
        assert_eq!(db.save(d.clone()).unwrap(), 0, "nothing changed");

        // A reload must not look changed either.
        let mut db = Db::new(path);
        let mut d = db.load().unwrap().unwrap();
        assert_eq!(db.save(d.clone()).unwrap(), 0, "a loaded library saves nothing");

        // Reading on rewrites one small row and leaves the chapter list alone.
        d.series[0].progress.as_mut().unwrap().page = 3;
        assert_eq!(db.save(d.clone()).unwrap(), 1);

        // A new chapter list writes that list, and the row only if the series itself changed.
        d.series[1].chapters = Arc::new(vec![json!({ "url": "/b/c9" })]);
        assert_eq!(db.save(d.clone()).unwrap(), 1);

        // A setting is one row too.
        d.zoom = Some(2.0);
        assert_eq!(db.save(d.clone()).unwrap(), 1);

        // Removing a series removes its row and its chapters.
        d.series.remove(1);
        assert_eq!(db.save(d.clone()).unwrap(), 1 + 2, "the row, then the two series after it move up");
        let back = Db::new(db.path.clone()).load().unwrap().unwrap();
        assert_eq!(json_of(&back), json_of(&d));
    }

    #[test]
    fn moving_a_series_only_updates_its_position() {
        let path = dir("order").join("library.db");
        let mut db = Db::new(path.clone());
        let mut d = data();
        db.save(d.clone()).unwrap();
        d.series.swap(0, 1);
        assert_eq!(db.save(d.clone()).unwrap(), 2);
        let back = Db::new(path).load().unwrap().unwrap();
        assert_eq!(back.series[0].url(), "/b");
        assert_eq!(back.series[1].url(), "/a");
    }

    #[test]
    fn a_backup_reads_back_the_same_and_replaces_the_last_one() {
        let d = dir("backup");
        let (path, copy) = (d.join("library.db"), d.join("library.db.bak"));
        let mut db = Db::new(path.clone());
        let mut data = data();
        db.save(data.clone()).unwrap();
        backup(&path, &copy).unwrap();
        data.zoom = Some(3.0);
        db.save(data.clone()).unwrap();
        backup(&path, &copy).unwrap();
        let back = Db::new(copy).load().unwrap().unwrap();
        assert_eq!(json_of(&back), json_of(&data));
        assert!(!d.join("library.db.bak.new").exists());
    }

    /// A real layout 2 file, kept so a change to the tables that forgets its upgrade step fails here instead of for people who already have one.
    fn layout_2() -> PathBuf {
        let copy = dir("layout2").join("library.db");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/layout2.db"), &copy).unwrap();
        copy
    }

    #[test]
    fn a_layout_2_database_still_loads() {
        let path = layout_2();
        let mut db = Db::new(path.clone());
        let back = db.load().expect("add an upgrade step to MIGRATIONS for the change to the tables").unwrap();
        let mut expected = full();
        for s in &mut expected.series {
            if let Some(sync) = &mut s.sync {
                // Migration 3 drops orphaned kind=1,2 category orders instead of shifting them into unrelated IDs.
                sync.sent.categories.clear();
                sync.sent.category_orders.clear();
            }
            if let Some(sync1) = &mut s.sync1 {
                sync1.sent.categories.clear();
                sync1.sent.category_orders.clear();
            }
        }
        // Settings added since the file was written
        expected.prefs.pinned.clear();
        expected.deleted_category_uids.clear();
        expected.prefs.double_page = false;
        expected.prefs.shift_pages = false;
        expected.prefs.page_gap = 0;
        expected.prefs.hide_cover_hero = false;
        expected.prefs.start_on.clear();
        expected.prefs.download_badge = false;
        expected.prefs.theme.clear();
        expected.prefs.accent.clear();
        expected.prefs.adaptive_accent = false;
        expected.prefs.library_filter.clear();
        expected.prefs.library_sort.clear();
        expected.prefs.library_reversed = false;
        expected.prefs.library_display.clear();
        expected.prefs.library_card_size.clear();
        expected.prefs.category_tabs = false;
        expected.prefs.default_category = None;
        expected.prefs.hidden_categories.clear();
        expected.prefs.show_source_badge = false;
        expected.prefs.history_list = false;
        expected.prefs.reader_bg.clear();
        expected.prefs.reader_scale.clear();
        expected.prefs.reader_column_w = 0;
        expected.prefs.reader_hud = false;
        expected.prefs.reader_brightness = 0;
        expected.prefs.reader_tint.clear();
        expected.prefs.reader_tap_zones.clear();
        expected.prefs.auto_scroll_speed = 0;
        expected.prefs.updates_view.clear();
        expected.prefs.hide_unread_badge = false;
        expected.prefs.show_lang_badge = false;
        expected.prefs.show_status_badge = false;
        expected.prefs.reader_crop_borders = false;
        expected.prefs.reader_split_wide = false;
        expected.prefs.reader_keep_zoom = false;
        expected.prefs.reader_zoom_start.clear();
        expected.prefs.reader_preload = 0;
        expected.prefs.reader_mark_read_pct = 0;
        expected.prefs.reader_side_padding = 0;
        expected.prefs.reader_disable_vertical_zoom = false;
        expected.prefs.reader_warm_strength = 0;
        expected.prefs.reader_skip_read = false;
        expected.prefs.reader_skip_duplicates = false;
        expected.prefs.skip_fetch_metadata = Default::default();
        expected.prefs.skip_fetch_chapters = Default::default();
        expected.prefs.smart_updates = Default::default();
        expected.prefs.aggressive_pages = Default::default();
        expected.prefs.split_tall = Default::default();
        expected.prefs.auto_webtoon = Default::default();
        expected.prefs.chapter_numbers = Default::default();
        expected.prefs.show_excluded_updates = Default::default();
        expected.prefs.download_ahead = Default::default();
        expected.prefs.chapter_filter = Default::default();
        expected.prefs.library_options = Default::default();
        expected.prefs.mark_duplicates_read = false;
        expected.prefs.hide_library_feed = false;
        expected.prefs.hide_library_browse = false;
        expected.prefs.reader_skip_filtered = false;
        expected.prefs.auto_delete_read = false;
        expected.prefs.auto_delete_keep_bookmarked = false;
        expected.prefs.pure_black = false;
        expected.prefs.relative_timestamps = false;
        expected.prefs.date_format.clear();
        expected.prefs.custom_user_agent.clear();
        expected.prefs.auto_delete_on_manual_mark = false;
        expected.prefs.auto_delete_excluded_cats.clear();
        expected.prefs.reader_hidden_buttons.clear();
        expected.prefs.preserve_position_on_read = false;
        expected.prefs.track_on_mark_read = false;
        expected.prefs.track_two_way_sync = false;
        expected.prefs.discord_rpc = false;
        expected.prefs.discord_client_id.clear();
        expected.prefs.tag_sort_tags.clear();
        expected.prefs.show_empty_categories = false;
        expected.prefs.reader_smart_scale = false;
        expected.prefs.reader_invert_double = false;
        expected.prefs.reader_center_margin = 0;
        expected.prefs.reader_show_tap_zones = false;
        expected.prefs.time_format.clear();
        expected.prefs.hide_updates_nav = false;
        expected.prefs.hide_history_nav = false;
        expected.prefs.hide_feed_nav = false;
        expected.prefs.allow_unredacted_logs = false;
        expected.prefs.webdav_url.clear();
        expected.prefs.webdav_user.clear();
        expected.prefs.webdav_pass.clear();
        expected.prefs.download_concurrency = 0;
        expected.prefs.auto_backup_hours = 0;
        expected.prefs.auto_backup_count = 0;
        expected.prefs.auto_backup_dir.clear();
        expected.prefs.last_auto_backup = 0;
        expected.prefs.auto_update_hours = 0;
        expected.prefs.last_library_update = 0;
        expected.prefs.update_skip_completed = false;
        expected.prefs.update_skip_with_unread = false;
        expected.prefs.update_skip_not_started = false;
        expected.prefs.local_dir.clear();
        expected.prefs.scanlator_display.clear();
        expected.prefs.auto_link_tracker = false;
        expected.prefs.privacy_pin_hash.clear();
        expected.prefs.custom_themes_json.clear();
        expected.prefs.reader_page_layout.clear();
        expected.prefs.reader_rotate_wide = false;
        expected.prefs.reader_disable_zoom_in = false;
        expected.prefs.reader_disable_zoom_out = false;
        expected.prefs.reader_tap_invert = false;
        expected.prefs.reader_tap_smaller = false;
        expected.prefs.reader_vertical_tap_zones.clear();
        expected.prefs.reader_always_transition = false;
        expected.prefs.reader_force_horizontal_seekbar = false;
        expected.prefs.download_page_concurrency = 0;
        expected.prefs.download_skip_queue_retry = false;
        expected.prefs.download_group_by_source = false;
        expected.prefs.auto_delete_on_remove = false;
        expected.prefs.trusted_extensions.clear();
        expected.prefs.history_panorama = false;
        expected.prefs.app_lock_enabled = false;
        expected.prefs.app_lock_idle_mins = 0;
        expected.prefs.app_lock_hello = false;
        expected.prefs.cbz_password.clear();
        expected.prefs.gdrive_token.clear();
        expected.prefs.webdav_auto_sync = false;
        expected.prefs.webdav_last_sync = 0;
        expected.prefs.self_hosted_kind.clear();
        expected.prefs.self_hosted_url.clear();
        expected.prefs.self_hosted_user.clear();
        expected.prefs.self_hosted_key.clear();
        expected.prefs.doh_provider.clear();
        expected.prefs.doh_url.clear();
        expected.prefs.proxy_url.clear();
        expected.prefs.use_native_certs = false;
        expected.prefs.allow_insecure_http = false;
        expected.prefs.data_saver = false;
        expected.prefs.data_saver_quality = 0;
        expected.prefs.data_saver_proxy.clear();
        expected.prefs.log_level.clear();
        expected.prefs.mangadex_refresh_token.clear();
        expected.prefs.ocr_lang.clear();
        expected.prefs.app_icon_mode.clear();
        expected.prefs.app_icon_shape.clear();
        expected.prefs.app_icon_glyph.clear();
        expected.prefs.app_icon_fixed_accent = false;
        expected.series[0].reader = None;
        expected.categories[0].modified = 0;
        (expected.prefs.migrate_skip_chapters, expected.prefs.migrate_skip_categories, expected.prefs.migrate_delete_downloads) = (false, false, false);
        for l in expected.trackers.values_mut() {
            l.score_format.clear();
        }
        let s = &mut expected.series[0];
        s.chapter_progress.clear();
        if let Some(p) = &s.progress {
            s.chapter_progress.insert(p.chapter_url.clone(), ChapterProgress { page: p.page, pages: p.pages });
        }
        assert_eq!(json_of(&back), json_of(&expected), "layout 2 holds the library full() built then, update this if full() grew a field the old file can't have");
        assert_eq!(db.save(back).unwrap(), 0, "a loaded library saves nothing");
        let version: i64 = Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, LATEST, "the file is marked as upgraded");
    }

    /// Run once to make testdata/layout2.db again. Don't, unless layout 2 itself changes: its point is to be the old file.
    #[test]
    #[ignore]
    fn write_the_layout_2_fixture() {
        let (src, out) = (dir("fixture").join("library.db"), concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/layout2.db"));
        Db::new(src.clone()).save(full()).unwrap();
        let _ = std::fs::remove_file(out);
        Connection::open(&src).unwrap().execute("VACUUM INTO ?1", params![out]).unwrap();
    }

    #[test]
    fn an_older_layout_is_upgraded_in_place_without_losing_anything() {
        let path = dir("upgrade").join("library.db");
        Db::new(path.clone()).save(full()).unwrap();
        let steps = ["ALTER TABLE series ADD COLUMN note TEXT NOT NULL DEFAULT 'none'", "CREATE INDEX series_source ON series(source)"];
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", FIRST).unwrap();
        prepare(&mut conn, None, &steps).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, FIRST + 2);
        let note: String = conn.query_row("SELECT note FROM series", [], |r| r.get(0)).unwrap();
        assert_eq!(note, "none", "old rows get the default");
        assert_eq!(conn.query_row("SELECT count(*) FROM marks", [], |r| r.get::<_, i64>(0)).unwrap(), 6, "the other tables are untouched");
        prepare(&mut conn, None, &steps).unwrap();
        let again: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(again, FIRST + 2, "a second launch runs nothing");
    }

    #[test]
    fn a_step_that_fails_changes_nothing() {
        let path = dir("failing").join("library.db");
        Db::new(path.clone()).save(full()).unwrap();
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", FIRST).unwrap();
        let steps = ["ALTER TABLE series ADD COLUMN half TEXT; ALTER TABLE nothing_here ADD COLUMN x TEXT"];
        assert!(prepare(&mut conn, None, &steps).is_err());
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, FIRST, "still the old layout");
        assert!(conn.query_row("SELECT half FROM series", [], |r| r.get::<_, String>(0)).is_err(), "and the first half of the step was undone");
    }

    #[test]
    fn a_file_from_another_nano_is_refused() {
        let path = dir("other").join("library.db");
        Db::new(path.clone()).save(full()).unwrap();
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", FIRST + 5).unwrap();
        assert!(prepare(&mut conn, None, &[]).is_err(), "newer than this Nano knows");
        conn.pragma_update(None, "user_version", 0).unwrap();
        assert!(prepare(&mut conn, None, &[]).is_err(), "the unnumbered layout from before layout 2");
    }

    #[test]
    fn no_database_means_nothing_to_load() {
        assert!(Db::new(dir("none").join("library.db")).load().unwrap().is_none());
    }

    #[test]
    fn local_tables_round_trip_cleanly() {
        let path = dir("local_tables").join("library.db");
        let mut db = Db::new(path);
        db.save(data()).unwrap();
        let t0 = 1_763_337_600_000i64;
        db.record_read_event("1", "/a", "/a/c1", "Ch.1", 0, 10, t0).unwrap();
        db.record_read_event("1", "/a", "/a/c1", "Ch.1", 4, 10, t0 + 1000).unwrap();
        db.record_read_event("1", "/a", "/a/c2", "Ch.2", 1, 12, t0 + 2000).unwrap();
        let events = db.read_events(10).unwrap();
        assert_eq!(events.len(), 2, "same chapter same day collapses");
        assert_eq!(events[0].chapter_name, "Ch.2");
        assert_eq!(events[1].page, 4);
        db.record_read_event("2", "/b", "/b/c1", "Ch.1", 1, 10, t0 + 3000).unwrap();
        let newest = db.read_events(1).unwrap()[0].id;
        db.delete_read_events(&[events[0].id, newest]).unwrap();
        assert_eq!(db.read_events(10).unwrap()[0].id, events[1].id);
        assert_eq!(db.read_events(10).unwrap().len(), 1);
        let snap = db.all_read_events().unwrap();
        assert_eq!(snap.len(), 1);
        db.clear_read_events().unwrap();
        assert!(db.read_events(10).unwrap().is_empty());
        db.restore_read_events(&snap).unwrap();
        assert_eq!(db.read_events(10).unwrap().len(), 1);
        assert_eq!(db.read_events(10).unwrap()[0].id, events[1].id);
        let by_id = db.read_events_by_ids(&[events[1].id]).unwrap();
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].chapter_url, events[1].chapter_url);

        db.record_session("2026-12-22", "1\u{1}/a", 120, 15, 1).unwrap();
        db.record_session("2026-12-22", "1\u{1}/a", 60, 5, 0).unwrap();
        let stats = db.session_stats().unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!((stats[0].seconds, stats[0].pages, stats[0].chapters), (180, 20, 1));

        let ov = SeriesOverride { title: "Custom".into(), author: "A".into(), notes: "Good".into(), ..Default::default() };
        db.set_override("1\u{1}/a", &ov).unwrap();
        assert_eq!(db.load_overrides().unwrap().get(&("1".into(), "/a".into())), Some(&ov));
        db.set_override("1\u{1}/a", &SeriesOverride::default()).unwrap();
        assert!(db.load_overrides().unwrap().is_empty());

        let sid = db.add_saved_search("1", "Action", "hero", "[]", t0).unwrap();
        let saved = db.load_saved_searches().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "Action");
        db.remove_saved_search(sid).unwrap();
        assert!(db.load_saved_searches().unwrap().is_empty());
    }

    #[test]
    fn undecryptable_secrets_are_preserved_across_saves_until_replaced() {
        let path = dir("preserve-secrets").join("library.db");
        let mut db = Db::new(path.clone());
        let data = Data::default();
        db.save(data).unwrap();
        let corrupt = "dpapi:!!!not-base64!!!";
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('webdav_pass', ?1)", params![corrupt]).unwrap();
            conn.execute(
                "INSERT INTO trackers(tracker, access, refresh, expires, user, user_id, score_format) VALUES(1, ?1, '', 0, 'u', '1', '')",
                params![corrupt],
            )
            .unwrap();
        }
        let mut loaded = db.load().unwrap().unwrap();
        assert_eq!(loaded.prefs.webdav_pass, "");
        assert_eq!(loaded.trackers.get(&1).unwrap().access, "");

        loaded.prefs.webdav_url = "https://dav.example/".into();
        loaded.trackers.get_mut(&1).unwrap().user = "u2".into();
        db.save_groups(&loaded).unwrap();

        let conn = Connection::open(&path).unwrap();
        let raw_pass: String = conn.query_row("SELECT value FROM settings WHERE key = 'webdav_pass'", [], |r| r.get(0)).unwrap();
        let raw_tok: String = conn.query_row("SELECT access FROM trackers WHERE tracker = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(raw_pass, corrupt);
        assert_eq!(raw_tok, corrupt);

        loaded.prefs.webdav_pass = "new-pass".into();
        db.save_groups(&loaded).unwrap();
        assert!(!db.preserved_secrets.contains_key("webdav_pass"));
        assert!(db.preserved_secrets.contains_key("tracker:1:access"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pragmas_indexes_constraints_and_pre_migration_backup_work() {
        let d = dir("l211-pragmas");
        let path = d.join("library.db");
        let mut db = Db::new(path.clone());
        db.save(full()).unwrap();
        let conn = db.open().unwrap();
        let busy: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
        let limit: i64 = conn.query_row("PRAGMA journal_size_limit", [], |r| r.get(0)).unwrap();
        let av: i64 = conn.query_row("PRAGMA auto_vacuum", [], |r| r.get(0)).unwrap();
        assert_eq!(busy, 5000);
        assert_eq!(limit, 67_108_864);
        assert_eq!(av, 2, "fresh DB uses INCREMENTAL auto_vacuum");
        for idx in [
            "categories_uid",
            "categories_name_nocase",
            "series_categories_category",
            "read_events_series_at",
            "reading_sessions_series",
            "saved_searches_source_at",
            "series_lib_source",
            "series_read_at",
        ] {
            let found: i64 = conn
                .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = ?1", [idx], |r| r.get(0))
                .unwrap();
            assert_eq!(found, 1, "missing index {idx}");
        }
        let fk: (String, String, String, String) = conn
            .prepare("SELECT \"table\", \"from\", \"to\", on_delete FROM pragma_foreign_key_list('series_categories')")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .into_iter()
            .find(|r| r.0 == "categories")
            .expect("missing FK to categories");
        assert_eq!(fk, ("categories".into(), "category".into(), "id".into(), "CASCADE".into()));
        // Duplicate uid = 0 allowed; duplicate non-zero uid and case-insensitive duplicate name rejected.
        conn.execute("INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(10, 10, 'Alpha', 10, 0, 0, 0, 0)", []).unwrap();
        conn.execute("INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(11, 11, 'Beta', 11, 0, 0, 0, 0)", []).unwrap();
        assert!(conn.execute("INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(12, 12, 'alpha', 12, 0, 99, 0, 0)", []).is_err());
        assert!(conn.execute("INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(13, 13, 'Gamma', 13, 0, 3, 0, 0)", []).is_err());
        // Orphan kind=0 rejected by FK.
        let sid: i64 = conn.query_row("SELECT id FROM series WHERE key = '9\u{1}/full'", [], |r| r.get(0)).unwrap();
        assert!(conn.execute("INSERT INTO series_categories(series_id, kind, pos, category) VALUES(?1, 0, 9, 999)", [sid]).is_err());
        db.checkpoint_and_close();

        // Category reorder/swap/rename keeps series_categories intact; deleting a category cascades only that category.
        let mut db = Db::new(path.clone());
        let mut loaded = db.load().unwrap().unwrap();
        loaded.categories.push(Category { id: 20, name: "SwapA".into(), order: 20, flags: 0, uid: 200, version: 1, modified: 0 });
        loaded.categories.push(Category { id: 21, name: "SwapB".into(), order: 21, flags: 0, uid: 201, version: 1, modified: 0 });
        loaded.series[0].categories = vec![2, 20];
        db.save(loaded.clone()).unwrap();
        loaded.categories.swap(0, 1);
        let (a_idx, b_idx) = (
            loaded.categories.iter().position(|c| c.id == 20).unwrap(),
            loaded.categories.iter().position(|c| c.id == 21).unwrap(),
        );
        loaded.categories[a_idx].name = "SwapB".into();
        loaded.categories[b_idx].name = "SwapA".into();
        loaded.categories[a_idx].order = 21;
        loaded.categories[b_idx].order = 20;
        loaded.categories[a_idx].uid = 201;
        loaded.categories[b_idx].uid = 200;
        db.save_groups(&loaded).unwrap();
        let back = Db::new(path.clone()).load().unwrap().unwrap();
        assert_eq!(back.series[0].categories, vec![2, 20], "category swap/rename must not cascade-wipe memberships");
        // Verify sent_categories kept non-existent remote category IDs from sync snapshots.
        assert_eq!(back.series[0].sync.as_ref().unwrap().sent.categories, vec![11, 12]);
        assert_eq!(back.series[0].sync1.as_ref().unwrap().sent.categories, vec![21, 22]);
        // Deleting a category removes its series_categories rows via FK cascade.
        let mut del_db = Db::new(path.clone());
        let mut del = del_db.load().unwrap().unwrap();
        del.categories.retain(|c| c.id != 20);
        del_db.save_groups(&del).unwrap();
        let remaining: Vec<i64> = del_db
            .open()
            .unwrap()
            .prepare("SELECT category FROM series_categories ORDER BY pos")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(remaining, vec![2]);

        // layout2 migration creates pre-migration snapshot backup and converts auto_vacuum to INCREMENTAL.
        let l2 = layout_2();
        let mut l2_db = Db::new(l2.clone());
        let _ = l2_db.load().unwrap().unwrap();
        assert!(l2.with_file_name("library.db.pre-v2.bak").is_file());
        let l2_av: i64 = l2_db.open().unwrap().query_row("PRAGMA auto_vacuum", [], |r| r.get(0)).unwrap();
        assert_eq!(l2_av, 2);

        // Startup quick_check rejects corrupt DB.
        let bad = dir("corrupt-open").join("library.db");
        std::fs::write(&bad, vec![0xBAu8; 4096]).unwrap();
        assert!(Db::new(bad).load().is_err());
    }

    #[test]
    fn layout_8_migrates_category_dups_orphans_and_merged_reader_prefs() {
        let path = dir("v8-migrate").join("library.db");
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "auto_vacuum", "NONE").unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value);
             CREATE TABLE setting_items (key TEXT NOT NULL, sub TEXT NOT NULL, pos INTEGER NOT NULL, value, PRIMARY KEY (key, sub, pos)) WITHOUT ROWID;
             CREATE TABLE fonts (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE repos (pos INTEGER PRIMARY KEY, url TEXT NOT NULL, name TEXT NOT NULL, key TEXT NOT NULL);
             CREATE TABLE categories (id INTEGER PRIMARY KEY, pos INTEGER NOT NULL UNIQUE, name TEXT NOT NULL, sort INTEGER NOT NULL UNIQUE, flags INTEGER NOT NULL, uid INTEGER NOT NULL, version INTEGER NOT NULL, modified INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE trackers (tracker INTEGER PRIMARY KEY, access TEXT NOT NULL, refresh TEXT NOT NULL, expires INTEGER NOT NULL, user TEXT NOT NULL, user_id INTEGER NOT NULL, score_format TEXT NOT NULL DEFAULT '');
             CREATE TABLE series (key TEXT PRIMARY KEY, pos INTEGER NOT NULL, source TEXT NOT NULL, source_name TEXT NOT NULL, manga TEXT NOT NULL, in_library INTEGER NOT NULL, added_at INTEGER NOT NULL, scanlators_chosen INTEGER NOT NULL, independent_chapters INTEGER NOT NULL, history_cleared_at INTEGER NOT NULL, read_url TEXT, read_name TEXT, read_page INTEGER, read_pages INTEGER, read_at INTEGER);
             CREATE TABLE chapters (key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE, list TEXT NOT NULL);
             CREATE TABLE hidden_scanlators (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, pos INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY (key, pos)) WITHOUT ROWID;
             CREATE TABLE sent (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, in_library INTEGER NOT NULL, read_url TEXT, read_page INTEGER, read_at INTEGER, PRIMARY KEY (key, kind)) WITHOUT ROWID;
             CREATE TABLE marks (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, chapter TEXT NOT NULL, read INTEGER NOT NULL, PRIMARY KEY (key, kind, chapter)) WITHOUT ROWID;
             CREATE TABLE bookmarks (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, chapter TEXT NOT NULL, PRIMARY KEY (key, kind, chapter)) WITHOUT ROWID;
             CREATE TABLE chapter_progress (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, chapter TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, PRIMARY KEY (key, chapter)) WITHOUT ROWID;
             CREATE TABLE series_categories (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, pos INTEGER NOT NULL, category INTEGER NOT NULL, PRIMARY KEY (key, kind, pos)) WITHOUT ROWID;
             CREATE TABLE sent_category_orders (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, pos INTEGER NOT NULL, category_order INTEGER NOT NULL, PRIMARY KEY (key, kind, pos)) WITHOUT ROWID;
             CREATE TABLE tracks (key TEXT NOT NULL REFERENCES series(key) ON DELETE CASCADE, kind INTEGER NOT NULL, pos INTEGER NOT NULL, tracker INTEGER NOT NULL, library_id INTEGER NOT NULL, media_id INTEGER NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL, last_read REAL NOT NULL, total INTEGER NOT NULL, score REAL NOT NULL, status INTEGER NOT NULL, started INTEGER NOT NULL, finished INTEGER NOT NULL, private INTEGER NOT NULL, PRIMARY KEY (key, kind, pos)) WITHOUT ROWID;
             CREATE TABLE reader_prefs (key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE, mode TEXT NOT NULL, double_page INTEGER, shift_pages INTEGER, page_gap INTEGER, bg TEXT NOT NULL, scale TEXT NOT NULL, column_w INTEGER) WITHOUT ROWID;
             CREATE TABLE reader_prefs_ext (key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE, crop_borders INTEGER, split_wide INTEGER, side_padding INTEGER, warm_strength INTEGER) WITHOUT ROWID;
             CREATE TABLE reader_prefs_ext2 (key TEXT PRIMARY KEY REFERENCES series(key) ON DELETE CASCADE, page_layout TEXT NOT NULL DEFAULT '', rotate_wide INTEGER) WITHOUT ROWID;
             CREATE TABLE read_events (id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, url TEXT NOT NULL, chapter_url TEXT NOT NULL, chapter_name TEXT NOT NULL, page INTEGER NOT NULL, pages INTEGER NOT NULL, at INTEGER NOT NULL);
             CREATE TABLE reading_sessions (day TEXT NOT NULL, series_key TEXT NOT NULL, seconds INTEGER NOT NULL, pages INTEGER NOT NULL, chapters INTEGER NOT NULL, PRIMARY KEY (day, series_key)) WITHOUT ROWID;
             CREATE TABLE series_overrides (key TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', author TEXT NOT NULL DEFAULT '', artist TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '', genre TEXT NOT NULL DEFAULT '', status INTEGER, cover_path TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '') WITHOUT ROWID;
             CREATE TABLE saved_searches (id INTEGER PRIMARY KEY AUTOINCREMENT, source TEXT NOT NULL, name TEXT NOT NULL, query TEXT NOT NULL, filters_json TEXT NOT NULL, created_at INTEGER NOT NULL);

             INSERT INTO categories VALUES(1, 0, 'Action', 0, 0, 77, 1, 0);
             INSERT INTO categories VALUES(2, 1, 'action', 1, 0, 77, 1, 0);
             INSERT INTO categories VALUES(3, 2, 'Drama', 2, 0, 0, 1, 0);
             INSERT INTO series VALUES('1\u{1}/a', 0, '1', 'S', '{\"url\":\"/a\",\"title\":\"A\"}', 1, 1, 0, 0, 0, NULL, NULL, NULL, NULL, NULL);
             INSERT INTO series VALUES('1\u{1}/b', 1, '1', 'S', '{\"url\":\"/b\",\"title\":\"B\"}', 1, 1, 0, 0, 0, NULL, NULL, NULL, NULL, NULL);
             INSERT INTO series VALUES('1\u{1}/c', 2, '1', 'S', '{\"url\":\"/c\",\"title\":\"C\"}', 1, 1, 0, 0, 0, NULL, NULL, NULL, NULL, NULL);
             INSERT INTO sent VALUES('1\u{1}/a', 1, 1, NULL, NULL, NULL);
             INSERT INTO series_categories VALUES('1\u{1}/a', 0, 0, 1);
             INSERT INTO series_categories VALUES('1\u{1}/a', 0, 1, 999);
             INSERT INTO series_categories VALUES('1\u{1}/a', 1, 0, 88);
             INSERT INTO reader_prefs VALUES('1\u{1}/a', 'rtl', 1, 0, 6, 'black', 'width', 900);
             INSERT INTO reader_prefs_ext VALUES('1\u{1}/a', 1, 0, 12, 35);
             INSERT INTO reader_prefs_ext2 VALUES('1\u{1}/a', 'double', 1);
             INSERT INTO reader_prefs_ext VALUES('1\u{1}/b', 1, NULL, 8, NULL);
             INSERT INTO reader_prefs_ext2 VALUES('1\u{1}/c', 'auto', 1);
             PRAGMA user_version = 8;",
        )
        .unwrap();
        drop(conn);

        let mut db = Db::new(path.clone());
        let loaded = db.load().unwrap().unwrap();
        assert!(path.with_file_name("library.db.pre-v8.bak").is_file());
        assert_eq!(loaded.categories[0].name, "Action");
        assert_eq!(loaded.categories[0].uid, 77);
        assert_eq!(loaded.categories[1].name, "action (2)");
        assert_eq!(loaded.categories[1].uid, 0);
        assert_eq!(loaded.series[0].categories, vec![1], "orphan kind=0 pruned");
        assert_eq!(loaded.series[0].sync.as_ref().unwrap().sent.categories, vec![88], "kind=1 snapshot preserved in sent_categories");
        let ra = loaded.series[0].reader.as_ref().unwrap();
        assert_eq!((ra.mode.as_str(), ra.double_page, ra.shift_pages, ra.page_gap, ra.bg.as_str(), ra.scale.as_str(), ra.column_w), ("rtl", Some(true), Some(false), Some(6), "black", "width", Some(900)));
        assert_eq!((ra.crop_borders, ra.split_wide, ra.side_padding, ra.warm_strength, ra.page_layout.as_str(), ra.rotate_wide), (Some(true), Some(false), Some(12), Some(35), "double", Some(true)));
        let rb = loaded.series[1].reader.as_ref().unwrap();
        assert_eq!((rb.mode.as_str(), rb.crop_borders, rb.side_padding), ("", Some(true), Some(8)));
        let rc = loaded.series[2].reader.as_ref().unwrap();
        assert_eq!((rc.page_layout.as_str(), rc.rotate_wide), ("auto", Some(true)));

        let check = db.open().unwrap();
        assert_eq!(check.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), LATEST);
        assert_eq!(check.query_row("PRAGMA auto_vacuum", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        let old_ext: i64 = check
            .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('reader_prefs_ext', 'reader_prefs_ext2')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(old_ext, 0);
        let fk_issues: i64 = check
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query_map([], |_| Ok(1i64))
            .unwrap()
            .count() as i64;
        assert_eq!(fk_issues, 0);
    }

    #[test]
    fn normalized_chapters_lazy_load_and_series_id_fks_work() {
        let path = dir("l212-normalized").join("library.db");
        let mut d = Data::default();
        let mut lib = Series::new("1".into(), "S".into(), json!({ "url": "/lib", "title": "Lib" }));
        lib.in_library = true;
        lib.chapters = Arc::new(vec![
            json!({ "url": "/lib/c3", "name": "Ch.3", "chapterNumber": 3.0, "scanlator": null, "dateUpload": 1000, "memo": { "a": 1 }, "custom": true }),
            json!({ "url": "/lib/c2", "name": "Ch.2", "chapterNumber": 2, "scanlator": "G" }),
            json!({ "url": "/lib/c2", "name": "Ch.2 dup", "chapterNumber": 2.5 }),
            json!({ "url": "/lib/c1", "name": "Ch.1", "chapterNumber": 1.0 }),
            json!({ "url": "", "name": "Empty URL" }),
        ]);
        lib.marks.insert("/lib/c1".into(), true);
        let mut non = Series::new("1".into(), "S".into(), json!({ "url": "/non", "title": "Non" }));
        non.in_library = false;
        non.chapters = Arc::new(vec![
            json!({ "url": "/non/c2", "name": "Ch.2", "chapterNumber": 2.0, "scanlator": null }),
            json!({ "url": "/non/c1", "name": "Ch.1", "chapterNumber": 1.0 }),
        ]);
        non.marks.insert("/non/c1".into(), true);
        let expected_lib_unread = lib.stats().unread;
        let expected_non_unread = non.stats().unread;
        let expected_non_ch = non.chapters.clone();
        let expected_lib_ch = lib.chapters.clone();
        d.series = vec![lib, non];

        let mut db = Db::new(path.clone());
        db.save(d).unwrap();

        // Check normalized schema, FKs, and materialized counts directly in SQLite.
        {
            let conn = db.open().unwrap();
            assert_eq!(conn.query_row("SELECT count(*) FROM chapters", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
            let (lib_cnt, lib_unr): (i64, i64) = conn
                .query_row("SELECT chapter_count, unread_count FROM series WHERE key = '1\u{1}/lib'", [], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            assert_eq!((lib_cnt as usize, lib_unr as usize), (5, expected_lib_unread));
            for tbl in [
                "chapters",
                "hidden_scanlators",
                "sent",
                "marks",
                "bookmarks",
                "chapter_progress",
                "series_categories",
                "sent_categories",
                "sent_category_orders",
                "tracks",
                "reader_prefs",
            ] {
                let has_fk = conn
                    .prepare(&format!("SELECT \"table\", \"from\", \"to\", on_delete FROM pragma_foreign_key_list('{tbl}')"))
                    .unwrap()
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
                    .unwrap()
                    .any(|r| r.is_ok_and(|x| x == ("series".into(), "series_id".into(), "id".into(), "CASCADE".into())));
                assert!(has_fk, "missing series(id) CASCADE FK on {tbl}");
            }
        }

        // LazyAll skips all chapters yet retains materialized counts and never wipes disk on save.
        let mut lazy_db = Db::new(path.clone());
        let mut lazy_data = lazy_db.load_lazy().unwrap().unwrap();
        assert!(!lazy_data.series[0].chapters_loaded && lazy_data.series[0].chapters.is_empty());
        assert_eq!((lazy_data.series[0].chapter_count, lazy_data.series[0].unread_count), (5, expected_lib_unread));
        assert_eq!((lazy_data.series[1].chapter_count, lazy_data.series[1].unread_count), (2, expected_non_unread));
        assert_eq!(lazy_data.series[1].stats().unread, expected_non_unread);
        lazy_data.series[1].added_at = 999;
        lazy_db.save(lazy_data.clone()).unwrap();
        assert_eq!(lazy_db.open().unwrap().query_row("SELECT count(*) FROM chapters", [], |r| r.get::<_, i64>(0)).unwrap(), 7);

        // On-demand load_chapters_for reconstructs exact JSON (including scanlator: null, int chapterNumber, extra, dup/empty URLs) and caches Arc.
        let loaded_non = lazy_db.load_chapters_for("1\u{1}/non").unwrap();
        assert_eq!(*loaded_non, *expected_non_ch);
        lazy_data.series[1].chapters = loaded_non;
        lazy_data.series[1].chapters_loaded = true;
        assert_eq!(lazy_db.save(lazy_data).unwrap(), 0, "newly loaded unchanged chapters do not rewrite");

        // LazyNonLibrary eagerly loads library chapters and lazily skips non-library chapters.
        let mut partial_db = Db::new(path.clone());
        let partial = partial_db.load_lazy_non_library().unwrap().unwrap();
        assert!(partial.series[0].chapters_loaded);
        assert_eq!(*partial.series[0].chapters, *expected_lib_ch);
        assert!(!partial.series[1].chapters_loaded);
        assert!(partial.series[1].chapters.is_empty());
        assert_eq!(partial.series[1].chapter_count, 2);

        // Deleting a series cascades deleting normalized chapters rows.
        let mut del = partial;
        del.series.remove(1);
        partial_db.save(del).unwrap();
        assert_eq!(partial_db.open().unwrap().query_row("SELECT count(*) FROM chapters", [], |r| r.get::<_, i64>(0)).unwrap(), 5);

        // Direct row round-trip guard for non-object JSON chapter fallback.
        let non_obj = json!(["weird", 123]);
        let row = encode_chapter(&non_obj);
        assert_eq!(decode_chapter(row.url, row.name, row.chapter_number, row.scanlator, row.date_upload, row.memo, row.extra).unwrap(), non_obj);
    }

    /// Opt-in real-DB migration test: set `KUROYOMI_MIGRATE_TEST_DB` to a scratch copy of `library.db`.
    #[test]
    #[ignore]
    fn migrates_real_library_db_copy() {
        use std::time::Instant;
        let src = PathBuf::from(std::env::var("KUROYOMI_MIGRATE_TEST_DB").expect("set KUROYOMI_MIGRATE_TEST_DB"));
        let before_bytes = std::fs::metadata(&src).unwrap().len();
        let pre_conn = Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let pre_series: i64 = pre_conn.query_row("SELECT count(*) FROM series", [], |r| r.get(0)).unwrap();
        let pre_marks: i64 = pre_conn.query_row("SELECT count(*) FROM marks", [], |r| r.get(0)).unwrap();
        let pre_cats: i64 = pre_conn.query_row("SELECT count(*) FROM categories", [], |r| r.get(0)).unwrap();
        let pre_sc_k0: i64 = pre_conn.query_row("SELECT count(*) FROM series_categories WHERE kind = 0", [], |r| r.get(0)).unwrap();
        let pre_sc_k12: i64 = pre_conn.query_row("SELECT count(*) FROM series_categories WHERE kind != 0", [], |r| r.get(0)).unwrap();
        let pre_ch_total: usize = pre_conn
            .prepare("SELECT list FROM chapters")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|s| serde_json::from_str::<Vec<Value>>(&s.unwrap()).unwrap().len())
            .sum();
        drop(pre_conn);

        let t_mig = Instant::now();
        let mut db = Db::new(src.clone());
        let eager = db.load().unwrap().unwrap();
        let mig_plus_eager_ms = t_mig.elapsed().as_secs_f64() * 1000.0;
        let post_ch_total: usize = eager.series.iter().map(|s| s.chapters.len()).sum();
        assert_eq!(eager.series.len() as i64, pre_series);
        assert_eq!(eager.categories.len() as i64, pre_cats);
        assert_eq!(post_ch_total, pre_ch_total);
        // Verify re-save writes zero rows right after migration.
        assert_eq!(db.save(eager.clone()).unwrap(), 0);
        // Check SQLite integrity, FKs, schema version, and materialized counts.
        {
            let conn = db.open().unwrap();
            assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), LATEST);
            assert_eq!(conn.query_row("PRAGMA auto_vacuum", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
            assert_eq!(conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
            assert_eq!(conn.query_row("SELECT count(*) FROM marks", [], |r| r.get::<_, i64>(0)).unwrap(), pre_marks);
            assert_eq!(conn.query_row("SELECT count(*) FROM series_categories", [], |r| r.get::<_, i64>(0)).unwrap(), pre_sc_k0);
            assert_eq!(conn.query_row("SELECT count(*) FROM sent_categories", [], |r| r.get::<_, i64>(0)).unwrap(), pre_sc_k12);
            assert_eq!(conn.query_row("SELECT count(*) FROM chapters", [], |r| r.get::<_, i64>(0)).unwrap(), pre_ch_total as i64);
            let fk_issues = conn.prepare("PRAGMA foreign_key_check").unwrap().query_map([], |_| Ok(1i64)).unwrap().count();
            assert_eq!(fk_issues, 0);
            let mut stmt = conn.prepare("SELECT pos, chapter_count, unread_count FROM series ORDER BY pos").unwrap();
            for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap() {
                let (pos, cc, uc) = row.unwrap();
                let s = &eager.series[pos as usize];
                assert_eq!((cc as usize, uc as usize), (s.chapters.len(), s.stats().unread));
            }
        }
        db.checkpoint_and_close();
        let after_bytes = std::fs::metadata(&src).unwrap().len();

        let t_eager = Instant::now();
        let _ = Db::new(src.clone()).load().unwrap().unwrap();
        let eager_ms = t_eager.elapsed().as_secs_f64() * 1000.0;

        let t_partial = Instant::now();
        let partial = Db::new(src.clone()).load_lazy_non_library().unwrap().unwrap();
        let partial_ms = t_partial.elapsed().as_secs_f64() * 1000.0;
        let partial_loaded_ch: usize = partial.series.iter().filter(|s| s.chapters_loaded).map(|s| s.chapters.len()).sum();

        let t_lazy = Instant::now();
        let lazy = Db::new(src.clone()).load_lazy().unwrap().unwrap();
        let lazy_ms = t_lazy.elapsed().as_secs_f64() * 1000.0;
        assert!(lazy.series.iter().all(|s| !s.chapters_loaded && s.chapters.is_empty()));

        println!(
            "REAL_V11_OK before={}B after={}B mig_plus_eager={:.1}ms eager={:.1}ms lazy_non_lib={:.1}ms (loaded_ch={}/{}) lazy_all={:.1}ms series={} ch={}",
            before_bytes, after_bytes, mig_plus_eager_ms, eager_ms, partial_ms, partial_loaded_ch, pre_ch_total, lazy_ms, pre_series, pre_ch_total
        );
    }

    #[test]
    fn delta_upserts_decouple_sync_snapshots_and_hot_progress_writes() {
        let path = dir("l214-delta").join("library.db");
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/big", "title": "Big" }));
        s.in_library = true;
        s.chapters = Arc::new((0..1000).rev().map(|i| json!({ "url": format!("/big/c{i}"), "name": format!("Ch.{i}"), "chapterNumber": i as f64 })).collect());
        let mut snap_marks = BTreeMap::new();
        for i in 0..1000 {
            let u = format!("/big/c{i}");
            s.marks.insert(u.clone(), true);
            snap_marks.insert(u, true);
        }
        s.bookmarks.insert("/big/c5".into());
        s.hidden_scanlators = vec!["ScanA".into(), "ScanB".into()];
        s.categories = vec![2];
        s.tracks = vec![Track { tracker: 1, library_id: 1, media_id: 2, url: "/t".into(), title: "Big".into(), last_read: 5.0, total: 1000, score: 8.5, status: 1, started: 0, finished: 0, private: false }];
        s.set_progress(Progress { chapter_url: "/big/c10".into(), chapter_name: "Ch.10".into(), page: 2, pages: 20, at: 1000 });
        s.sync = Some(Meta {
            sent: Snapshot {
                in_library: true,
                progress: Some(("/big/c10".into(), 2, 1000)),
                marks: snap_marks.clone(),
                bookmarks: ["/big/c5".into()].into(),
                categories: vec![2],
                category_orders: vec![1],
                tracks: s.tracks.clone(),
            },
        });
        s.sync1 = Some(Meta {
            sent: Snapshot {
                in_library: true,
                progress: Some(("/big/c10".into(), 2, 1000)),
                marks: snap_marks,
                bookmarks: ["/big/c5".into()].into(),
                categories: vec![2],
                category_orders: vec![1],
                tracks: s.tracks.clone(),
            },
        });
        s.reader = Some(ReaderPrefs { mode: "vertical".into(), ..Default::default() });
        let mut d = Data {
            categories: vec![
                Category { id: 2, name: "Reading".into(), order: 1, flags: 0, uid: 10, version: 1, modified: 0 },
                Category { id: 3, name: "Done".into(), order: 2, flags: 0, uid: 11, version: 1, modified: 0 },
            ],
            series: vec![s],
            ..Default::default()
        };

        let mut db = Db::new(path.clone());
        db.save(d.clone()).unwrap();

        // 0. No-op re-save touches zero SQLite rows.
        let c0 = db.open().unwrap().total_changes();
        assert_eq!(db.save(d.clone()).unwrap(), 0);
        assert_eq!(db.open().unwrap().total_changes() - c0, 0);

        // 1. Hot page flip updates only `series` + 1 `chapter_progress` row (not 6,000+ rows!).
        let c1 = db.open().unwrap().total_changes();
        d.series[0].set_progress(Progress { chapter_url: "/big/c10".into(), chapter_name: "Ch.10".into(), page: 3, pages: 20, at: 1001 });
        assert_eq!(db.save(d.clone()).unwrap(), 1);
        let flip_changes = db.open().unwrap().total_changes() - c1;
        assert_eq!(flip_changes, 2, "1 page flip must mutate only series + 1 chapter_progress row, got {flip_changes}");

        // 2. Single mark toggle updates only 1 `marks` row (+ 1 `unread_count` row if changed).
        let c2 = db.open().unwrap().total_changes();
        d.series[0].marks.insert("/big/c999".into(), false);
        assert_eq!(db.save(d.clone()).unwrap(), 1);
        let mark_changes = db.open().unwrap().total_changes() - c2;
        assert!(mark_changes <= 2, "1 mark toggle must mutate <=2 rows, got {mark_changes}");

        // 3. Updating sync snapshot touches only `marks(kind=1)` (1 row), never live or sync1!
        let c3 = db.open().unwrap().total_changes();
        d.series[0].sync.as_mut().unwrap().sent.marks.insert("/big/c1000".into(), true);
        assert_eq!(db.save(d.clone()).unwrap(), 1);
        let sync_changes = db.open().unwrap().total_changes() - c3;
        assert_eq!(sync_changes, 1, "1 sync mark change must mutate only 1 row, got {sync_changes}");

        // 4. Deleting marks, bookmarks, categories, tracks, hidden_scanlators, reader_prefs, and sync1 round-trips identically.
        d.series[0].marks.remove("/big/c0");
        d.series[0].bookmarks.remove("/big/c5");
        d.series[0].categories = vec![3];
        d.series[0].tracks.clear();
        d.series[0].hidden_scanlators.pop();
        d.series[0].reader = None;
        d.series[0].sync1 = None;
        db.save(d.clone()).unwrap();

        let mut verify_db = Db::new(path);
        let back = verify_db.load().unwrap().unwrap();
        assert_eq!(json_of(&back), json_of(&d));
        let (cc, uc): (i64, i64) = verify_db
            .open()
            .unwrap()
            .query_row("SELECT chapter_count, unread_count FROM series LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((cc as usize, uc as usize), (back.series[0].chapters.len(), back.series[0].stats().unread));
    }

    #[test]
    fn migration_3_drops_orphan_sent_category_rows() {
        let path = dir("mig3-orphans").join("library.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE categories (id INTEGER PRIMARY KEY, pos INTEGER NOT NULL UNIQUE, name TEXT NOT NULL, sort INTEGER NOT NULL UNIQUE, flags INTEGER NOT NULL, uid INTEGER NOT NULL, version INTEGER NOT NULL);
             CREATE TABLE series_categories (key TEXT NOT NULL, kind INTEGER NOT NULL, pos INTEGER NOT NULL, category INTEGER NOT NULL, PRIMARY KEY (key, kind, pos)) WITHOUT ROWID;
             CREATE TABLE setting_items (key TEXT NOT NULL, sub TEXT NOT NULL, pos INTEGER NOT NULL, value, PRIMARY KEY (key, sub, pos)) WITHOUT ROWID;
             INSERT INTO categories VALUES (1, 0, 'Keep', 0, 0, 1, 1);
             INSERT INTO categories VALUES (3, 1, 'Other', 2, 0, 2, 1);
             INSERT INTO series_categories VALUES ('s1', 0, 0, 0), ('s1', 0, 1, 1);
             INSERT INTO series_categories VALUES ('s1', 1, 0, 0), ('s1', 1, 1, 1);
             INSERT INTO series_categories VALUES ('s1', 2, 0, 2), ('s1', 2, 1, 1);",
        )
        .unwrap();
        // Order 1 was deleted, so 1 + 1 = 2 must NOT collide with real category id=3 or persist as orphan.
        conn.execute_batch(MIGRATIONS[3]).unwrap();
        let rows: Vec<(String, i64, i64)> = conn
            .prepare("SELECT key, kind, category FROM series_categories ORDER BY kind, category")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, vec![("s1".into(), 0, 1), ("s1".into(), 1, 1), ("s1".into(), 2, 3)]);
    }

    #[test]
    fn corrupt_json_prefs_log_error_and_are_preserved_until_replaced() {
        let path = dir("corrupt-json").join("library.db");
        let mut db = Db::new(path.clone());
        db.save(Data::default()).unwrap();
        let corrupt = "{not-valid-json";
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('library_options', ?1)", params![corrupt]).unwrap();
            conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('trusted_extensions', ?1)", params![corrupt]).unwrap();
        }
        let mut loaded = db.load().unwrap().unwrap();
        let after = crate::diag::snapshot_text();
        assert!(after.contains("Corrupt JSON setting 'library_options'"), "corrupt library_options must record diagnostic error");
        assert!(after.contains("Corrupt JSON setting 'trusted_extensions'"), "corrupt trusted_extensions must record diagnostic error");
        assert!(db.preserved_secrets.contains_key("json:library_options"));
        assert!(db.preserved_secrets.contains_key("json:trusted_extensions"));

        // Unrelated setting save must preserve raw corrupt JSON on disk.
        loaded.prefs.theme = "yomi".into();
        db.save_groups(&loaded).unwrap();
        let conn = Connection::open(&path).unwrap();
        let raw_opts: String = conn.query_row("SELECT value FROM settings WHERE key = 'library_options'", [], |r| r.get(0)).unwrap();
        let raw_ext: String = conn.query_row("SELECT value FROM settings WHERE key = 'trusted_extensions'", [], |r| r.get(0)).unwrap();
        assert_eq!(raw_opts, corrupt);
        assert_eq!(raw_ext, corrupt);

        // Explicitly changing trusted_extensions replaces and clears its preserved entry.
        loaded.prefs.trusted_extensions.push("ext.ok".into());
        db.save_groups(&loaded).unwrap();
        assert!(!db.preserved_secrets.contains_key("json:trusted_extensions"));
        let replaced: String = conn.query_row("SELECT value FROM settings WHERE key = 'trusted_extensions'", [], |r| r.get(0)).unwrap();
        assert_eq!(replaced, r#"["ext.ok"]"#);
    }

    #[test]
    fn negative_progress_and_opt_integers_are_clamped_safely() {
        let path = dir("neg-ints").join("library.db");
        let mut db = Db::new(path.clone());
        let mut d = data();
        d.series[0].progress = Some(Progress { chapter_url: "/a/1".into(), chapter_name: "Ch.1".into(), page: 1, pages: 10, at: 5 });
        let mut m = Meta::default();
        m.sent.progress = Some(("/a/1".into(), 1, 5));
        d.series[0].sync = Some(m);
        db.save(d).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute("UPDATE series SET read_page = -7, read_pages = -2", []).unwrap();
            conn.execute("UPDATE sent SET read_page = -3 WHERE kind = 1", []).unwrap();
            conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('host_heap_mb', -128)", []).unwrap();
        }
        let loaded = Db::new(path).load().unwrap().unwrap();
        let p = loaded.series[0].progress.as_ref().unwrap();
        assert_eq!((p.page, p.pages), (0, 0));
        assert_eq!(loaded.series[0].sync.as_ref().unwrap().sent.progress.as_ref().unwrap().1, 0);
        assert_eq!(loaded.prefs.host_heap_mb, None);
    }
}

//! Live Storage Diagnostics for the 7 on-disk buckets shown on Settings -> Data & storage.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DbSize {
    pub main_bytes: u64,
    pub wal_bytes: u64,
}

impl DbSize {
    pub fn total(self) -> u64 {
        self.main_bytes.saturating_add(self.wal_bytes)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AotSize {
    pub bytes: u64,
    pub archives: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct StorageSnapshot {
    pub covers_bytes: u64,
    pub pages_bytes: u64,
    pub downloads_bytes: u64,
    pub library_db: DbSize,
    pub cache_db: DbSize,
    pub webview_bytes: u64,
    pub host_aot: AotSize,
}

impl StorageSnapshot {
    pub fn total_bytes(&self) -> u64 {
        self.covers_bytes
            .saturating_add(self.pages_bytes)
            .saturating_add(self.downloads_bytes)
            .saturating_add(self.library_db.total())
            .saturating_add(self.cache_db.total())
            .saturating_add(self.webview_bytes)
            .saturating_add(self.host_aot.bytes)
    }

    pub fn bucket_bytes(&self, bucket: StorageBucket) -> u64 {
        match bucket {
            StorageBucket::Covers => self.covers_bytes,
            StorageBucket::Pages => self.pages_bytes,
            StorageBucket::Downloads => self.downloads_bytes,
            StorageBucket::LibraryDb => self.library_db.total(),
            StorageBucket::CacheDb => self.cache_db.total(),
            StorageBucket::WebView => self.webview_bytes,
            StorageBucket::HostAot => self.host_aot.bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StorageBucket {
    Covers,
    Pages,
    Downloads,
    LibraryDb,
    CacheDb,
    WebView,
    HostAot,
}

pub(super) struct StoragePaths {
    pub data_dir: PathBuf,
    pub downloads_dir: Option<PathBuf>,
    pub covers_dir: Option<PathBuf>,
    pub pages_dir: Option<PathBuf>,
}

/// Sums `<dir>/<stem>` plus SQLite sidecars (`-wal`, `-shm`, `-journal`).
pub(super) fn db_with_sidecars_size(data_dir: &Path, file_name: &str) -> DbSize {
    let main_path = data_dir.join(file_name);
    let main_bytes = file_len(&main_path);
    let mut wal_bytes = 0u64;
    for suffix in ["-wal", "-shm", "-journal"] {
        wal_bytes = wal_bytes.saturating_add(file_len(&data_dir.join(format!("{file_name}{suffix}"))));
    }
    DbSize {
        main_bytes,
        wal_bytes,
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Directory where `host.rs` stores JDK 25 AOT cache files (`<data_dir>/host/host-cache/`).
pub(super) fn host_aot_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("host").join("host-cache")
}

/// Measures `<data_dir>/host/host-cache/` (`host-*.aot`, `*.aot.meta`, `*.tmp`, and `train-*` dirs).
pub(super) fn host_aot_stats(data_dir: &Path) -> AotSize {
    let dir = host_aot_dir(data_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return AotSize::default();
    };
    let mut bytes = 0u64;
    let mut archives = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() && name.starts_with("train-") {
            bytes = bytes.saturating_add(crate::downloads::dir_size(&path));
        } else if path.is_file() && is_host_aot_file(&name) {
            bytes = bytes.saturating_add(file_len(&path));
            if name.ends_with(".aot") {
                archives += 1;
            }
        }
    }
    AotSize { bytes, archives }
}

fn is_host_aot_file(name: &str) -> bool {
    name.ends_with(".aot")
        || name.ends_with(".aot.meta")
        || (name.starts_with("host-") && name.contains(".aot.") && name.ends_with(".tmp"))
}

/// Computes non-overflowing bar segment fractions summing to at most `1.0`,
/// giving every non-zero bucket at least a slim visible sliver normalized against the total.
pub(super) fn segment_fractions(bytes: &[u64], min_frac: f32) -> Vec<f32> {
    let total: u64 = bytes.iter().copied().fold(0u64, u64::saturating_add);
    if total == 0 {
        return vec![0.0; bytes.len()];
    }
    let denom = total as f32;
    let mut raw: Vec<f32> = bytes
        .iter()
        .map(|&b| if b == 0 { 0.0 } else { (b as f32 / denom).max(min_frac) })
        .collect();
    let sum: f32 = raw.iter().sum();
    if sum > 1.0 {
        for f in &mut raw {
            *f /= sum;
        }
    }
    raw
}

/// Removes cached JVM AOT files inside `<data_dir>/host/host-cache/`.
/// Active memory-mapped `.aot` files on Windows may return a sharing violation; those are reported cleanly.
pub(super) fn clear_host_aot(data_dir: &Path) -> (usize, usize) {
    let dir = host_aot_dir(data_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return (0, 0);
    };
    let mut removed = 0usize;
    let mut locked = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() && name.starts_with("train-") {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => removed += 1,
                Err(_) => locked += 1,
            }
        } else if path.is_file() && is_host_aot_file(&name) {
            match std::fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(_) => locked += 1,
            }
        }
    }
    (removed, locked)
}

pub(super) fn scan_storage(paths: &StoragePaths) -> StorageSnapshot {
    let covers_bytes = paths
        .covers_dir
        .as_deref()
        .map(crate::downloads::dir_size)
        .unwrap_or(0);
    let pages_bytes = paths
        .pages_dir
        .as_deref()
        .map(crate::downloads::dir_size)
        .unwrap_or(0);
    let downloads_bytes = paths
        .downloads_dir
        .as_deref()
        .map(crate::downloads::dir_size)
        .unwrap_or(0);
    let library_db = db_with_sidecars_size(&paths.data_dir, "library.db");
    let cache_db = db_with_sidecars_size(&paths.data_dir, "cache.db");
    let webview_bytes = crate::downloads::dir_size(&paths.data_dir.join("webview"))
        .saturating_add(crate::downloads::dir_size(&paths.data_dir.join("EBWebView")));
    let host_aot = host_aot_stats(&paths.data_dir);
    StorageSnapshot {
        covers_bytes,
        pages_bytes,
        downloads_bytes,
        library_db,
        cache_db,
        webview_bytes,
        host_aot,
    }
}

pub(super) fn format_db_note(db: DbSize) -> String {
    if db.wal_bytes > 0 {
        format!(
            "{} (WAL/sidecars: {})",
            crate::downloads::format_bytes(db.main_bytes),
            crate::downloads::format_bytes(db.wal_bytes)
        )
    } else {
        crate::downloads::format_bytes(db.main_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kuroyomi-storage-diag-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_all_seven_buckets_and_clears_host_aot_safely() {
        let dir = temp_dir("all7");
        let covers = dir.join("covers");
        let pages = dir.join("pages");
        let downloads = dir.join("downloads");
        let webview = dir.join("webview");
        let eb = dir.join("EBWebView");
        let host_cache = host_aot_dir(&dir);
        let train = host_cache.join("train-99");
        for d in [&covers, &pages, &downloads, &webview, &eb, &train] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(covers.join("c.bin"), vec![1u8; 10]).unwrap();
        std::fs::write(pages.join("p.bin"), vec![2u8; 20]).unwrap();
        std::fs::write(downloads.join("d.bin"), vec![3u8; 30]).unwrap();
        std::fs::write(dir.join("library.db"), vec![4u8; 40]).unwrap();
        std::fs::write(dir.join("library.db-wal"), vec![4u8; 5]).unwrap();
        std::fs::write(dir.join("cache.db"), vec![5u8; 50]).unwrap();
        std::fs::write(dir.join("cache.db-shm"), vec![5u8; 6]).unwrap();
        std::fs::write(webview.join("w.bin"), vec![6u8; 60]).unwrap();
        std::fs::write(eb.join("e.bin"), vec![6u8; 7]).unwrap();
        std::fs::write(host_cache.join("host-serial.aot"), vec![7u8; 70]).unwrap();
        std::fs::write(host_cache.join("host-serial.aot.meta"), b"abc").unwrap();
        std::fs::write(host_cache.join("host-serial.aot.12.tmp"), b"xy").unwrap();
        std::fs::write(train.join("t.log"), vec![7u8; 8]).unwrap();
        std::fs::write(host_cache.join("keep.txt"), b"keep").unwrap();
        std::fs::write(host_cache.join("notes.aot.txt"), b"stay").unwrap();

        let snap = scan_storage(&StoragePaths {
            data_dir: dir.clone(),
            downloads_dir: Some(downloads),
            covers_dir: Some(covers),
            pages_dir: Some(pages),
        });
        assert_eq!(snap.covers_bytes, 10);
        assert_eq!(snap.pages_bytes, 20);
        assert_eq!(snap.downloads_bytes, 30);
        assert_eq!(snap.library_db, DbSize { main_bytes: 40, wal_bytes: 5 });
        assert_eq!(snap.cache_db, DbSize { main_bytes: 50, wal_bytes: 6 });
        assert_eq!(snap.webview_bytes, 67);
        assert_eq!(snap.host_aot, AotSize { bytes: 83, archives: 1 });
        assert_eq!(snap.total_bytes(), 10 + 20 + 30 + 45 + 56 + 67 + 83);
        assert!(format_db_note(snap.library_db).contains("WAL/sidecars"));
        assert!(!format_db_note(DbSize { main_bytes: 12, wal_bytes: 0 }).contains("WAL"));

        let (removed, locked) = clear_host_aot(&dir);
        assert_eq!((removed, locked), (4, 0));
        assert!(host_cache.join("keep.txt").is_file(), "unrelated files must stay");
        assert!(host_cache.join("notes.aot.txt").is_file(), "non-AOT .txt must stay");
        assert_eq!(host_aot_stats(&dir), AotSize::default());

        let fracs = segment_fractions(&[990, 1, 1, 1, 1, 1, 1], 0.015);
        assert!(fracs.iter().all(|&f| f > 0.0));
        let sum: f32 = fracs.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4, "sum should normalize to 1.0, got {sum}");
        assert_eq!(segment_fractions(&[0, 0], 0.015), vec![0.0, 0.0]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_clear_all_removes_series_and_empty_source_dir() {
        let dir = temp_dir("dl-clear");
        let src = dir.join("12345-TestSrc");
        let series = src.join("My Series");
        std::fs::create_dir_all(&series).unwrap();
        std::fs::write(series.join("Ch1.cbz"), b"zip").unwrap();
        std::fs::write(series.join("series.json"), b"{}").unwrap();
        std::fs::write(dir.join("unrelated.txt"), b"stay").unwrap();

        let (removed, failed) = crate::downloads::clear_all_in(&dir);
        assert_eq!((removed, failed), (1, 0));
        assert!(!series.exists());
        assert!(!src.exists(), "empty source dir should be pruned");
        assert!(dir.join("unrelated.txt").is_file(), "unrelated top-level file must stay");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Single-writer DB actor thread (`mpsc`) plus a dedicated read-only connection
//! so UI writes never block on SQLite locks and async reads never stall the writer.

use super::db;
use super::{Data, PendingTrackMutation, ReadEvent, Series, SeriesOverride, SessionStat};
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub(super) enum SaveJob {
    Full(Data),
    Groups(Data),
    Subset(Option<Data>, Vec<(usize, String, Arc<Series>)>),
}

enum DbCmd {
    Save(Box<SaveJob>, Option<Sender<Result<usize, String>>>),
    RecordReadEvent {
        source: String,
        url: String,
        chapter_url: String,
        chapter_name: String,
        page: usize,
        pages: usize,
        at: i64,
    },
    RecordSession {
        day: String,
        series_key: String,
        seconds: u64,
        pages: u64,
        chapters: u64,
    },
    SnapshotAndDeleteReadEvents {
        ids: Vec<i64>,
        reply: Sender<Result<Vec<ReadEvent>, String>>,
    },
    SnapshotAndClearReadEventsScoped {
        hidden_sources: std::collections::HashSet<String>,
        hidden_series: std::collections::HashSet<(String, String)>,
        reply: Sender<Result<Vec<ReadEvent>, String>>,
    },
    SaveLockState {
        failures: u32,
        retry_at_ms: i64,
    },
    RestoreReadEvents {
        events: Vec<ReadEvent>,
        reply: Sender<Result<(), String>>,
    },
    MergeReadEvents {
        events: Vec<ReadEvent>,
        reply: Sender<Result<(), String>>,
    },
    MergeSessions {
        sessions: Vec<SessionStat>,
        reply: Sender<Result<(), String>>,
    },
    SetOverride {
        key: String,
        ov: SeriesOverride,
        reply: Sender<Result<(), String>>,
    },
    AddSavedSearch {
        source: String,
        name: String,
        query: String,
        filters_json: String,
        created_at: i64,
        reply: Sender<Result<i64, String>>,
    },
    RemoveSavedSearch {
        id: i64,
        reply: Sender<Result<(), String>>,
    },
    UpsertPendingTrack(Box<PendingTrackMutation>),
    RemovePendingTrack {
        tracker: i64,
        media_id: i64,
        max_updated_at: i64,
    },
    ResetPendingTrackBackoff {
        tracker: i64,
    },
    LoadChapters {
        key: String,
        reply: Sender<Result<Arc<Vec<Value>>, String>>,
    },
    PreservedKeys {
        reply: Sender<Vec<String>>,
    },
    ClearPreservedSecret {
        key: String,
        meta: Box<Data>,
        reply: Sender<Result<Vec<String>, String>>,
    },
    ClearAllPreserved {
        kind: db::PreservedKind,
        meta: Box<Data>,
        reply: Sender<Result<Vec<String>, String>>,
    },
    Shutdown,
}

struct DbActorInner {
    db_path: PathBuf,
    closed: AtomicBool,
    tx: Mutex<Option<Sender<DbCmd>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    reader: Mutex<Option<Connection>>,
}

#[derive(Clone)]
pub(crate) struct DbActor {
    inner: Arc<DbActorInner>,
}

fn run_save(db: &mut db::Db, job: SaveJob) -> Result<usize, String> {
    let res = match job {
        SaveJob::Full(snapshot) => db.save(snapshot),
        SaveJob::Groups(meta) => db.save_groups(&meta),
        SaveJob::Subset(meta, changed) => db.save_subset(meta.as_ref(), changed),
    };
    res.map_err(|e| e.to_string())
}

fn writer_loop(mut db: db::Db, rx: Receiver<DbCmd>) {
    for cmd in rx {
        match cmd {
            DbCmd::Save(job, reply) => {
                let res = run_save(&mut db, *job);
                if let Err(ref e) = res {
                    tracing::error!(target: "store", "save: {e}");
                }
                if let Some(tx) = reply {
                    let _ = tx.send(res);
                }
            }
            DbCmd::RecordReadEvent { source, url, chapter_url, chapter_name, page, pages, at } => {
                if let Err(e) = db.record_read_event(&source, &url, &chapter_url, &chapter_name, page, pages, at) {
                    tracing::warn!(target: "store", "record_read_event: {e}");
                }
            }
            DbCmd::RecordSession { day, series_key, seconds, pages, chapters } => {
                if let Err(e) = db.record_session(&day, &series_key, seconds, pages, chapters) {
                    tracing::warn!(target: "store", "record_session: {e}");
                }
            }
            DbCmd::SnapshotAndDeleteReadEvents { ids, reply } => {
                let _ = reply.send(db.snapshot_and_delete_read_events(&ids).map_err(|e| e.to_string()));
            }
            DbCmd::SnapshotAndClearReadEventsScoped { hidden_sources, hidden_series, reply } => {
                let _ = reply.send(
                    db.snapshot_and_clear_read_events_scoped(&hidden_sources, &hidden_series)
                        .map_err(|e| e.to_string()),
                );
            }
            DbCmd::SaveLockState { failures, retry_at_ms } => {
                if let Err(e) = db.save_lock_state(failures, retry_at_ms) {
                    tracing::warn!(target: "store", "save_lock_state: {e}");
                }
            }
            DbCmd::RestoreReadEvents { events, reply } => {
                let _ = reply.send(db.restore_read_events(&events).map_err(|e| e.to_string()));
            }
            DbCmd::MergeReadEvents { events, reply } => {
                let _ = reply.send(db.merge_read_events(&events).map_err(|e| e.to_string()));
            }
            DbCmd::MergeSessions { sessions, reply } => {
                let _ = reply.send(db.merge_sessions(&sessions).map_err(|e| e.to_string()));
            }
            DbCmd::SetOverride { key, ov, reply } => {
                let _ = reply.send(db.set_override(&key, &ov).map_err(|e| e.to_string()));
            }
            DbCmd::AddSavedSearch { source, name, query, filters_json, created_at, reply } => {
                let _ = reply.send(
                    db.add_saved_search(&source, &name, &query, &filters_json, created_at)
                        .map_err(|e| e.to_string()),
                );
            }
            DbCmd::RemoveSavedSearch { id, reply } => {
                let _ = reply.send(db.remove_saved_search(id).map_err(|e| e.to_string()));
            }
            DbCmd::UpsertPendingTrack(m) => {
                if let Err(e) = db.upsert_pending_track_mutation(&m) {
                    tracing::warn!(target: "track", "upsert_pending_track_mutation: {e}");
                }
            }
            DbCmd::RemovePendingTrack { tracker, media_id, max_updated_at } => {
                if let Err(e) = db.remove_pending_track_mutation(tracker, media_id, max_updated_at) {
                    tracing::warn!(target: "track", "remove_pending_track_mutation: {e}");
                }
            }
            DbCmd::ResetPendingTrackBackoff { tracker } => {
                if let Err(e) = db.reset_pending_track_backoff(tracker) {
                    tracing::warn!(target: "track", "reset_pending_track_backoff: {e}");
                }
            }
            DbCmd::LoadChapters { key, reply } => {
                let _ = reply.send(db.load_chapters_for(&key).map_err(|e| e.to_string()));
            }
            DbCmd::PreservedKeys { reply } => {
                let _ = reply.send(db.preserved_secret_keys());
            }
            DbCmd::ClearPreservedSecret { key, meta, reply } => {
                let _ = reply.send(db.clear_preserved_secret(&key, &meta).map_err(|e| e.to_string()));
            }
            DbCmd::ClearAllPreserved { kind, meta, reply } => {
                let _ = reply.send(db.clear_all_preserved_secrets(kind, &meta).map_err(|e| e.to_string()));
            }
            DbCmd::Shutdown => {
                db.checkpoint_and_close();
                return;
            }
        }
    }
    db.checkpoint_and_close();
}

impl DbActor {
    pub fn spawn(db: db::Db) -> Self {
        let db_path = db.path().to_path_buf();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("kuroyomi-db-writer".into())
            .spawn(move || writer_loop(db, rx))
            .expect("spawn kuroyomi-db-writer");
        Self {
            inner: Arc::new(DbActorInner {
                db_path,
                closed: AtomicBool::new(false),
                tx: Mutex::new(Some(tx)),
                worker: Mutex::new(Some(worker)),
                reader: Mutex::new(None),
            }),
        }
    }

    fn send(&self, cmd: DbCmd) -> Result<(), String> {
        let guard = self.inner.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(tx) = guard.as_ref() else {
            return Err("database is closed for shutdown".into());
        };
        tx.send(cmd).map_err(|_| "database is closed for shutdown".into())
    }

    fn with_reader<T>(&self, f: impl FnOnce(&Connection) -> db::Res<T>) -> Result<T, String> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err("database is closed for shutdown".into());
        }
        if !self.inner.db_path.is_file() {
            return Err("database file does not exist".into());
        }
        let mut slot = self.inner.reader.lock().unwrap_or_else(|e| e.into_inner());
        if self.inner.closed.load(Ordering::Acquire) {
            return Err("database is closed for shutdown".into());
        }
        if slot.is_none() {
            let conn = db::open_readonly(&self.inner.db_path).map_err(|e| e.to_string())?;
            *slot = Some(conn);
        }
        match f(slot.as_ref().unwrap()) {
            Ok(v) => Ok(v),
            Err(e) if matches!(e.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::QueryReturnedNoRows)) => Err(e.to_string()),
            Err(e) => {
                // Drop handle in case the DB was replaced/checkpointed, so next read reopens cleanly.
                *slot = None;
                Err(e.to_string())
            }
        }
    }

    /// Queues a save onto the writer FIFO without blocking and returns a completion receiver.
    pub(super) fn enqueue_save(&self, job: SaveJob) -> Receiver<Result<usize, String>> {
        let (rtx, rrx) = mpsc::channel();
        if let Err(e) = self.send(DbCmd::Save(Box::new(job), Some(rtx))) {
            let (err_tx, err_rx) = mpsc::channel();
            let _ = err_tx.send(Err(e));
            return err_rx;
        }
        rrx
    }

    #[cfg(test)]
    pub(super) fn save_sync(&self, job: SaveJob) -> Result<usize, String> {
        self.enqueue_save(job)
            .recv()
            .unwrap_or_else(|_| Err("database is closed for shutdown".into()))
    }

    pub(super) fn enqueue_save_noreply(&self, job: SaveJob) {
        let _ = self.send(DbCmd::Save(Box::new(job), None));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_read_event(
        &self,
        source: String,
        url: String,
        chapter_url: String,
        chapter_name: String,
        page: usize,
        pages: usize,
        at: i64,
    ) {
        let _ = self.send(DbCmd::RecordReadEvent { source, url, chapter_url, chapter_name, page, pages, at });
    }

    pub fn record_session(&self, day: String, series_key: String, seconds: u64, pages: u64, chapters: u64) {
        let _ = self.send(DbCmd::RecordSession { day, series_key, seconds, pages, chapters });
    }

    pub fn snapshot_and_delete_read_events(&self, ids: Vec<i64>) -> Result<Vec<ReadEvent>, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::SnapshotAndDeleteReadEvents { ids, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    #[cfg(test)]
    pub fn snapshot_and_clear_read_events(&self) -> Result<Vec<ReadEvent>, String> {
        self.snapshot_and_clear_read_events_scoped(std::collections::HashSet::new(), std::collections::HashSet::new())
    }

    pub fn snapshot_and_clear_read_events_scoped(
        &self,
        hidden_sources: std::collections::HashSet<String>,
        hidden_series: std::collections::HashSet<(String, String)>,
    ) -> Result<Vec<ReadEvent>, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::SnapshotAndClearReadEventsScoped { hidden_sources, hidden_series, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn save_lock_state(&self, failures: u32, retry_at_ms: i64) {
        let _ = self.send(DbCmd::SaveLockState { failures, retry_at_ms });
    }

    pub fn restore_read_events(&self, events: Vec<ReadEvent>) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::RestoreReadEvents { events, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn merge_read_events(&self, events: Vec<ReadEvent>) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::MergeReadEvents { events, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn merge_sessions(&self, sessions: Vec<SessionStat>) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::MergeSessions { sessions, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn set_override(&self, key: String, ov: SeriesOverride) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::SetOverride { key, ov, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn add_saved_search(&self, source: String, name: String, query: String, filters_json: String, created_at: i64) -> Result<i64, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::AddSavedSearch { source, name, query, filters_json, created_at, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn remove_saved_search(&self, id: i64) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::RemoveSavedSearch { id, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn upsert_pending_track(&self, m: PendingTrackMutation) {
        let _ = self.send(DbCmd::UpsertPendingTrack(Box::new(m)));
    }

    pub fn remove_pending_track(&self, tracker: i64, media_id: i64, max_updated_at: i64) {
        let _ = self.send(DbCmd::RemovePendingTrack { tracker, media_id, max_updated_at });
    }

    pub fn reset_pending_track_backoff(&self, tracker: i64) {
        let _ = self.send(DbCmd::ResetPendingTrackBackoff { tracker });
    }

    /// Loads chapters via the writer actor so `Saved.chapters` is populated and subsequent saves stay no-ops.
    pub fn load_chapters_writer(&self, key: String) -> Result<Arc<Vec<Value>>, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::LoadChapters { key, reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn preserved_keys(&self) -> Vec<String> {
        let (reply, rx) = mpsc::channel();
        if self.send(DbCmd::PreservedKeys { reply }).is_err() {
            return vec![];
        }
        rx.recv().unwrap_or_default()
    }

    pub fn clear_preserved_secret(&self, key: String, meta: Data) -> Result<Vec<String>, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::ClearPreservedSecret { key, meta: Box::new(meta), reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    pub fn clear_all_preserved(&self, kind: db::PreservedKind, meta: Data) -> Result<Vec<String>, String> {
        let (reply, rx) = mpsc::channel();
        self.send(DbCmd::ClearAllPreserved { kind, meta: Box::new(meta), reply })?;
        rx.recv().unwrap_or_else(|_| Err("database writer stopped".into()))
    }

    /// Reads chapters via the dedicated read-only connection without waiting on the writer actor.
    pub fn chapters_of_ro(&self, key: &str) -> Result<Arc<Vec<Value>>, String> {
        self.with_reader(|conn| db::load_chapters_conn(conn, key))
    }

    /// Reads Timeline events via the dedicated read-only connection without stalling on the writer actor.
    pub fn read_events_ro(&self, limit: usize) -> Vec<ReadEvent> {
        self.with_reader(|conn| db::read_events_conn(conn, limit))
            .unwrap_or_else(|e| {
                tracing::warn!(target: "store", "read_events_ro: {e}");
                vec![]
            })
    }

    /// Reads reading sessions via the dedicated read-only connection without stalling on the writer actor.
    pub fn session_stats_ro(&self) -> Vec<SessionStat> {
        self.session_stats_ro_checked().unwrap_or_else(|e| {
            tracing::warn!(target: "store", "session_stats_ro: {e}");
            vec![]
        })
    }

    /// Reads reading sessions while preserving DB read errors for UI warning states.
    pub fn session_stats_ro_checked(&self) -> Result<Vec<SessionStat>, String> {
        self.with_reader(db::session_stats_conn)
    }

    /// Idempotently closes the writer channel, drains all queued writes, checkpoints WAL, and drops the RO reader.
    pub fn shutdown(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        let _ = self.inner.reader.lock().unwrap_or_else(|e| e.into_inner()).take();
        let sender = self.inner.tx.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(tx) = sender {
            let _ = tx.send(DbCmd::Shutdown);
        }
        let handle = self.inner.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(h) = handle {
            let _ = h.join();
        }
        let _ = self.inner.reader.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Drop for DbActorInner {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        let _ = self.reader.get_mut().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(tx) = self.tx.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(DbCmd::Shutdown);
        }
        if let Some(h) = self.worker.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
        let _ = self.reader.get_mut().unwrap_or_else(|e| e.into_inner()).take();
    }
}

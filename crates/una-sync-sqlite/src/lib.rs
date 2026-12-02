//! The store in SQLite (rusqlite): a file natively, and in a browser a
//! database on OPFS through the `opfs-sahpool` VFS, which the wasm binding
//! installs as SQLite's default before opening (docs/stage5-spike.md).

use rusqlite::{Connection, OptionalExtension, params};

use una_sync_core::protocol::Held;
use una_sync_core::{Error, Result, Store, Stored, Write, WriteState};

/// The schema's version (`PRAGMA user_version`). A store of version 1 (5.0 to
/// 5.2) is brought to 2 at open (`MIGRATE_1`); one of another version is
/// refused (`Error::Schema`).
const SCHEMA: i64 = 2;

/// Version 2 (5.3): what the outbox keeps to draw a write while it waits, and the session and time of its first
/// try, which say where its key still protects a resend. Columns added in place; no 5.2 store had a write queued.
const MIGRATE_1: &str = "
ALTER TABLE outbox ADD COLUMN meta TEXT;
ALTER TABLE outbox ADD COLUMN session TEXT;
ALTER TABLE outbox ADD COLUMN tried_at INTEGER;
";

// A 2 MiB page cache rather than sqlite-wasm-rs's 16 MiB: what a store of a few thousand entities needs, and wasm
// memory, once grown, is never given back. `synchronous = FULL` (decided 26 November 2026, docs/stage5-spike.md,
// open question 4): every commit is flushed before it returns. Under NORMAL SQLite's documentation gives a rollback
// journal a very small chance of corruption on power loss, and opfs-sahpool can't do WAL; the entities can be
// fetched again, the outbox can't. `setup` reads it back and refuses a store that didn't take it.
// `journal_mode = PERSIST` keeps the journal file and zeroes its header instead of deleting it a commit: on OPFS
// that took a 100-write outbox run from about 485 ms to 350.
const CREATE: &str = "
PRAGMA cache_size = -2048;
PRAGMA synchronous = FULL;
PRAGMA journal_mode = PERSIST;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS entities (
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    version TEXT NOT NULL,
    data TEXT NOT NULL,
    seen INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS entities_seen ON entities (kind, seen);
CREATE TABLE IF NOT EXISTS list_entries (
    list TEXT NOT NULL,
    pos INTEGER NOT NULL,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    PRIMARY KEY (list, kind, id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS list_entries_pos ON list_entries (list, pos);
CREATE INDEX IF NOT EXISTS list_entries_entity ON list_entries (kind, id);
CREATE TABLE IF NOT EXISTS outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL UNIQUE,
    method TEXT NOT NULL,
    path TEXT NOT NULL,
    body TEXT,
    slot TEXT,
    state TEXT NOT NULL,
    attempts INTEGER NOT NULL,
    next_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    status INTEGER,
    code TEXT,
    meta TEXT,
    session TEXT,
    tried_at INTEGER
);
";

pub struct SqliteStore {
    conn: Connection,
}

/// How SQLite runs a store: its version, and the two settings a commit's durability rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `sqlite_version()`, as `3.54.1`.
    pub sqlite: String,
    /// `PRAGMA synchronous`: 2 is FULL.
    pub synchronous: i64,
    /// `PRAGMA journal_mode`: `persist` on a file, `memory` for a store in memory.
    pub journal_mode: String,
}

/// `PRAGMA synchronous`'s number for FULL.
pub const FULL: i64 = 2;

/// Runs SQLite calls, with their errors as the core's.
fn sql<T>(f: impl FnOnce() -> rusqlite::Result<T>) -> Result<T> {
    f().map_err(|e| Error::Store(e.to_string()))
}

impl SqliteStore {
    /// Opens (or makes) the database at `path`: a file natively; a name in the pool on OPFS.
    pub fn open(path: &str) -> Result<Self> {
        Self::setup(sql(|| Connection::open(path))?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::setup(sql(Connection::open_in_memory)?)
    }

    fn setup(conn: Connection) -> Result<Self> {
        let version: i64 = sql(|| conn.query_row("PRAGMA user_version", [], |r| r.get(0)))?;
        if version != 0 && version != 1 && version != SCHEMA {
            return Err(Error::Schema(version));
        }
        if version == 1 {
            sql(|| {
                conn.execute_batch(&format!(
                    "BEGIN; {MIGRATE_1} PRAGMA user_version = {SCHEMA}; COMMIT;"
                ))
            })?;
        }
        sql(|| conn.execute_batch(CREATE))?;
        sql(|| conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA}")))?;
        let store = Self { conn };
        let synchronous = store.settings()?.synchronous;
        if synchronous != FULL {
            return Err(Error::Store(format!(
                "PRAGMA synchronous is {synchronous}, not FULL ({FULL})"
            )));
        }
        Ok(store)
    }

    /// The SQLite this store runs on and how it flushes a commit.
    pub fn settings(&self) -> Result<Settings> {
        sql(|| {
            Ok(Settings {
                sqlite: self
                    .conn
                    .query_row("SELECT sqlite_version()", [], |r| r.get(0))?,
                synchronous: self
                    .conn
                    .query_row("PRAGMA synchronous", [], |r| r.get(0))?,
                journal_mode: self
                    .conn
                    .query_row("PRAGMA journal_mode", [], |r| r.get(0))?,
            })
        })
    }
}

fn stored(r: &rusqlite::Row<'_>) -> rusqlite::Result<Stored> {
    Ok(Stored {
        kind: r.get(0)?,
        id: r.get(1)?,
        version: r.get(2)?,
        data: r.get(3)?,
        seen: r.get(4)?,
    })
}

impl Store for SqliteStore {
    fn begin(&mut self) -> Result<()> {
        sql(|| {
            self.conn.execute_batch("BEGIN IMMEDIATE")?;
            Ok(())
        })
    }

    fn commit(&mut self) -> Result<()> {
        sql(|| {
            self.conn.execute_batch("COMMIT")?;
            Ok(())
        })
    }

    fn rollback(&mut self) -> Result<()> {
        sql(|| {
            if !self.conn.is_autocommit() {
                self.conn.execute_batch("ROLLBACK")?;
            }
            Ok(())
        })
    }

    fn get_meta(&mut self, key: &str) -> Result<Option<String>> {
        sql(|| {
            self.conn
                .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
                .query_row([key], |r| r.get(0))
                .optional()
        })
    }

    fn set_meta(&mut self, key: &str, value: Option<&str>) -> Result<()> {
        sql(|| {
            match value {
                Some(v) => self
                    .conn
                    .prepare_cached("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)")?
                    .execute([key, v])?,
                None => self
                    .conn
                    .prepare_cached("DELETE FROM meta WHERE key = ?1")?
                    .execute([key])?,
            };
            Ok(())
        })
    }

    fn get_entity(&mut self, kind: &str, id: &str) -> Result<Option<Stored>> {
        sql(|| {
            self
                .conn
                .prepare_cached(
                    "SELECT kind, id, version, data, seen FROM entities WHERE kind = ?1 AND id = ?2",
                )?
                .query_row([kind, id], stored)
                .optional()
        })
    }

    fn version_of(&mut self, kind: &str, id: &str) -> Result<Option<String>> {
        sql(|| {
            self.conn
                .prepare_cached("SELECT version FROM entities WHERE kind = ?1 AND id = ?2")?
                .query_row([kind, id], |r| r.get(0))
                .optional()
        })
    }

    fn put_entity(&mut self, e: &Stored) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached(
                    "INSERT OR REPLACE INTO entities (kind, id, version, data, seen) VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![e.kind, e.id, e.version, e.data, e.seen])?;
            Ok(())
        })
    }

    fn delete_entity(&mut self, kind: &str, id: &str) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached("DELETE FROM entities WHERE kind = ?1 AND id = ?2")?
                .execute([kind, id])?;
            self.conn
                .prepare_cached("DELETE FROM list_entries WHERE kind = ?1 AND id = ?2")?
                .execute([kind, id])?;
            Ok(())
        })
    }

    fn holds(&mut self, kinds: &[String], limit: usize) -> Result<Vec<Held>> {
        sql(|| {
            let mut all = Vec::new();
            let mut stmt = self.conn.prepare_cached(
                "SELECT kind, id, version, seen FROM entities WHERE kind = ?1 ORDER BY seen DESC LIMIT ?2",
            )?;
            for kind in kinds {
                let rows = stmt.query_map(params![kind, limit as i64], |r| {
                    Ok((
                        r.get::<_, i64>(3)?,
                        Held {
                            kind: r.get(0)?,
                            id: r.get(1)?,
                            version: r.get(2)?,
                        },
                    ))
                })?;
                for row in rows {
                    all.push(row?);
                }
            }
            all.sort_by_key(|h| std::cmp::Reverse(h.0));
            all.truncate(limit);
            Ok(all.into_iter().map(|(_, h)| h).collect())
        })
    }

    fn max_seen(&mut self) -> Result<i64> {
        sql(|| {
            self.conn
                .query_row("SELECT coalesce(max(seen), 0) FROM entities", [], |r| {
                    r.get(0)
                })
        })
    }

    fn list(&mut self, list: &str, limit: usize) -> Result<Vec<Stored>> {
        sql(|| {
            let mut stmt = self.conn.prepare_cached(
                "SELECT e.kind, e.id, e.version, e.data, e.seen FROM list_entries l
                 JOIN entities e ON e.kind = l.kind AND e.id = l.id
                 WHERE l.list = ?1 ORDER BY l.pos LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![list, limit as i64], stored)?;
            rows.collect::<rusqlite::Result<_>>()
        })
    }

    fn list_head(&mut self, list: &str) -> Result<Option<String>> {
        sql(|| {
            self.conn
                .prepare_cached("SELECT id FROM list_entries WHERE list = ?1 ORDER BY pos LIMIT 1")?
                .query_row([list], |r| r.get(0))
                .optional()
        })
    }

    fn list_push_top(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached(
                    "INSERT OR REPLACE INTO list_entries (list, pos, kind, id)
                     VALUES (?1, (SELECT coalesce(min(pos), 1) - 1 FROM list_entries WHERE list = ?1), ?2, ?3)",
                )?
                .execute([list, kind, id])?;
            Ok(())
        })
    }

    fn list_push_bottom(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached(
                    "INSERT OR REPLACE INTO list_entries (list, pos, kind, id)
                     VALUES (?1, (SELECT coalesce(max(pos), -1) + 1 FROM list_entries WHERE list = ?1), ?2, ?3)",
                )?
                .execute([list, kind, id])?;
            Ok(())
        })
    }

    fn list_clear(&mut self, list: &str) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached("DELETE FROM list_entries WHERE list = ?1")?
                .execute([list])?;
            Ok(())
        })
    }

    fn list_len(&mut self, list: &str) -> Result<usize> {
        sql(|| {
            let n: i64 = self
                .conn
                .prepare_cached("SELECT count(*) FROM list_entries WHERE list = ?1")?
                .query_row([list], |r| r.get(0))?;
            Ok(n as usize)
        })
    }

    fn list_trim(&mut self, list: &str, keep: usize) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached(
                    "DELETE FROM list_entries WHERE list = ?1 AND pos >= (
                         SELECT pos FROM list_entries WHERE list = ?1 ORDER BY pos LIMIT 1 OFFSET ?2)",
                )?
                .execute(params![list, i64::try_from(keep).unwrap_or(i64::MAX)])?;
            Ok(())
        })
    }

    fn delete_unlisted(&mut self) -> Result<usize> {
        sql(|| {
            self.conn
                .prepare_cached(
                    "DELETE FROM entities WHERE NOT EXISTS (
                         SELECT 1 FROM list_entries l WHERE l.kind = entities.kind AND l.id = entities.id)",
                )?
                .execute([])
        })
    }

    fn writes(&mut self) -> Result<Vec<Write>> {
        sql(|| {
            let mut stmt = self.conn.prepare_cached(
                "SELECT seq, key, method, path, body, slot, state, attempts, next_at, created_at, status, code, meta,
                        session, tried_at
                 FROM outbox ORDER BY seq",
            )?;
            let rows = stmt.query_map([], |r| {
                let path: String = r.get(3)?;
                Ok(Write {
                    about: una_sync_core::about(&path),
                    seq: r.get(0)?,
                    key: r.get(1)?,
                    method: r.get(2)?,
                    path,
                    body: r.get(4)?,
                    slot: r.get(5)?,
                    state: WriteState::parse(&r.get::<_, String>(6)?),
                    attempts: r.get(7)?,
                    next_at: r.get(8)?,
                    created_at: r.get(9)?,
                    status: r.get(10)?,
                    code: r.get(11)?,
                    meta: r.get(12)?,
                    session: r.get(13)?,
                    tried_at: r.get(14)?,
                })
            })?;
            rows.collect::<rusqlite::Result<_>>()
        })
    }

    fn put_write(&mut self, w: &Write) -> Result<i64> {
        sql(|| {
            if w.seq == 0 {
                self.conn
                    .prepare_cached(
                        "INSERT INTO outbox (key, method, path, body, slot, state, attempts, next_at, created_at, status, code,
                                             meta, session, tried_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    )?
                    .execute(params![
                        w.key,
                        w.method,
                        w.path,
                        w.body,
                        w.slot,
                        w.state.as_str(),
                        w.attempts,
                        w.next_at,
                        w.created_at,
                        w.status,
                        w.code,
                        w.meta,
                        w.session,
                        w.tried_at
                    ])?;
                Ok(self.conn.last_insert_rowid())
            } else {
                self.conn
                    .prepare_cached(
                        "UPDATE outbox SET state = ?2, attempts = ?3, next_at = ?4, status = ?5, code = ?6, session = ?7,
                                           tried_at = ?8, created_at = ?9
                         WHERE seq = ?1",
                    )?
                    .execute(params![
                        w.seq,
                        w.state.as_str(),
                        w.attempts,
                        w.next_at,
                        w.status,
                        w.code,
                        w.session,
                        w.tried_at,
                        w.created_at
                    ])?;
                Ok(w.seq)
            }
        })
    }

    fn delete_write(&mut self, seq: i64) -> Result<()> {
        sql(|| {
            self.conn
                .prepare_cached("DELETE FROM outbox WHERE seq = ?1")?
                .execute([seq])?;
            Ok(())
        })
    }

    fn wipe(&mut self) -> Result<()> {
        sql(|| {
            self.conn.execute_batch(
                "DELETE FROM meta; DELETE FROM entities; DELETE FROM list_entries; DELETE FROM outbox;",
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use una_sync_core::conformance::{ids, keep_home};
    use una_sync_core::{Config, SyncCore};

    #[test]
    fn the_sqlite_store_conforms() {
        una_sync_core::conformance::run("sqlite", || SqliteStore::open_in_memory().expect("open"));
    }

    /// Every commit is flushed (FULL), on an SQLite without RUSTSEC-2026-0459 (fixed in 3.54).
    #[test]
    fn a_store_flushes_every_commit_on_a_current_sqlite() {
        let path =
            std::env::temp_dir().join(format!("una-sync-settings-{}.db", std::process::id()));
        let path = path.to_str().expect("path").to_owned();
        let _ = std::fs::remove_file(&path);
        let settings = SqliteStore::open(&path)
            .expect("open")
            .settings()
            .expect("settings");
        assert_eq!(settings.synchronous, FULL);
        assert_eq!(settings.journal_mode, "persist");
        let version: Vec<u32> = settings
            .sqlite
            .split('.')
            .map(|n| n.parse().expect("number"))
            .collect();
        assert!(version >= vec![3, 54], "SQLite {}", settings.sqlite);
        let _ = std::fs::remove_file(&path);
    }

    /// What a host finds after a restart: the cursor, the lists and the outbox, as the last run left them.
    #[test]
    fn a_file_keeps_it_all_across_opens() {
        let path = std::env::temp_dir().join(format!("una-sync-{}.db", std::process::id()));
        let path = path.to_str().expect("path").to_owned();
        let _ = std::fs::remove_file(&path);
        {
            let store = SqliteStore::open(&path).expect("open");
            let mut core = SyncCore::open(store, "7", Config::default()).expect("core");
            keep_home(&mut core, &[("30", "a"), ("20", "b")]);
            core.apply(r#"{"cursor": "c1"}"#).expect("apply");
        }
        let store = SqliteStore::open(&path).expect("reopen");
        let mut core = SyncCore::open(store, "7", Config::default()).expect("core");
        assert_eq!(core.cursor().expect("cursor").as_deref(), Some("c1"));
        assert_eq!(ids(&mut core, "home"), ["30", "20"]);
        let _ = std::fs::remove_file(&path);
    }

    /// A 5.2 store (schema 1) opens as schema 2 with what it kept, and the outbox takes what 5.3 keeps of a write;
    /// a write out when the host stopped is sent again after a reopen with its key.
    #[test]
    fn a_store_of_schema_1_is_brought_to_2() {
        let path = std::env::temp_dir().join(format!("una-sync-v1-{}.db", std::process::id()));
        let path = path.to_str().expect("path").to_owned();
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).expect("open");
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE outbox (
                     seq INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL UNIQUE, method TEXT NOT NULL,
                     path TEXT NOT NULL, body TEXT, slot TEXT, state TEXT NOT NULL, attempts INTEGER NOT NULL,
                     next_at INTEGER NOT NULL, created_at INTEGER NOT NULL, status INTEGER, code TEXT);
                 INSERT INTO meta VALUES ('owner', '7'), ('cursor', 'c9');
                 PRAGMA user_version = 1;",
            )
            .expect("a schema 1 store");
        }
        {
            let store = SqliteStore::open(&path).expect("migrated");
            let mut core = SyncCore::open(store, "7", Config::default()).expect("core");
            assert_eq!(core.cursor().expect("cursor").as_deref(), Some("c9"));
            let new = una_sync_core::NewWrite {
                method: "POST".into(),
                path: "/feed-posts".into(),
                body: Some("{}".into()),
                slot: None,
                key: "k1".into(),
                meta: Some(r#"{"kind":"post"}"#.into()),
            };
            let (_, out) = core
                .enqueue_then_next(new, 1_000, Some("s1"))
                .expect("enqueue");
            assert!(out.is_some(), "sent at once");
        }
        let conn = Connection::open(&path).expect("open");
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .expect("version");
        assert_eq!(version, SCHEMA);
        drop(conn);
        let store = SqliteStore::open(&path).expect("reopen");
        let mut core = SyncCore::open(store, "7", Config::default()).expect("core");
        let w = core.next_write(2_000, "s1").expect("next").expect("again");
        assert_eq!((w.key.as_str(), w.attempts), ("k1", 2));
        assert_eq!(w.meta.as_deref(), Some(r#"{"kind":"post"}"#));
        assert_eq!(
            (w.session.as_deref(), w.tried_at),
            (Some("s1"), Some(1_000))
        );
        let _ = std::fs::remove_file(&path);
    }
}

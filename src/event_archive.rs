use crate::sources::github::FeedEvent;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct EventArchive {
    connection: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCursor {
    created_at: String,
    event_id: String,
}

pub struct HistoryPage {
    pub events: Vec<FeedEvent>,
    pub next: Option<HistoryCursor>,
}

impl EventArchive {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // SQLite derives WAL/SHM permissions from the database file.
            options.mode(0o600);
        }
        let file = options.open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        drop(file);

        let connection = Connection::open(path).map_err(io::Error::other)?;
        connection
            .busy_timeout(Duration::from_millis(250))
            .map_err(io::Error::other)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = FULL;
                 CREATE TABLE IF NOT EXISTS event_receipts (
                     id INTEGER PRIMARY KEY,
                     received_at_unix_ms INTEGER NOT NULL,
                     source TEXT NOT NULL,
                     origin TEXT NOT NULL,
                     event_json TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS event_receipts_source_origin_id
                     ON event_receipts(source, origin, id DESC);",
            )
            .map_err(io::Error::other)?;
        Ok(Self { connection })
    }

    pub fn default_path(mock_mode: bool) -> io::Result<PathBuf> {
        let directories = directories::ProjectDirs::from("dev", "killallgit", "gh-ticker")
            .ok_or_else(|| io::Error::other("application data directory unavailable"))?;
        Ok(directories.data_dir().join(if mock_mode {
            "mock-events.sqlite3"
        } else {
            "events.sqlite3"
        }))
    }

    pub fn append(&mut self, source: &str, origin: &str, events: &[Value]) -> io::Result<()> {
        let received_at_unix_ms = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_millis(),
        )
        .map_err(io::Error::other)?;
        let transaction = self.connection.transaction().map_err(io::Error::other)?;
        {
            let mut statement = transaction
                .prepare(
                    "INSERT INTO event_receipts (received_at_unix_ms, source, origin, event_json)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(io::Error::other)?;
            for event in events {
                let event_json = serde_json::to_string(event).map_err(io::Error::other)?;
                statement
                    .execute(params![received_at_unix_ms, source, origin, event_json])
                    .map_err(io::Error::other)?;
            }
        }
        transaction.commit().map_err(io::Error::other)
    }

    /// Check durable event identities before appending a received batch, including past sessions.
    pub fn unseen_github_ids(
        &mut self,
        ids: &[String],
    ) -> io::Result<std::collections::BTreeSet<String>> {
        self.catch_up_github_history()?;
        let mut statement = self
            .connection
            .prepare("SELECT EXISTS(SELECT 1 FROM github_event_history WHERE event_id = ?1)")
            .map_err(io::Error::other)?;
        let mut unseen = std::collections::BTreeSet::new();
        for id in ids {
            let exists: bool = statement
                .query_row([id], |row| row.get(0))
                .map_err(io::Error::other)?;
            if !exists {
                unseen.insert(id.clone());
            }
        }
        Ok(unseen)
    }

    pub fn github_page(
        &mut self,
        before: Option<&HistoryCursor>,
        limit: usize,
    ) -> io::Result<HistoryPage> {
        if limit == 0 {
            return Ok(HistoryPage {
                events: Vec::new(),
                next: None,
            });
        }
        self.catch_up_github_history()?;
        let predicate = if before.is_some() {
            "WHERE (h.created_at, h.event_id) < (?1, ?2)"
        } else {
            ""
        };
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT r.event_json, h.created_at, h.event_id
             FROM github_event_history h
             JOIN event_receipts r ON r.id = h.receipt_id
             {predicate}
             ORDER BY h.created_at DESC, h.event_id DESC LIMIT ?3"
            ))
            .map_err(io::Error::other)?;
        let mut rows = statement
            .query(params![
                before.map(|cursor| cursor.created_at.as_str()),
                before.map(|cursor| cursor.event_id.as_str()),
                i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX),
            ])
            .map_err(io::Error::other)?;
        let mut events = Vec::new();
        let mut last = None;
        while let Some(row) = rows.next().map_err(io::Error::other)? {
            if events.len() == limit {
                return Ok(HistoryPage { events, next: last });
            }
            let raw: String = row.get(0).map_err(io::Error::other)?;
            let event =
                FeedEvent::from_value(serde_json::from_str(&raw).map_err(io::Error::other)?)
                    .map_err(io::Error::other)?;
            last = Some(HistoryCursor {
                created_at: row.get(1).map_err(io::Error::other)?,
                event_id: row.get(2).map_err(io::Error::other)?,
            });
            events.push(event);
        }
        Ok(HistoryPage { events, next: None })
    }

    fn catch_up_github_history(&mut self) -> io::Result<()> {
        self.connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS github_event_history (
                 event_id TEXT PRIMARY KEY,
                 receipt_id INTEGER NOT NULL REFERENCES event_receipts(id),
                 created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS github_event_history_order
                 ON github_event_history(created_at DESC, event_id DESC);
             CREATE TABLE IF NOT EXISTS archive_index_state (
                 name TEXT PRIMARY KEY,
                 last_receipt_id INTEGER NOT NULL
             );
             INSERT OR IGNORE INTO archive_index_state VALUES ('github', 0);",
            )
            .map_err(io::Error::other)?;
        loop {
            // Serialize index writers so a stale checkpoint cannot overwrite newer receipts.
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(io::Error::other)?;
            let last_receipt_id: i64 = transaction
                .query_row(
                    "SELECT last_receipt_id FROM archive_index_state WHERE name = 'github'",
                    [],
                    |row| row.get(0),
                )
                .map_err(io::Error::other)?;
            let receipts = {
                let mut statement = transaction
                    .prepare(
                        "SELECT id, source, origin, event_json FROM event_receipts
                     WHERE id > ?1 ORDER BY id LIMIT 500",
                    )
                    .map_err(io::Error::other)?;
                statement
                    .query_map([last_receipt_id], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    })
                    .map_err(io::Error::other)?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(io::Error::other)?
            };
            {
                let mut upsert = transaction
                    .prepare(
                        "INSERT INTO github_event_history (event_id, receipt_id, created_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(event_id) DO UPDATE SET receipt_id = excluded.receipt_id",
                    )
                    .map_err(io::Error::other)?;
                for (id, source, origin, raw) in &receipts {
                    if source != "github" || origin != "live" {
                        continue;
                    }
                    let Ok(value) = serde_json::from_str(raw) else {
                        continue;
                    };
                    let Ok(event) = FeedEvent::from_value(value) else {
                        continue;
                    };
                    upsert
                        .execute(params![event.id(), id, event.created_at()])
                        .map_err(io::Error::other)?;
                }
            }
            if let Some((id, _, _, _)) = receipts.last() {
                transaction
                    .execute(
                        "UPDATE archive_index_state SET last_receipt_id = ?1 WHERE name = 'github'",
                        [id],
                    )
                    .map_err(io::Error::other)?;
            }
            transaction.commit().map_err(io::Error::other)?;
            if receipts.len() < 500 {
                return Ok(());
            }
        }
    }

    pub fn recent(&self, source: &str, origin: &str, limit: usize) -> io::Result<Vec<Value>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT event_json FROM event_receipts
                 WHERE source = ?1 AND origin = ?2 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(io::Error::other)?;
        let rows = statement
            .query_map(
                params![source, origin, i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| row.get::<_, String>(0),
            )
            .map_err(io::Error::other)?;
        rows.map(|row| {
            let json = row.map_err(io::Error::other)?;
            serde_json::from_str(&json).map_err(io::Error::other)
        })
        .collect()
    }
}

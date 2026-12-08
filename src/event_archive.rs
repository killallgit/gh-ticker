use crate::sources::github::FeedEvent;
use crate::sources::github::activity::{ActivityRecord, MixedHistoryCursor};
use crate::sources::github::resources::{
    ResourceChange, ResourceCommit, ResourceKind, ResourceObservation, ResourceReceipt,
    ResourceSnapshot,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error.to_string())
}

fn nonempty(value: &str) -> io::Result<()> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(invalid(
            "empty or control-containing resource identity/version",
        ));
    }
    Ok(())
}

fn normalized_time(value: &str) -> io::Result<String> {
    let date = chrono::DateTime::parse_from_rfc3339(value).map_err(invalid)?;
    let utc = date.with_timezone(&chrono::Utc);
    if !(0..=9999).contains(&chrono::Datelike::year(&utc)) {
        return Err(invalid("timestamp year outside sortable range"));
    }
    Ok(utc.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn json_text(value: &impl serde::Serialize) -> io::Result<String> {
    serde_json::to_string(value).map_err(io::Error::other)
}

// Prototype resource JSON used the bare SQL row ID. Normalize only resource reads,
// leaving both already-namespaced IDs and native Events API receipts untouched.
fn normalize_observation_id(mut observation: ResourceObservation) -> ResourceObservation {
    if let Ok(id) = observation.id.parse::<i64>()
        && id > 0
    {
        observation.id = format!("resource:{id}");
    }
    observation
}

pub struct EventArchive {
    connection: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCursor {
    created_at: String,
    event_id: String,
}

pub struct ActivityPage {
    pub records: Vec<ActivityRecord>,
    pub next: Option<MixedHistoryCursor>,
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
                     ON event_receipts(source, origin, id DESC);
                 CREATE TABLE IF NOT EXISTS mixed_github_order (
                     event_id TEXT PRIMARY KEY, sort_at TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS mixed_github_order_sort ON mixed_github_order(sort_at DESC, event_id DESC);
                 CREATE TABLE IF NOT EXISTS resource_receipts (
                     host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
                     kind TEXT NOT NULL, request_key TEXT NOT NULL, endpoint TEXT NOT NULL,
                     status INTEGER NOT NULL, etag TEXT, observed_at TEXT NOT NULL,
                     scope_json TEXT NOT NULL, body BLOB NOT NULL, receipt_json TEXT NOT NULL,
                     PRIMARY KEY(host, account_id, repository_id, kind, request_key)
                 );
                 CREATE TABLE IF NOT EXISTS github_graphql_receipts (
                     request_key TEXT PRIMARY KEY, status INTEGER NOT NULL,
                     body BLOB NOT NULL, receipt_json TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS resource_state (
                     host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
                     kind TEXT NOT NULL, resource_key TEXT NOT NULL, version TEXT NOT NULL,
                     record_json TEXT NOT NULL,
                     PRIMARY KEY(host, account_id, repository_id, kind, resource_key)
                 );
                 CREATE TABLE IF NOT EXISTS resource_stream_checkpoint (
                     host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
                     kind TEXT NOT NULL, last_complete_at TEXT NOT NULL,
                     PRIMARY KEY(host, account_id, repository_id, kind)
                 );
                 CREATE TABLE IF NOT EXISTS resource_committed_snapshots (
                     host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
                     kind TEXT NOT NULL, token TEXT NOT NULL, snapshot_json TEXT NOT NULL,
                     observations_json TEXT NOT NULL, baseline INTEGER,
                     PRIMARY KEY(host, account_id, repository_id, kind, token)
                 );
                 CREATE TABLE IF NOT EXISTS resource_observation_history (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     account_id TEXT NOT NULL, observed_at TEXT NOT NULL,
                     observation_json TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS resource_observation_order
                     ON resource_observation_history(account_id, observed_at DESC, id DESC);",
            )
            .map_err(io::Error::other)?;
        let has_baseline = connection
            .prepare("PRAGMA table_info(resource_committed_snapshots)")
            .map_err(io::Error::other)?
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(io::Error::other)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?
            .iter()
            .any(|name| name == "baseline");
        if !has_baseline {
            connection
                .execute_batch(
                    "ALTER TABLE resource_committed_snapshots ADD COLUMN baseline INTEGER;",
                )
                .map_err(io::Error::other)?;
        }
        // Only prototype JSON with an explicit boolean can supply legacy metadata.
        // Hash-only rows remain unknown (NULL), not inferred from ordering or state.
        connection
            .execute_batch(
                "UPDATE resource_committed_snapshots
                 SET baseline=json_extract(snapshot_json, '$.baseline')
                 WHERE baseline IS NULL AND CASE WHEN json_valid(snapshot_json)
                     THEN json_type(snapshot_json, '$.baseline') IN ('true', 'false')
                     ELSE 0 END;",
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

    /// Raw-only supplementary Events API responses, invisible even to older history readers.
    pub fn append_supplementary_events(
        &mut self,
        source: &str,
        events: &[Value],
    ) -> io::Result<()> {
        self.append(source, "supplementary-live", events)
    }

    /// Additive physical GraphQL receipts, separate from identity-bound REST receipts.
    /// Older readers ignore this table; no existing history/state is rewritten.
    pub fn append_graphql_receipt(
        &mut self,
        receipt: &crate::sources::github::graphql::Receipt,
    ) -> io::Result<()> {
        nonempty(&receipt.request_key)?;
        normalized_time(&receipt.observed_at)?;
        if !(100..=599).contains(&receipt.status)
            || receipt.scopes.is_empty()
            || receipt.scopes.len() > crate::sources::github::graphql::MAX_MEMBERS
        {
            return Err(invalid("invalid GraphQL receipt"));
        }
        for scope in &receipt.scopes {
            scope.validate().map_err(invalid)?;
        }
        // The body is stored once as a BLOB, not duplicated as a JSON integer array.
        let payload = json_text(&serde_json::json!({
            "request_key":receipt.request_key, "observed_at":receipt.observed_at,
            "query":receipt.query, "scopes":receipt.scopes, "status":receipt.status,
            "body_sha256":format!("{:x}", Sha256::digest(&receipt.body)),
        }))?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io::Error::other)?;
        let prior: Option<String> = transaction
            .query_row(
                "SELECT receipt_json FROM github_graphql_receipts WHERE request_key=?1",
                [&receipt.request_key],
                |r| r.get(0),
            )
            .optional()
            .map_err(io::Error::other)?;
        if let Some(prior) = prior {
            if prior != payload {
                return Err(invalid("GraphQL request key reused with different payload"));
            }
        } else {
            transaction
                .execute(
                    "INSERT INTO github_graphql_receipts VALUES (?1,?2,?3,?4)",
                    params![receipt.request_key, receipt.status, receipt.body, payload],
                )
                .map_err(io::Error::other)?;
        }
        transaction.commit().map_err(io::Error::other)
    }

    /// Preserve response bytes independently of parsing or snapshot transactions.
    pub fn append_resource_receipt(&mut self, receipt: &ResourceReceipt) -> io::Result<()> {
        receipt.scope.validate().map_err(invalid)?;
        normalized_time(&receipt.observed_at)?;
        nonempty(&receipt.request_key)?;
        if !(100..=599).contains(&receipt.status)
            || !(1..=3).any(|page| {
                receipt.kind.endpoint(&receipt.scope, page).ok().as_deref()
                    == Some(receipt.endpoint.as_str())
            })
        {
            return Err(invalid("invalid resource endpoint/status"));
        }
        let scope = &receipt.scope;
        let kind = json_text(&receipt.kind)?;
        let payload = json_text(receipt)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io::Error::other)?;
        let prior: Option<String> = transaction
            .query_row(
                "SELECT receipt_json FROM resource_receipts WHERE
             host=?1 AND account_id=?2 AND repository_id=?3 AND kind=?4 AND request_key=?5",
                params![
                    scope.host,
                    scope.account_id.to_string(),
                    scope.repository_id.to_string(),
                    kind,
                    receipt.request_key
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(io::Error::other)?;
        if let Some(prior) = prior {
            if prior != payload {
                return Err(invalid(
                    "resource request key reused with different payload",
                ));
            }
        } else {
            transaction
                .execute(
                    "INSERT INTO resource_receipts VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                    params![
                        scope.host,
                        scope.account_id.to_string(),
                        scope.repository_id.to_string(),
                        kind,
                        receipt.request_key,
                        receipt.endpoint,
                        receipt.status,
                        receipt.etag,
                        receipt.observed_at,
                        json_text(scope)?,
                        receipt.body,
                        payload
                    ],
                )
                .map_err(io::Error::other)?;
        }
        transaction.commit().map_err(io::Error::other)
    }

    /// Only complete bounded cycles reach this boundary. No missing-key deletion inference.
    pub fn commit_resource_snapshot(
        &mut self,
        snapshot: &ResourceSnapshot,
    ) -> io::Result<ResourceCommit> {
        snapshot.scope.validate().map_err(invalid)?;
        nonempty(&snapshot.token)?;
        let observed_at = normalized_time(&snapshot.observed_at)?;
        let completed_at =
            chrono::DateTime::parse_from_rfc3339(&snapshot.observed_at).map_err(invalid)?;
        let mut keys = std::collections::HashSet::new();
        for record in &snapshot.records {
            nonempty(&record.key)?;
            nonempty(&record.version)?;
            if !keys.insert(&record.key) {
                return Err(invalid("duplicate resource key"));
            }
            if snapshot.kind != ResourceKind::Branches
                && record
                    .key
                    .parse::<u64>()
                    .ok()
                    .filter(|id| *id > 0)
                    .map(|id| id.to_string())
                    .as_deref()
                    != Some(record.key.as_str())
            {
                return Err(invalid("resource key must be a canonical positive ID"));
            }
            for time in [&record.created_at, &record.updated_at]
                .into_iter()
                .flatten()
            {
                normalized_time(time)?;
            }
        }
        let scope = &snapshot.scope;
        let account = scope.account_id.to_string();
        let repository = scope.repository_id.to_string();
        let kind = json_text(&snapshot.kind)?;
        let payload = json_text(snapshot)?;
        // Versioned fingerprint of the entire canonical input, not a raw-field projection.
        // Retain the prototype payload column and fingerprint format for replay compatibility.
        let fingerprint = format!("version1-sha256:{:x}", Sha256::digest(payload.as_bytes()));
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io::Error::other)?;
        let prior: Option<(String, String)> = transaction
            .query_row(
                "SELECT snapshot_json, observations_json FROM resource_committed_snapshots WHERE
             host=?1 AND account_id=?2 AND repository_id=?3 AND kind=?4 AND token=?5",
                params![scope.host, account, repository, kind, snapshot.token],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(io::Error::other)?;
        if let Some((prior, observations)) = prior {
            let matches = if prior.starts_with("version1-sha256:") {
                prior == fingerprint
            } else {
                prior == payload
            };
            if !matches {
                return Err(invalid("snapshot token reused with different payload"));
            }
            #[derive(serde::Deserialize)]
            #[serde(untagged)]
            enum StoredObservation {
                Reference(String),
                Legacy(ResourceObservation),
            }
            let observations = serde_json::from_str::<Vec<StoredObservation>>(&observations)
                .map_err(io::Error::other)?
                .into_iter()
                .map(|stored| {
                    let observation = match stored {
                        StoredObservation::Legacy(observation) => observation,
                        StoredObservation::Reference(reference) => {
                            let id = reference
                                .strip_prefix("resource:")
                                .unwrap_or(&reference)
                                .parse::<i64>()
                                .map_err(invalid)?;
                            let json: String = transaction
                                .query_row(
                                    "SELECT observation_json FROM resource_observation_history
                                     WHERE id=?1 AND account_id=?2",
                                    params![id, account],
                                    |r| r.get(0),
                                )
                                .map_err(io::Error::other)?;
                            serde_json::from_str(&json).map_err(io::Error::other)?
                        }
                    };
                    Ok(normalize_observation_id(observation))
                })
                .collect::<io::Result<Vec<_>>>()?;
            return Ok(ResourceCommit {
                observations,
                replayed: true,
            });
        }
        let checkpoint: Option<String> = transaction
            .query_row(
                "SELECT last_complete_at FROM resource_stream_checkpoint WHERE
             host=?1 AND account_id=?2 AND repository_id=?3 AND kind=?4",
                params![scope.host, account, repository, kind],
                |r| r.get(0),
            )
            .optional()
            .map_err(io::Error::other)?;
        let prior_completed_at = checkpoint
            .as_deref()
            .map(chrono::DateTime::parse_from_rfc3339)
            .transpose()
            .map_err(invalid)?;
        // Wall time can move backwards while request/session ordering remains valid.
        // Quietly seed current state until time catches up; retain the high-water
        // checkpoint so neither observations nor birth eligibility move backwards.
        let clock_rollback = prior_completed_at
            .as_ref()
            .is_some_and(|prior| prior > &completed_at);
        let quiet = snapshot.baseline || checkpoint.is_none() || clock_rollback;
        let mut observations = Vec::new();
        for record in &snapshot.records {
            let version: Option<String> = transaction
                .query_row(
                    "SELECT version FROM resource_state WHERE host=?1 AND account_id=?2
                 AND repository_id=?3 AND kind=?4 AND resource_key=?5",
                    params![scope.host, account, repository, kind, record.key],
                    |r| r.get(0),
                )
                .optional()
                .map_err(io::Error::other)?;
            // Same meaningful version retains its matching UI label and record JSON.
            // Latest byte-exact HTTP payloads remain independently durable in receipts.
            if version.as_ref() == Some(&record.version) {
                continue;
            }
            let change = if quiet {
                None
            } else if version.is_some() {
                Some(ResourceChange::Changed)
            } else if snapshot.kind == ResourceKind::Branches
                || record
                    .birth_time(snapshot.kind)
                    .map_err(invalid)?
                    .as_deref()
                    .map(chrono::DateTime::parse_from_rfc3339)
                    .transpose()
                    .map_err(invalid)?
                    .as_ref()
                    .zip(prior_completed_at.as_ref())
                    .is_some_and(|(birth, prior)| birth > prior)
            {
                Some(ResourceChange::Appeared)
            } else {
                None
            };
            if let Some(change) = change {
                transaction.execute(
                    "INSERT INTO resource_observation_history(account_id, observed_at, observation_json)
                     VALUES (?1,?2,'')", params![account, observed_at],
                ).map_err(io::Error::other)?;
                let id = transaction.last_insert_rowid();
                let observation = ResourceObservation {
                    id: format!("resource:{id}"),
                    scope: scope.clone(),
                    kind: snapshot.kind,
                    key: record.key.clone(),
                    label: record.label.clone(),
                    observed_at: snapshot.observed_at.clone(),
                    source_updated_at: record.updated_at.clone(),
                    change,
                    raw: record.raw.clone(),
                };
                transaction
                    .execute(
                        "UPDATE resource_observation_history SET observation_json=?1 WHERE id=?2",
                        params![json_text(&observation)?, id],
                    )
                    .map_err(io::Error::other)?;
                observations.push(observation);
            }
            transaction
                .execute(
                    "INSERT INTO resource_state VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(host,account_id,repository_id,kind,resource_key)
                 DO UPDATE SET version=excluded.version, record_json=excluded.record_json",
                    params![
                        scope.host,
                        account,
                        repository,
                        kind,
                        record.key,
                        record.version,
                        json_text(record)?
                    ],
                )
                .map_err(io::Error::other)?;
        }
        transaction.execute(
            "INSERT INTO resource_stream_checkpoint VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(host,account_id,repository_id,kind) DO UPDATE SET last_complete_at=excluded.last_complete_at",
            params![scope.host, account, repository, kind,
                completed_at.max(prior_completed_at.unwrap_or(completed_at))
                    .with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)],
        ).map_err(io::Error::other)?;
        transaction
            .execute(
                "INSERT INTO resource_committed_snapshots
                 (host, account_id, repository_id, kind, token, snapshot_json, observations_json, baseline)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    scope.host,
                    account,
                    repository,
                    kind,
                    snapshot.token,
                    fingerprint,
                    json_text(&observations.iter().map(|o| &o.id).collect::<Vec<_>>())?,
                    quiet
                ],
            )
            .map_err(io::Error::other)?;
        transaction.commit().map_err(io::Error::other)?;
        Ok(ResourceCommit {
            observations,
            replayed: false,
        })
    }

    pub fn activity_page(
        &mut self,
        account_id: Option<u64>,
        before: Option<&MixedHistoryCursor>,
        limit: usize,
    ) -> io::Result<ActivityPage> {
        if limit == 0 {
            return Ok(ActivityPage {
                records: Vec::new(),
                next: None,
            });
        }
        let before_at = before
            .map(|cursor| normalized_time(&cursor.sort_at))
            .transpose()?;
        self.catch_up_github_history()?;
        // Cache normalized *legacy index* timestamps, never rewrite its original sort keys.
        // Rust truncates submilliseconds consistently for both source types (SQLite rounds).
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io::Error::other)?;
        {
            let mut missing = transaction
                .prepare(
                    "SELECT h.event_id, h.created_at FROM github_event_history h
                 LEFT JOIN mixed_github_order m ON m.event_id=h.event_id WHERE m.event_id IS NULL",
                )
                .map_err(io::Error::other)?;
            let mut insert = transaction
                .prepare("INSERT INTO mixed_github_order VALUES (?1,?2)")
                .map_err(io::Error::other)?;
            let rows = missing
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(io::Error::other)?;
            for row in rows {
                let (id, time) = row.map_err(io::Error::other)?;
                let normalized = normalized_time(&time)
                    .or_else(|_| normalized_time(&format!("{time}T00:00:00Z")));
                if let Ok(time) = normalized {
                    insert
                        .execute(params![id, time])
                        .map_err(io::Error::other)?;
                }
            }
        }
        transaction.commit().map_err(io::Error::other)?;
        let mut statement = self
            .connection
            .prepare(
                "WITH mixed AS (
                SELECT m.sort_at AS sort_at,
                       'event:' || h.event_id AS stable_key, r.event_json AS payload, 0 AS resource
                FROM github_event_history h JOIN event_receipts r ON r.id=h.receipt_id
                JOIN mixed_github_order m ON m.event_id=h.event_id
                UNION ALL
                SELECT observed_at, 'resource:' || printf('%020d', id), observation_json, 1
                FROM resource_observation_history WHERE account_id=?1
             ) SELECT sort_at, stable_key, payload, resource FROM mixed
             WHERE sort_at IS NOT NULL AND (?2 IS NULL OR (sort_at, stable_key) < (?2,?3))
             ORDER BY sort_at DESC, stable_key DESC LIMIT ?4",
            )
            .map_err(io::Error::other)?;
        let mut rows = statement
            .query(params![
                account_id.map(|id| id.to_string()),
                before_at,
                before.map(|c| &c.stable_key),
                i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX)
            ])
            .map_err(io::Error::other)?;
        let mut records = Vec::new();
        let mut last = None;
        while let Some(row) = rows.next().map_err(io::Error::other)? {
            if records.len() == limit {
                return Ok(ActivityPage {
                    records,
                    next: last,
                });
            }
            last = Some(MixedHistoryCursor {
                sort_at: row.get(0).map_err(io::Error::other)?,
                stable_key: row.get(1).map_err(io::Error::other)?,
            });
            let raw: String = row.get(2).map_err(io::Error::other)?;
            records.push(if row.get::<_, bool>(3).map_err(io::Error::other)? {
                ActivityRecord::Resource(normalize_observation_id(
                    serde_json::from_str(&raw).map_err(io::Error::other)?,
                ))
            } else {
                ActivityRecord::Event(
                    FeedEvent::from_value(serde_json::from_str(&raw).map_err(io::Error::other)?)
                        .map_err(io::Error::other)?,
                )
            });
        }
        Ok(ActivityPage {
            records,
            next: None,
        })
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

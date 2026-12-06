use gh_ticker::event_archive::EventArchive;
use gh_ticker::sources::github::activity::ActivityRecord;
use gh_ticker::sources::github::resources::*;
use gh_ticker::sources::github::{EventOrigin, Feed};
use rusqlite::{Connection, params};
use serde_json::json;
use std::path::PathBuf;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "resource-archive-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        Self(dir.join("archive.sqlite3"))
    }
    fn open(&self) -> EventArchive {
        EventArchive::open(&self.0).unwrap()
    }
    fn db(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }
    fn baseline(&self, token: &str) -> Option<i64> {
        self.db()
            .query_row(
                "SELECT baseline FROM resource_committed_snapshots WHERE token=?1",
                [token],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn count(&self, table: &str) -> i64 {
        self.db()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}
fn snapshot(token: &str, time: &str, version: &str) -> ResourceSnapshot {
    ResourceSnapshot {
        token: token.into(),
        scope: ResourceScope::new("github.com", 1, 2, "owner/repo").unwrap(),
        kind: ResourceKind::Branches,
        observed_at: time.into(),
        baseline: false,
        records: vec![ResourceRecord {
            key: "main".into(),
            label: "Main".into(),
            version: version.into(),
            created_at: None,
            updated_at: None,
            raw: json!({"version": version, "user": null}),
        }],
    }
}
const T0: &str = "2026-01-01T00:00:00Z";
const T1: &str = "2026-01-01T00:00:01Z";
const T2: &str = "2026-01-01T00:00:02Z";
fn receipt() -> ResourceReceipt {
    let s = snapshot("a", T0, "A");
    ResourceReceipt {
        request_key: "request".into(),
        endpoint: s.kind.endpoint(&s.scope, 1).unwrap(),
        scope: s.scope,
        kind: s.kind,
        status: 200,
        observed_at: T0.into(),
        etag: Some("\"etag\"".into()),
        body: b" \n[{malformed\xff".to_vec(),
    }
}

#[test]
fn release_publication_not_commit_date_controls_first_appearance() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut s = snapshot("release-base", T0, "unused");
    s.kind = ResourceKind::Releases;
    s.records.clear();
    assert!(
        a.commit_resource_snapshot(&s)
            .unwrap()
            .observations
            .is_empty()
    );
    let raw = json!({"id":42,"tag_name":"v1","draft":false,"prerelease":false,
        "created_at":"2025-01-01T00:00:00Z","published_at":T1,"author":null});
    s.token = "release-published".into();
    s.observed_at = T2.into();
    s.records = parse(
        ResourceKind::Releases,
        &serde_json::to_vec(&json!([raw])).unwrap(),
    )
    .unwrap();
    let committed = a.commit_resource_snapshot(&s).unwrap();
    assert_eq!(
        committed.observations.len(),
        1,
        "new publication against an old commit"
    );
    let o = &committed.observations[0];
    assert_eq!(o.id, "resource:1");
    assert_eq!(o.change, ResourceChange::Appeared);
    assert_eq!(o.observed_at, T2);
    assert_eq!(o.source_updated_at, None);
    assert_eq!(o.raw, raw);
    assert_eq!(
        s.records[0].created_at.as_deref(),
        Some("2025-01-01T00:00:00Z")
    );
    assert_eq!(
        a.commit_resource_snapshot(&s).unwrap().observations,
        committed.observations
    );
    s.token = "release-repeat".into();
    assert!(
        a.commit_resource_snapshot(&s)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.count("resource_observation_history"), 1);
}

#[test]
fn release_drafts_null_publication_old_backfill_and_rebaselines_are_explicit() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut s = snapshot("base", T0, "unused");
    s.kind = ResourceKind::Releases;
    let mut raw = json!({"id":1,"tag_name":"v1","draft":false,"prerelease":false,
        "created_at":T2,"published_at":T0});
    s.records = parse(s.kind, &serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
    assert!(
        a.commit_resource_snapshot(&s)
            .unwrap()
            .observations
            .is_empty()
    );
    // An old publication must be quiet even when the commit date looks fresh.
    raw["id"] = json!(2);
    for (token, draft, published) in [
        ("old-publication", false, json!(T0)),
        ("draft", true, json!(null)),
        ("draft-with-time", true, json!(T2)),
        ("null-publication", false, json!(null)),
    ] {
        raw["id"] = json!(raw["id"].as_u64().unwrap() + 1);
        raw["draft"] = json!(draft);
        raw["published_at"] = published;
        s.token = token.into();
        s.observed_at = T1.into();
        s.records = parse(s.kind, &serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
        assert!(
            a.commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty(),
            "{token}"
        );
    }
    // Known drafts/null-publication releases still support edits and publication.
    for (index, id) in [4, 6].into_iter().enumerate() {
        raw["id"] = json!(id);
        raw["draft"] = json!(index == 0);
        raw["published_at"] = json!(null);
        raw["body"] = json!("edited before publication");
        s.token = format!("edit-{id}");
        s.records = parse(s.kind, &serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
        let edit = a.commit_resource_snapshot(&s).unwrap();
        assert_eq!(edit.observations.len(), 1);
        assert_eq!(edit.observations[0].change, ResourceChange::Changed);
        raw["draft"] = json!(false);
        raw["published_at"] = json!(T2);
        s.token = format!("publish-{id}");
        s.observed_at = T2.into();
        s.records = parse(s.kind, &serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
        let published = a.commit_resource_snapshot(&s).unwrap();
        assert_eq!(published.observations.len(), 1);
        assert_eq!(published.observations[0].change, ResourceChange::Changed);
        assert_eq!(published.observations[0].raw, raw);
        assert_eq!(published.observations[0].observed_at, T2);
        assert_eq!(
            a.commit_resource_snapshot(&s).unwrap().observations,
            published.observations
        );
    }
    drop(a);
    let mut a = f.open();
    s.baseline = true;
    for id in [7, 8] {
        raw["id"] = json!(id);
        raw["published_at"] = json!("2026-01-01T00:00:03Z");
        s.token = format!("restart-rebaseline-{id}");
        s.observed_at = "2026-01-01T00:00:04Z".into();
        s.records = parse(s.kind, &serde_json::to_vec(&json!([raw])).unwrap()).unwrap();
        assert!(
            a.commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
    }
    assert_eq!(f.count("resource_observation_history"), 4);
}

#[test]
fn large_cached_snapshots_keep_only_fingerprints_and_observation_references() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut base = snapshot("base", T0, "A");
    // Synthetic placeholder only; no private data in fixtures.
    base.records[0].raw = json!({"private_placeholder": "x".repeat(100_000)});
    a.commit_resource_snapshot(&base).unwrap();
    let mut changed = base.clone();
    changed.token = "changed".into();
    changed.observed_at = T1.into();
    changed.records[0].version = "B".into();
    let committed = a.commit_resource_snapshot(&changed).unwrap();
    assert_eq!(committed.observations.len(), 1);
    let state: String = f
        .db()
        .query_row("SELECT record_json FROM resource_state", [], |r| r.get(0))
        .unwrap();
    // Prove unchanged cycles do not even issue a state UPDATE, including baseline cycles.
    f.db()
        .execute_batch(
            "CREATE TRIGGER reject_unchanged_state BEFORE UPDATE ON resource_state
         WHEN NEW.version=OLD.version BEGIN SELECT RAISE(ABORT,'unchanged state write'); END;",
        )
        .unwrap();
    for cycle in 0..12 {
        let mut cached = changed.clone();
        cached.token = format!("cached-{cycle}");
        cached.observed_at = T2.into();
        cached.baseline = cycle == 0;
        let mut raw = receipt();
        raw.request_key = format!("http-{cycle}");
        raw.observed_at = T2.into();
        if cycle % 2 == 0 {
            raw.status = 304;
            raw.body.clear(); // Cached snapshot is identical after a 304.
        } else {
            cached.records[0].label = "Not a meaningful version change".into();
            cached.records[0].raw["ignored_field"] = json!(cycle);
            raw.body = serde_json::to_vec(&cached.records[0].raw).unwrap();
        }
        a.append_resource_receipt(&raw).unwrap();
        let result = a.commit_resource_snapshot(&cached).unwrap();
        assert!(result.observations.is_empty());
        assert!(!result.replayed);
        assert!(a.commit_resource_snapshot(&cached).unwrap().replayed);
        let body: Vec<u8> = f
            .db()
            .query_row(
                "SELECT body FROM resource_receipts WHERE request_key=?1",
                [&raw.request_key],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(body, raw.body);
    }
    let db = f.db();
    let mut stmt = db
        .prepare("SELECT snapshot_json, observations_json FROM resource_committed_snapshots")
        .unwrap();
    let metadata = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap();
    for row in metadata {
        let (fingerprint, references) = row.unwrap();
        let digest = fingerprint.strip_prefix("version1-sha256:").unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(references.len() < 32);
        let ids: Vec<String> = serde_json::from_str(&references).unwrap();
        assert!(ids.is_empty() || ids == ["resource:1"]);
    }
    assert_eq!(f.count("resource_committed_snapshots"), 14);
    assert_eq!(f.count("resource_observation_history"), 1);
    assert_eq!(f.count("resource_state"), 1);
    assert_eq!(f.count("resource_receipts"), 12);
    let checkpoint: String = db
        .query_row(
            "SELECT last_complete_at FROM resource_stream_checkpoint",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(checkpoint, "2026-01-01T00:00:02.000000000Z");
    drop(a);
    let mut a = f.open();
    assert_eq!(
        db.query_row("SELECT record_json FROM resource_state", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        state
    );
    assert_eq!(
        a.commit_resource_snapshot(&changed).unwrap().observations,
        committed.observations
    );
    assert_eq!(a.activity_page(Some(1), None, 10).unwrap().records.len(), 1);
    // Even raw-only changes with the same record version must conflict for a reused token.
    let mut conflict = changed.clone();
    conflict.records[0].raw["ignored_field"] = json!("different");
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    conflict = changed.clone();
    conflict.records[0].label = "different".into();
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    conflict = changed.clone();
    conflict.baseline = true;
    assert!(a.commit_resource_snapshot(&conflict).is_err());
}

#[test]
fn resource_metadata_upgrade_preserves_hash_replay_and_backfills_only_booleans() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut base = snapshot("base", T0, "A");
    base.baseline = true;
    a.commit_resource_snapshot(&base).unwrap();
    let changed = snapshot("changed", T1, "B");
    let expected = a.commit_resource_snapshot(&changed).unwrap().observations;
    let db = f.db();
    let metadata = || {
        db.query_row(
        "SELECT snapshot_json, observations_json FROM resource_committed_snapshots WHERE token='changed'",
        [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ).unwrap()
    };
    let original = metadata();
    let history: String = db
        .query_row(
            "SELECT observation_json FROM resource_observation_history WHERE id=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "UPDATE resource_committed_snapshots SET snapshot_json=?1 WHERE token='base'",
        [serde_json::to_string(&base).unwrap()],
    )
    .unwrap();
    db.execute_batch("ALTER TABLE resource_committed_snapshots DROP COLUMN baseline;")
        .unwrap();
    for (token, json) in [
        ("absent", "{}"),
        ("numeric", r#"{"baseline":1}"#),
        ("string", r#"{"baseline":"true"}"#),
        ("null", r#"{"baseline":null}"#),
        ("false", r#"{"baseline":false}"#),
        ("invalid", "not-json"),
    ] {
        db.execute(
            "INSERT INTO resource_committed_snapshots
             (host, account_id, repository_id, kind, token, snapshot_json, observations_json)
             SELECT host, account_id, repository_id, kind, ?1, ?2, '[]'
             FROM resource_committed_snapshots WHERE token='base'",
            params![token, json],
        )
        .unwrap();
    }
    drop(a);
    for _ in 0..2 {
        let mut a = f.open();
        assert_eq!(f.baseline("base"), Some(1));
        assert_eq!(f.baseline("false"), Some(0));
        for token in ["changed", "absent", "numeric", "string", "null", "invalid"] {
            assert_eq!(f.baseline(token), None);
        }
        let base_replay = a.commit_resource_snapshot(&base).unwrap();
        assert!(base_replay.replayed);
        assert!(base_replay.observations.is_empty());
        let replay = a.commit_resource_snapshot(&changed).unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.observations, expected);
        assert_eq!(metadata(), original);
        assert_eq!(
            db.query_row(
                "SELECT observation_json FROM resource_observation_history WHERE id=1",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap(),
            history
        );
        assert_eq!(f.baseline("changed"), None);
    }
    let mut a = f.open();
    let next = a
        .commit_resource_snapshot(&snapshot("next", T2, "C"))
        .unwrap();
    assert_eq!(next.observations[0].id, "resource:2");
    assert_eq!(f.baseline("next"), Some(0));
    let (ty, not_null): (String, bool) = db.query_row(
        "SELECT type, \"notnull\" FROM pragma_table_info('resource_committed_snapshots') WHERE name='baseline'",
        [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!(ty, "INTEGER");
    assert!(!not_null);
}

#[test]
fn reference_replay_normalizes_prototype_history_ids_without_rewriting_them() {
    let f = Fixture::new();
    let mut a = f.open();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    let changed = snapshot("changed", T1, "B");
    let expected = a.commit_resource_snapshot(&changed).unwrap().observations;
    let mut legacy = expected[0].clone();
    legacy.id = "1".into();
    let json = serde_json::to_string(&legacy).unwrap();
    f.db()
        .execute(
            "UPDATE resource_observation_history SET observation_json=?1 WHERE id=1",
            [&json],
        )
        .unwrap();
    drop(a);
    let mut a = f.open();
    assert_eq!(
        a.commit_resource_snapshot(&changed).unwrap().observations,
        expected
    );
    assert_eq!(
        f.db()
            .query_row(
                "SELECT observation_json FROM resource_observation_history",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        json
    );
}

#[test]
fn raw_receipts_are_byte_exact_idempotent_and_independent() {
    let f = Fixture::new();
    let mut a = f.open();
    let r = receipt();
    a.append_resource_receipt(&r).unwrap();
    a.append_resource_receipt(&r).unwrap();
    let stored: (Vec<u8>, u16, String, String, String) = f
        .db()
        .query_row(
            "SELECT body,status,endpoint,etag,scope_json FROM resource_receipts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(stored.0, r.body);
    assert_eq!(stored.1, 200);
    assert_eq!(stored.2, r.endpoint);
    assert_eq!(stored.3, r.etag.unwrap());
    assert_eq!(
        serde_json::from_str::<ResourceScope>(&stored.4).unwrap(),
        r.scope
    );
    let mut changed = receipt();
    changed.body.push(0);
    assert!(a.append_resource_receipt(&changed).is_err());
    changed = receipt();
    changed.status = 304;
    assert!(a.append_resource_receipt(&changed).is_err());
    assert_eq!(f.count("resource_receipts"), 1);
    drop(a);
    assert!(
        f.open()
            .activity_page(Some(1), None, 10)
            .unwrap()
            .records
            .is_empty()
    );
}

#[test]
fn receipt_request_keys_are_scoped_and_failed_inserts_leave_prior_bytes_intact() {
    let f = Fixture::new();
    let mut a = f.open();
    let original = receipt();
    a.append_resource_receipt(&original).unwrap();
    for (account, repository, kind) in [
        (3, 2, ResourceKind::Branches),
        (1, 4, ResourceKind::Branches),
        (1, 2, ResourceKind::Issues),
    ] {
        let mut r = original.clone();
        r.scope.account_id = account;
        r.scope.repository_id = repository;
        r.kind = kind;
        r.endpoint = kind.endpoint(&r.scope, 1).unwrap();
        r.body = b"different scoped response".to_vec();
        a.append_resource_receipt(&r).unwrap();
    }
    f.db()
        .execute_batch(
            "CREATE TRIGGER fail_receipt BEFORE INSERT ON resource_receipts
        WHEN NEW.request_key='fail' BEGIN SELECT RAISE(ABORT,'failed raw insert'); END;",
        )
        .unwrap();
    let mut fail = original.clone();
    fail.request_key = "fail".into();
    assert!(a.append_resource_receipt(&fail).is_err());
    a.append_resource_receipt(&original).unwrap();
    assert_eq!(f.count("resource_receipts"), 4);
}

#[test]
fn baseline_restart_same_version_and_a_b_a_durable_ids() {
    let f = Fixture::new();
    let mut a = f.open();
    assert!(
        a.commit_resource_snapshot(&snapshot("base", T0, "A"))
            .unwrap()
            .observations
            .is_empty()
    );
    drop(a);
    let mut a = f.open();
    assert!(
        a.commit_resource_snapshot(&snapshot("same", T1, "A"))
            .unwrap()
            .observations
            .is_empty()
    );
    let b = snapshot("B", T1, "B");
    let result = a.commit_resource_snapshot(&b).unwrap();
    assert!(!result.replayed);
    assert_eq!(result.observations.len(), 1);
    assert_eq!(result.observations[0].change, ResourceChange::Changed);
    assert_eq!(result.observations[0].observed_at, T1);
    assert_eq!(result.observations[0].source_updated_at, None);
    let replay = a.commit_resource_snapshot(&b).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.observations, result.observations);
    let back = a
        .commit_resource_snapshot(&snapshot("back", T1, "A"))
        .unwrap();
    assert_eq!(back.observations.len(), 1);
    assert_ne!(back.observations[0].id, result.observations[0].id);
    let mut baseline = snapshot("restart", T2, "C");
    baseline.baseline = true;
    assert!(
        a.commit_resource_snapshot(&baseline)
            .unwrap()
            .observations
            .is_empty()
    );
    drop(a);
    let mut a = f.open();
    assert!(a.commit_resource_snapshot(&b).unwrap().replayed);
    assert_eq!(f.baseline("base"), Some(1));
    assert_eq!(f.baseline("same"), Some(0));
    assert_eq!(f.baseline("B"), Some(0));
    assert_eq!(f.baseline("back"), Some(0));
    assert_eq!(f.baseline("restart"), Some(1));
    for token in ["base", "restart"] {
        let references: String = f
            .db()
            .query_row(
                "SELECT observations_json FROM resource_committed_snapshots WHERE token=?1",
                [token],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(references, "[]");
    }
    assert_eq!(f.count("resource_observation_history"), 2);
    assert_eq!(f.count("resource_state"), 1);
    assert!(a.activity_page(None, None, 10).unwrap().records.is_empty());
    assert!(
        a.activity_page(Some(9), None, 10)
            .unwrap()
            .records
            .is_empty()
    );
    assert_eq!(a.activity_page(Some(1), None, 10).unwrap().records.len(), 2);
}

#[test]
fn missing_checkpoint_stores_effective_baseline_even_when_input_is_false() {
    let f = Fixture::new();
    let mut a = f.open();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    f.db()
        .execute("DELETE FROM resource_stream_checkpoint", [])
        .unwrap();
    let forced = snapshot("forced", T1, "B");
    assert!(!forced.baseline);
    let committed = a.commit_resource_snapshot(&forced).unwrap();
    assert!(!committed.replayed);
    assert!(committed.observations.is_empty());
    assert_eq!(f.baseline("forced"), Some(1));
    drop(a);
    let mut a = f.open();
    let replay = a.commit_resource_snapshot(&forced).unwrap();
    assert!(replay.replayed);
    assert!(replay.observations.is_empty());
    assert_eq!(f.baseline("forced"), Some(1));
    assert_eq!(f.count("resource_observation_history"), 0);
}

#[test]
fn tokens_conflict_without_advancing_and_duplicate_keys_are_rejected() {
    let f = Fixture::new();
    let mut a = f.open();
    let s = snapshot("one", T0, "A");
    a.commit_resource_snapshot(&s).unwrap();
    let mut conflict = snapshot("one", T2, "B");
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    conflict.token = "two".into();
    conflict.records.push(conflict.records[0].clone());
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    conflict.records[1].version = "other".into();
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    assert_eq!(f.count("resource_committed_snapshots"), 1);
    let checkpoint: String = f
        .db()
        .query_row(
            "SELECT last_complete_at FROM resource_stream_checkpoint",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(checkpoint, "2026-01-01T00:00:00.000000000Z");
    assert_eq!(
        a.commit_resource_snapshot(&snapshot("valid", T1, "B"))
            .unwrap()
            .observations
            .len(),
        1
    );
}

#[test]
fn scope_identity_is_account_repo_kind_not_repository_name() {
    let f = Fixture::new();
    let mut a = f.open();
    let base = snapshot("same-token", T0, "A");
    a.commit_resource_snapshot(&base).unwrap();
    for (account, repo, kind) in [
        (3, 2, ResourceKind::Branches),
        (1, 4, ResourceKind::Branches),
        (1, 2, ResourceKind::Issues),
    ] {
        let mut s = base.clone();
        s.scope.account_id = account;
        s.scope.repository_id = repo;
        s.kind = kind;
        if kind != ResourceKind::Branches {
            s.records[0].key = "10".into();
        }
        assert!(
            a.commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
    }
    let mut renamed = snapshot("renamed", T1, "B");
    renamed.scope.repository_name = "new-owner/new-name".into();
    let result = a.commit_resource_snapshot(&renamed).unwrap();
    assert_eq!(result.observations.len(), 1);
    assert_eq!(
        result.observations[0].scope.repository_name,
        "new-owner/new-name"
    );
    assert_eq!(f.count("resource_state"), 4);
    // A renamed branch is a genuinely new native key, not a repository rename.
    renamed.token = "new-branch".into();
    renamed.records[0].key = "renamed-main".into();
    assert_eq!(
        a.commit_resource_snapshot(&renamed).unwrap().observations[0].change,
        ResourceChange::Appeared
    );
    assert_eq!(f.count("resource_state"), 5);
}

#[test]
fn recent_windows_seed_old_unknown_keys_quietly_and_retain_unseen_state() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut s = snapshot("base", "2026-01-01T01:00:00+01:00", "A");
    s.kind = ResourceKind::Issues;
    s.records[0].key = "1".into();
    s.records[0].created_at = Some("2025-12-31T23:59:59Z".into());
    a.commit_resource_snapshot(&s).unwrap();
    s.token = "next".into();
    s.observed_at = T1.into();
    s.records[0].key = "2".into(); // Unknown but old: quiet.
    let mut new = s.records[0].clone();
    new.key = "3".into();
    new.created_at = Some("2026-01-01T00:00:00.500Z".into()); // Z vs fraction lexical order would be wrong.
    new.updated_at = Some("2026-01-01T00:00:00.900Z".into());
    s.records.push(new);
    let result = a.commit_resource_snapshot(&s).unwrap();
    assert_eq!(result.observations.len(), 1);
    assert_eq!(result.observations[0].key, "3");
    assert_eq!(
        result.observations[0].source_updated_at.as_deref(),
        Some("2026-01-01T00:00:00.900Z")
    );
    assert_eq!(result.observations[0].observed_at, T1);
    s.token = "empty".into();
    s.observed_at = T2.into();
    s.records.clear();
    a.commit_resource_snapshot(&s).unwrap();
    assert_eq!(f.count("resource_state"), 3);
    let mut known = snapshot("known", T2, "B");
    known.kind = ResourceKind::Issues;
    known.records[0].key = "1".into();
    assert_eq!(
        a.commit_resource_snapshot(&known).unwrap().observations[0].change,
        ResourceChange::Changed
    );
}

#[test]
fn failed_commit_rolls_back_every_derived_write_but_not_raw_receipts() {
    let f = Fixture::new();
    let mut a = f.open();
    a.append_resource_receipt(&receipt()).unwrap();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    f.db()
        .execute_batch(
            "CREATE TRIGGER reject_checkpoint BEFORE UPDATE ON resource_stream_checkpoint
        BEGIN SELECT RAISE(ABORT, 'fail after state/history writes'); END;",
        )
        .unwrap();
    let change = snapshot("change", T1, "B");
    assert!(a.commit_resource_snapshot(&change).is_err());
    assert_eq!(f.count("resource_receipts"), 1);
    assert_eq!(f.count("resource_observation_history"), 0);
    assert_eq!(f.count("resource_committed_snapshots"), 1);
    let version: String = f
        .db()
        .query_row("SELECT version FROM resource_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, "A");
    f.db()
        .execute_batch("DROP TRIGGER reject_checkpoint")
        .unwrap();
    assert_eq!(
        a.commit_resource_snapshot(&change)
            .unwrap()
            .observations
            .len(),
        1
    );
}

#[test]
fn birth_eligibility_uses_full_precision_and_baseline_seeds_new_keys() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut base = snapshot("base", "2026-01-01T00:00:00.0005Z", "A");
    base.kind = ResourceKind::Issues;
    base.records[0].key = "1".into();
    a.commit_resource_snapshot(&base).unwrap();
    let mut next = base.clone();
    next.token = "next".into();
    next.observed_at = T1.into();
    next.records[0].key = "2".into();
    next.records[0].created_at = Some("2026-01-01T00:00:00.0006Z".into());
    let mut older = next.records[0].clone();
    older.key = "3".into();
    older.created_at = Some("2026-01-01T00:00:00.0004Z".into());
    next.records.push(older);
    let result = a.commit_resource_snapshot(&next).unwrap();
    assert_eq!(result.observations.len(), 1);
    assert_eq!(result.observations[0].key, "2");
    next.token = "restart".into();
    next.baseline = true;
    next.observed_at = T2.into();
    next.records[0].key = "4".into();
    next.records[0].created_at = Some(T2.into());
    assert!(
        a.commit_resource_snapshot(&next)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.count("resource_state"), 4);
    let mut stale = snapshot("stale", T0, "X");
    stale.kind = ResourceKind::Issues;
    stale.records[0].key = "1".into();
    assert!(
        a.commit_resource_snapshot(&stale)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.baseline("stale"), Some(1));
}

#[test]
fn clock_rollback_keeps_checkpoint_history_replay_and_birth_eligibility() {
    let f = Fixture::new();
    let mut a = f.open();
    let mut base = snapshot("base", T0, "A");
    base.kind = ResourceKind::Issues;
    base.records[0].key = "1".into();
    a.commit_resource_snapshot(&base).unwrap();
    let mut changed = base.clone();
    changed.token = "changed".into();
    changed.observed_at = "2026-01-01T00:00:02.0005Z".into();
    changed.records[0].version = "B".into();
    changed.records[0].updated_at = Some(T1.into());
    let historical = a.commit_resource_snapshot(&changed).unwrap().observations;
    assert_eq!(historical.len(), 1);
    let checkpoint: String = f
        .db()
        .query_row(
            "SELECT last_complete_at FROM resource_stream_checkpoint",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut rollback = changed.clone();
    rollback.token = "rollback".into();
    rollback.observed_at = T1.into();
    rollback.records[0].version = "C".into();
    assert!(
        a.commit_resource_snapshot(&rollback)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.baseline("rollback"), Some(1));
    drop(a);
    let mut a = f.open();
    assert!(a.commit_resource_snapshot(&rollback).unwrap().replayed);
    let mut conflict = rollback.clone();
    conflict.records[0].version = "conflict".into();
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    // A second rollback after restart is still quiet, even within the same millisecond.
    rollback.token = "still-behind".into();
    rollback.observed_at = "2026-01-01T00:00:02.0004Z".into();
    rollback.records[0].version = "D".into();
    assert!(
        a.commit_resource_snapshot(&rollback)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.baseline("still-behind"), Some(1));
    let retained: String = f
        .db()
        .query_row(
            "SELECT last_complete_at FROM resource_stream_checkpoint",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(retained, checkpoint);
    assert_eq!(
        a.commit_resource_snapshot(&changed).unwrap().observations,
        historical
    );
    assert_eq!(f.count("resource_observation_history"), 1);
    // Recovery must not treat an issue born before the high-water mark as new.
    rollback.token = "recovered".into();
    rollback.observed_at = "2026-01-01T00:00:03Z".into();
    rollback.records[0].key = "2".into();
    rollback.records[0].created_at = Some(T2.into());
    assert!(
        a.commit_resource_snapshot(&rollback)
            .unwrap()
            .observations
            .is_empty()
    );
    assert_eq!(f.baseline("recovered"), Some(0));
    rollback.token = "healthy".into();
    rollback.observed_at = "2026-01-01T00:00:04Z".into();
    rollback.records[0].version = "E".into();
    let healthy = a.commit_resource_snapshot(&rollback).unwrap().observations;
    assert_eq!(healthy.len(), 1);
    assert_eq!(healthy[0].observed_at, rollback.observed_at);
    assert_eq!(healthy[0].source_updated_at, Some(T1.into()));
}

#[test]
fn every_nonbranch_kind_uses_birth_eligibility_and_known_versions() {
    let f = Fixture::new();
    let mut a = f.open();
    for kind in ResourceKind::ALL
        .into_iter()
        .filter(|k| *k != ResourceKind::Branches)
    {
        let mut base = snapshot("base", T0, "A");
        base.kind = kind;
        base.records[0].key = "1".into();
        a.commit_resource_snapshot(&base).unwrap();
        let mut changed = base.clone();
        changed.token = "changed".into();
        changed.observed_at = T1.into();
        changed.records[0].version = "B".into();
        assert_eq!(
            a.commit_resource_snapshot(&changed).unwrap().observations[0].change,
            ResourceChange::Changed
        );
        changed.token = "new".into();
        changed.observed_at = T2.into();
        changed.records[0].key = "2".into();
        changed.records[0].created_at = Some(T2.into());
        if kind == ResourceKind::Releases {
            changed.records[0].raw = json!({"draft":false,"published_at":T2});
        }
        assert_eq!(
            a.commit_resource_snapshot(&changed).unwrap().observations[0].change,
            ResourceChange::Appeared
        );
    }
    assert_eq!(f.count("resource_observation_history"), 12);
}

#[test]
fn concurrent_token_replays_commit_once() {
    let f = Fixture::new();
    let mut a = f.open();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    let first = f.open();
    let second = f.open();
    let threads: Vec<_> = [first, second]
        .into_iter()
        .map(|mut archive| {
            std::thread::spawn(move || {
                archive
                    .commit_resource_snapshot(&snapshot("change", T1, "B"))
                    .unwrap()
            })
        })
        .collect();
    let results: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_ne!(results[0].replayed, results[1].replayed);
    assert_eq!(results[0].observations, results[1].observations);
    assert_eq!(f.count("resource_observation_history"), 1);
}

#[test]
fn invalid_boundary_inputs_do_not_write() {
    let f = Fixture::new();
    let mut a = f.open();
    for mutate in [
        |s: &mut ResourceSnapshot| s.scope.account_id = 0,
        |s: &mut ResourceSnapshot| s.scope.repository_name = "../repo".into(),
        |s: &mut ResourceSnapshot| s.observed_at = "yesterday".into(),
        |s: &mut ResourceSnapshot| s.token = "".into(),
        |s: &mut ResourceSnapshot| s.records[0].key = "\n".into(),
        |s: &mut ResourceSnapshot| s.records[0].updated_at = Some("not-time".into()),
        |s: &mut ResourceSnapshot| {
            s.kind = ResourceKind::Issues;
            s.records[0].key = "01".into();
        },
    ] {
        let mut s = snapshot("bad", T0, "A");
        mutate(&mut s);
        assert!(a.commit_resource_snapshot(&s).is_err());
    }
    for mutate in [
        |r: &mut ResourceReceipt| r.endpoint = "/user".into(),
        |r: &mut ResourceReceipt| r.scope.host = "other.host".into(),
        |r: &mut ResourceReceipt| r.status = 0,
        |r: &mut ResourceReceipt| r.observed_at = "bad".into(),
    ] {
        let mut r = receipt();
        mutate(&mut r);
        assert!(a.append_resource_receipt(&r).is_err());
    }
    assert_eq!(f.count("resource_committed_snapshots"), 0);
    assert_eq!(f.count("resource_receipts"), 0);
}

fn event(id: &str, time: &str) -> serde_json::Value {
    json!({"id":id,"type":"PushEvent","created_at":time,"actor":{"id":1,"login":"alice"},
        "repo":{"id":2,"name":"owner/repo"},"payload":{}})
}
#[test]
fn mixed_pagination_normalizes_utc_millis_and_namespaces_ties() {
    let f = Fixture::new();
    let mut a = f.open();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    let obs = a
        .commit_resource_snapshot(&snapshot("b", T1, "B"))
        .unwrap()
        .observations
        .remove(0);
    a.append(
        "github",
        "live",
        &[
            event("1", T1),
            event("fraction", "2026-01-01T00:00:01.500Z"),
            event("offset", "2026-01-01T01:00:00+01:00"),
            event("submillis", "2026-01-01T00:00:01.0009Z"),
        ],
    )
    .unwrap();
    let full = a.activity_page(Some(1), None, 100).unwrap();
    assert_eq!(full.records.len(), 5);
    assert_eq!(full.records[0].id(), "fraction");
    assert!(matches!(&full.records[1], ActivityRecord::Resource(_)));
    assert_eq!(full.records.last().unwrap().id(), "offset");
    let mut cursor = None;
    let mut seen = Vec::new();
    let mut keys = Vec::new();
    loop {
        let page = a.activity_page(Some(1), cursor.as_ref(), 1).unwrap();
        seen.extend(
            page.records
                .iter()
                .map(|r| format!("{}:{}", r.kind(), r.id())),
        );
        if let Some(next) = page.next {
            keys.push(next.stable_key.clone());
            cursor = Some(next);
        } else {
            break;
        }
    }
    assert_eq!(
        seen,
        full.records
            .iter()
            .map(|r| format!("{}:{}", r.kind(), r.id()))
            .collect::<Vec<_>>()
    );
    assert_eq!(obs.id, "resource:1");
    assert!(keys.iter().any(|k| k == "resource:00000000000000000001"));
    assert!(keys.iter().any(|k| k.starts_with("event:")));
    assert_eq!(a.activity_page(None, None, 100).unwrap().records.len(), 4);
    assert!(
        a.activity_page(Some(1), None, 0)
            .unwrap()
            .records
            .is_empty()
    );
    // A newer receipt can update payload, but must not move the legacy first sort key.
    a.append("github", "live", &[event("offset", T2)]).unwrap();
    assert_eq!(
        a.activity_page(None, None, 100)
            .unwrap()
            .records
            .last()
            .unwrap()
            .id(),
        "offset"
    );
}

#[test]
fn observation_identity_survives_archive_feed_and_snapshot_replay() {
    let f = Fixture::new();
    let mut a = f.open();
    a.append("github", "live", &[event("1", T1)]).unwrap();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    let changed = snapshot("changed", T1, "B");
    let committed = a.commit_resource_snapshot(&changed).unwrap();
    assert_eq!(committed.observations[0].id, "resource:1");
    let stored: (i64, String) = f
        .db()
        .query_row(
            "SELECT id, observation_json FROM resource_observation_history",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored.0, 1);
    assert_eq!(
        serde_json::from_str::<ResourceObservation>(&stored.1).unwrap(),
        committed.observations[0]
    );
    let replay_json: String = f
        .db()
        .query_row(
            "SELECT observations_json FROM resource_committed_snapshots WHERE token='changed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&replay_json).unwrap(),
        vec!["resource:1"]
    );
    drop(a);
    let mut a = f.open();
    assert_eq!(
        a.commit_resource_snapshot(&changed).unwrap().observations,
        committed.observations
    );
    let page = a.activity_page(Some(1), None, 10).unwrap();
    let mut feed = Feed::default();
    feed.ingest_records(page.records.clone(), EventOrigin::Captured);
    feed.ingest_records(page.records, EventOrigin::Captured);
    assert_eq!(feed.events.len(), 2);
    let eligible: std::collections::BTreeSet<_> = committed
        .observations
        .iter()
        .map(|o| o.id.as_str())
        .collect();
    let selected: Vec<_> = feed
        .events
        .iter()
        .filter(|e| eligible.contains(e.event.id()))
        .collect();
    assert_eq!(selected.len(), 1);
    assert!(matches!(selected[0].event, ActivityRecord::Resource(_)));
    assert!(
        feed.events
            .iter()
            .any(|e| matches!(&e.event, ActivityRecord::Event(e) if e.id() == "1"))
    );

    // The SQL sequence is global, not scoped to an account/repository/kind.
    let mut other = snapshot("other-base", T0, "A");
    other.scope.account_id = 3;
    a.commit_resource_snapshot(&other).unwrap();
    other.token = "other-change".into();
    other.observed_at = T1.into();
    other.records[0].version = "B".into();
    assert_eq!(
        a.commit_resource_snapshot(&other).unwrap().observations[0].id,
        "resource:2"
    );
}

#[test]
fn prototype_numeric_observations_normalize_on_read_and_replay_only() {
    let f = Fixture::new();
    let mut a = f.open();
    let raw_event = event("1", "2026-01-01T01:00:01+01:00");
    a.append("github", "live", std::slice::from_ref(&raw_event))
        .unwrap();
    let raw_receipt = receipt();
    a.append_resource_receipt(&raw_receipt).unwrap();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    let mut changed = snapshot("changed", T1, "B");
    let mut second = changed.records[0].clone();
    second.key = "second".into();
    changed.records.push(second);
    let canonical = a.commit_resource_snapshot(&changed).unwrap().observations;
    assert_eq!(
        canonical.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
        ["resource:1", "resource:2"]
    );
    // Model a prototype DB with a numeric ID alongside an already namespaced ID.
    let mut prototype = canonical.clone();
    prototype[0].id = "1".into();
    let prototype_json = serde_json::to_string(&prototype).unwrap();
    let history_json = serde_json::to_string(&prototype[0]).unwrap();
    let db = f.db();
    db.execute(
        "UPDATE resource_observation_history SET observation_json=?1 WHERE id=1",
        [&history_json],
    )
    .unwrap();
    db.execute(
        "UPDATE resource_committed_snapshots SET observations_json=?1, snapshot_json=?2
         WHERE token='changed'",
        params![prototype_json, serde_json::to_string(&changed).unwrap()],
    )
    .unwrap();
    // Upgrade the original resource table: fingerprints remain unknown, while
    // prototype JSON supplies only its explicit boolean. Neither payload is rewritten.
    db.execute_batch("ALTER TABLE resource_committed_snapshots DROP COLUMN baseline;")
        .unwrap();
    drop(a);
    let mut a = f.open();
    assert_eq!(f.baseline("base"), None);
    assert_eq!(f.baseline("changed"), Some(0));
    assert!(
        a.commit_resource_snapshot(&snapshot("base", T0, "A"))
            .unwrap()
            .replayed
    );
    assert_eq!(f.baseline("base"), None);
    let mut conflict = changed.clone();
    conflict.records[0].raw = json!({"different": true});
    assert!(a.commit_resource_snapshot(&conflict).is_err());
    for _ in 0..2 {
        let replay = a.commit_resource_snapshot(&changed).unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.observations, canonical);
        let first = a.activity_page(Some(1), None, 1).unwrap();
        assert_eq!(first.records[0].id(), "resource:2");
        let cursor = first.next.unwrap();
        assert_eq!(cursor.sort_at, "2026-01-01T00:00:01.000Z");
        assert_eq!(cursor.stable_key, "resource:00000000000000000002");
        let second = a.activity_page(Some(1), Some(&cursor), 1).unwrap();
        assert_eq!(second.records.len(), 1);
        assert!(matches!(&second.records[0], ActivityRecord::Resource(o) if o == &canonical[0]));
        let last = a.activity_page(Some(1), second.next.as_ref(), 1).unwrap();
        assert_eq!(last.records[0].id(), "1");
        assert!(last.next.is_none());
        let mut feed = Feed::default();
        feed.ingest_records(
            a.activity_page(Some(1), None, 10).unwrap().records,
            EventOrigin::Captured,
        );
        assert_eq!(feed.events.len(), 3);
    }
    assert_eq!(
        db.query_row(
            "SELECT observation_json FROM resource_observation_history WHERE id=1",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        history_json
    );
    assert_eq!(
        db.query_row(
            "SELECT observations_json FROM resource_committed_snapshots WHERE token='changed'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        prototype_json
    );
    assert_eq!(a.recent("github", "live", 10).unwrap(), vec![raw_event]);
    assert_eq!(
        db.query_row("SELECT receipt_json FROM resource_receipts", [], |r| r
            .get::<_, String>(
            0
        ))
        .unwrap(),
        serde_json::to_string(&raw_receipt).unwrap()
    );
}

#[test]
fn old_schema_upgrade_and_old_reader_sql_remain_compatible() {
    let f = Fixture::new();
    let db = f.db();
    db.execute_batch(
        "CREATE TABLE event_receipts(id INTEGER PRIMARY KEY, received_at_unix_ms INTEGER NOT NULL,
        source TEXT NOT NULL, origin TEXT NOT NULL, event_json TEXT NOT NULL);",
    )
    .unwrap();
    let old = event("old", T0).to_string();
    db.execute(
        "INSERT INTO event_receipts VALUES(1,123,'github','live',?1)",
        [&old],
    )
    .unwrap();
    let mut a = f.open();
    a.append_supplementary_events("github", &[event("supplementary", T1), event("old", T2)])
        .unwrap();
    a.commit_resource_snapshot(&snapshot("base", T0, "A"))
        .unwrap();
    a.commit_resource_snapshot(&snapshot("b", T1, "B")).unwrap();
    assert_eq!(a.github_page(None, 100).unwrap().events.len(), 1);
    assert_eq!(
        a.activity_page(Some(1), None, 100).unwrap().records.len(),
        2
    );
    drop(a);
    // Reproduce the old reader's SQL from a clean lazy-index state, after upgrade.
    db.execute_batch(
        "DELETE FROM github_event_history; UPDATE archive_index_state SET last_receipt_id=0;
        INSERT INTO github_event_history(event_id,receipt_id,created_at)
        SELECT json_extract(event_json,'$.id'),id,json_extract(event_json,'$.created_at')
        FROM event_receipts WHERE source='github' AND origin='live';",
    )
    .unwrap();
    let rows: Vec<(String, String)> = db
        .prepare(
            "SELECT h.event_id,r.event_json FROM github_event_history h
        JOIN event_receipts r ON r.id=h.receipt_id ORDER BY h.created_at DESC,h.event_id DESC",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(rows, vec![("old".into(), old.clone())]);
    assert_eq!(
        db.query_row(
            "SELECT event_json FROM event_receipts WHERE id=1",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        old
    );
    db.execute("INSERT INTO event_receipts(received_at_unix_ms,source,origin,event_json) VALUES(124,'github','live',?1)",
        params![event("old-writer",T2).to_string()]).unwrap();
    assert_eq!(f.open().github_page(None, 100).unwrap().events.len(), 2);
}

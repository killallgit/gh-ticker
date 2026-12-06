use gh_ticker::event_archive::EventArchive;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestPath(PathBuf);

impl TestPath {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "gh-ticker-event-archive-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        Self(directory.join("events.sqlite3"))
    }
}

impl Drop for TestPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

#[test]
fn normal_and_mock_archives_are_isolated() {
    let normal = EventArchive::default_path(false).unwrap();
    let mock = EventArchive::default_path(true).unwrap();
    assert!(normal.is_absolute());
    assert_eq!(normal.parent(), mock.parent());
    assert_ne!(normal, mock);
    assert_eq!(normal.file_name().unwrap(), "events.sqlite3");
    assert_eq!(mock.file_name().unwrap(), "mock-events.sqlite3");
}

#[test]
fn reopening_preserves_old_and_new_receipts() {
    let path = TestPath::new();
    {
        let mut archive = EventArchive::open(&path.0).unwrap();
        archive
            .append("github", "poll", &[json!({"id": "old"})])
            .unwrap();
    }
    {
        let mut archive = EventArchive::open(&path.0).unwrap();
        archive
            .append("github", "poll", &[json!({"id": "new"})])
            .unwrap();
    }
    let archive = EventArchive::open(&path.0).unwrap();
    assert_eq!(
        archive.recent("github", "poll", 10).unwrap(),
        vec![json!({"id": "new"}), json!({"id": "old"})]
    );
}

#[test]
fn multiple_connections_append_without_losing_rows() {
    let path = TestPath::new();
    let first = EventArchive::open(&path.0).unwrap();
    let second = EventArchive::open(&path.0).unwrap();
    let threads: Vec<_> = [first, second]
        .into_iter()
        .enumerate()
        .map(|(writer, mut archive)| {
            std::thread::spawn(move || {
                for receipt in 0..50 {
                    archive
                        .append("github", "poll", &[json!([writer, receipt])])
                        .unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let archive = EventArchive::open(&path.0).unwrap();
    let mut actual = archive.recent("github", "poll", 200).unwrap();
    let mut expected: Vec<Value> = (0..2)
        .flat_map(|writer| (0..50).map(move |receipt| json!([writer, receipt])))
        .collect();
    actual.sort_by_key(Value::to_string);
    expected.sort_by_key(Value::to_string);
    assert_eq!(actual, expected);
}

#[test]
fn duplicates_unknown_types_and_raw_fields_are_preserved() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let event = json!({
        "id": "same", "type": "FutureEvent", "unknown": {"nested": [null, true, 42]},
        "payload": {"unrecognized": "é\n\""}
    });
    archive
        .append("github", "poll", &[event.clone(), event.clone()])
        .unwrap();
    archive
        .append("github", "poll", std::slice::from_ref(&event))
        .unwrap();
    assert_eq!(
        archive.recent("github", "poll", 10).unwrap(),
        vec![event; 3]
    );
}

#[test]
fn recent_filters_source_and_origin_and_limits_newest_first() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    archive
        .append("github", "poll", &[json!(1), json!(2), json!(3)])
        .unwrap();
    archive.append("other", "poll", &[json!(4)]).unwrap();
    archive.append("github", "webhook", &[json!(5)]).unwrap();
    assert_eq!(
        archive.recent("github", "poll", 2).unwrap(),
        vec![json!(3), json!(2)]
    );
    assert!(archive.recent("github", "poll", 0).unwrap().is_empty());
    assert!(archive.recent("missing", "poll", 10).unwrap().is_empty());
    assert_eq!(
        archive.recent("github", "webhook", 10).unwrap(),
        vec![json!(5)]
    );
}

#[test]
fn malformed_provider_payloads_are_retained() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let events = vec![
        json!(null),
        json!(false),
        json!(123),
        json!("not an event"),
        json!([]),
        json!({}),
        json!({"id": [], "type": 7, "payload": null}),
    ];
    archive.append("github", "poll", &events).unwrap();
    archive.append("github", "poll", &[]).unwrap();
    assert_eq!(
        archive.recent("github", "poll", usize::MAX).unwrap(),
        events.into_iter().rev().collect::<Vec<_>>()
    );
}

#[test]
fn a_failed_batch_does_not_append_partial_receipts() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    archive
        .append("github", "poll", &[json!("existing")])
        .unwrap();
    let connection = rusqlite::Connection::open(&path.0).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_receipt BEFORE INSERT ON event_receipts
         WHEN NEW.event_json = '2' BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    assert!(
        archive
            .append("github", "poll", &[json!(1), json!(2)])
            .is_err()
    );
    assert_eq!(
        archive.recent("github", "poll", 10).unwrap(),
        vec![json!("existing")]
    );
}

#[test]
fn opening_corrupt_data_does_not_replace_it() {
    let path = TestPath::new();
    let original = b"not a SQLite database; preserve these bytes";
    std::fs::write(&path.0, original).unwrap();
    assert!(EventArchive::open(&path.0).is_err());
    assert_eq!(std::fs::read(&path.0).unwrap(), original);
}

fn github_event(id: &str, created_at: &str) -> Value {
    json!({
        "id": id, "type": "PushEvent", "created_at": created_at,
        "actor": {"id": 1, "login": "alice"},
        "repo": {"id": 2, "name": "alice/repo"}, "payload": {}
    })
}

#[test]
fn unseen_github_ids_catches_up_before_append_and_remembers_valid_receipts_on_reopen() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let ids = vec![
        "known".into(),
        "external".into(),
        "new".into(),
        "invalid".into(),
        "malformed".into(),
        "new".into(),
    ];
    assert_eq!(
        archive.unseen_github_ids(&ids).unwrap(),
        ids.iter().cloned().collect()
    );
    let known = github_event("known", "2026-01-01T00:00:00Z");
    archive
        .append("github", "live", &[known.clone(), known])
        .unwrap();
    let connection = rusqlite::Connection::open(&path.0).unwrap();
    for raw in [
        github_event("external", "2026-01-02T00:00:00Z").to_string(),
        json!({"id": "invalid"}).to_string(),
        "{\"id\":\"malformed\",".to_owned(),
    ] {
        connection.execute(
            "INSERT INTO event_receipts (received_at_unix_ms, source, origin, event_json) VALUES (123, 'github', 'live', ?1)",
            [raw],
        ).unwrap();
    }
    let snapshot = || {
        connection
            .prepare("SELECT id, event_json FROM event_receipts ORDER BY id")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let before = snapshot();
    let expected = ["new", "invalid", "malformed"]
        .map(String::from)
        .into_iter()
        .collect();
    assert_eq!(archive.unseen_github_ids(&ids).unwrap(), expected);
    assert_eq!(snapshot(), before);
    drop(archive);
    let mut reopened = EventArchive::open(&path.0).unwrap();
    assert_eq!(reopened.unseen_github_ids(&ids).unwrap(), expected);
    assert_eq!(snapshot(), before);
    reopened
        .append(
            "github",
            "live",
            &[github_event("new", "2026-01-03T00:00:00Z")],
        )
        .unwrap();
    assert_eq!(
        reopened.unseen_github_ids(&ids).unwrap(),
        ["invalid", "malformed"]
            .map(String::from)
            .into_iter()
            .collect()
    );
    assert_eq!(snapshot().len(), before.len() + 1);
    assert_eq!(&snapshot()[..before.len()], before.as_slice());
}

#[test]
fn github_pages_count_unique_events_and_break_timestamp_ties() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let events: Vec<_> = ["a", "c", "b", "c", "b", "c"]
        .map(|id| github_event(id, "2026-01-01T00:00:00Z"))
        .into();
    archive.append("github", "live", &events).unwrap();
    let first = archive.github_page(None, 2).unwrap();
    assert_eq!(
        first.events.iter().map(|e| e.id()).collect::<Vec<_>>(),
        ["c", "b"]
    );
    let cursor = first.next.unwrap();
    assert_eq!(cursor, cursor.clone());
    let last = archive.github_page(Some(&cursor), 2).unwrap();
    assert_eq!(
        last.events.iter().map(|e| e.id()).collect::<Vec<_>>(),
        ["a"]
    );
    assert!(last.next.is_none());
    assert_eq!(archive.recent("github", "live", 100).unwrap().len(), 6);
    let empty = archive.github_page(None, 0).unwrap();
    assert!(empty.events.is_empty());
    assert!(empty.next.is_none());
}

#[test]
fn github_pages_ignore_invalid_and_nonlive_receipts_without_losing_raw_data() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let event = github_event("valid", "2026-01-01T00:00:00Z");
    let raw = vec![event.clone(), json!(null), json!({"id": "invalid"})];
    archive.append("github", "live", &raw).unwrap();
    archive
        .append("github", "captured", std::slice::from_ref(&event))
        .unwrap();
    archive
        .append("other", "live", std::slice::from_ref(&event))
        .unwrap();
    let page = archive.github_page(None, 10).unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0].raw(), &event);
    assert!(page.next.is_none());
    assert_eq!(
        archive.recent("github", "live", 10).unwrap(),
        raw.into_iter().rev().collect::<Vec<_>>()
    );
    assert_eq!(
        archive.recent("github", "captured", 10).unwrap(),
        vec![event.clone()]
    );
    assert_eq!(archive.recent("other", "live", 10).unwrap(), vec![event]);
}

#[test]
fn supplementary_events_stay_raw_only_before_and_after_lazy_index_creation() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    let event = github_event("supplementary", "2026-01-01T00:00:00Z");
    archive
        .append_supplementary_events("github", std::slice::from_ref(&event))
        .unwrap();
    assert!(archive.github_page(None, 10).unwrap().events.is_empty());
    archive
        .append_supplementary_events("github", std::slice::from_ref(&event))
        .unwrap();
    assert!(archive.github_page(None, 10).unwrap().events.is_empty());
    assert_eq!(
        archive.recent("github", "supplementary-live", 10).unwrap(),
        vec![event.clone(), event]
    );
    assert!(
        archive
            .unseen_github_ids(&["supplementary".into()])
            .unwrap()
            .contains("supplementary")
    );
}

#[test]
fn github_keyset_survives_new_receipts_and_preserves_first_sort_key() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    archive
        .append(
            "github",
            "live",
            &[
                github_event("old", "2026-01-01"),
                github_event("middle", "2026-01-02"),
                github_event("top", "2026-01-03"),
            ],
        )
        .unwrap();
    let cursor = archive.github_page(None, 1).unwrap().next.unwrap();
    let mut updated = github_event("middle", "2026-01-05");
    updated["payload"] = json!({"updated": true});
    archive
        .append(
            "github",
            "live",
            &[
                github_event("new", "2026-01-04"),
                updated.clone(),
                json!({"id": "middle"}),
            ],
        )
        .unwrap();
    let page = archive.github_page(Some(&cursor), 2).unwrap();
    assert_eq!(
        page.events.iter().map(|e| e.id()).collect::<Vec<_>>(),
        ["middle", "old"]
    );
    assert_eq!(page.events[0].raw(), &updated);
    assert!(page.next.is_none());
    assert_eq!(archive.github_page(None, 1).unwrap().events[0].id(), "new");
}

#[test]
fn github_backfills_old_schema_in_chunks_and_catches_external_writers() {
    let path = TestPath::new();
    let connection = rusqlite::Connection::open(&path.0).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE event_receipts (
            id INTEGER PRIMARY KEY, received_at_unix_ms INTEGER NOT NULL,
            source TEXT NOT NULL, origin TEXT NOT NULL, event_json TEXT NOT NULL
        );",
        )
        .unwrap();
    for id in 0..1003 {
        connection
            .execute(
                "INSERT INTO event_receipts VALUES (?1, 123, 'github', 'live', ?2)",
                rusqlite::params![
                    id + 1,
                    github_event(&format!("{id:04}"), "2026-01-01").to_string()
                ],
            )
            .unwrap();
    }
    // Invalid JSON from an external writer must not block backfill.
    connection
        .execute(
            "INSERT INTO event_receipts VALUES (1004, 123, 'github', 'live', 'not JSON')",
            [],
        )
        .unwrap();
    let snapshot = || {
        connection.prepare("SELECT id, received_at_unix_ms, source, origin, event_json FROM event_receipts ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))
            .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    let original = snapshot();
    let mut archive = EventArchive::open(&path.0).unwrap();
    assert_eq!(archive.github_page(None, 2000).unwrap().events.len(), 1003);
    assert_eq!(archive.github_page(None, 2000).unwrap().events.len(), 1003);
    assert_eq!(snapshot(), original);
    assert_eq!(
        connection
            .query_row(
                "SELECT last_receipt_id FROM archive_index_state WHERE name = 'github'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1004
    );
    connection
        .execute(
            "INSERT INTO event_receipts VALUES (1005, 123, 'github', 'live', ?1)",
            [github_event("external", "2026-01-02").to_string()],
        )
        .unwrap();
    let mut second = EventArchive::open(&path.0).unwrap();
    second
        .append("github", "live", &[github_event("second", "2026-01-03")])
        .unwrap();
    let page = archive.github_page(None, 2).unwrap();
    assert_eq!(
        page.events.iter().map(|e| e.id()).collect::<Vec<_>>(),
        ["second", "external"]
    );
    assert!(page.next.is_some());
    assert_eq!(snapshot().len(), 1006);
    drop(archive);
    let mut reopened = EventArchive::open(&path.0).unwrap();
    assert_eq!(reopened.github_page(None, 2000).unwrap().events.len(), 1005);
}

#[test]
fn index_failure_rolls_back_checkpoint_but_never_raw_append() {
    let path = TestPath::new();
    let mut archive = EventArchive::open(&path.0).unwrap();
    archive.github_page(None, 1).unwrap();
    let connection = rusqlite::Connection::open(&path.0).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_history BEFORE INSERT ON github_event_history
         WHEN NEW.event_id = 'reject' BEGIN SELECT RAISE(ABORT, 'rejected'); END;",
        )
        .unwrap();
    let raw = vec![
        github_event("ok", "2026-01-01"),
        github_event("reject", "2026-01-02"),
    ];
    archive.append("github", "live", &raw).unwrap();
    assert!(archive.github_page(None, 10).is_err());
    assert_eq!(
        archive.recent("github", "live", 10).unwrap(),
        raw.into_iter().rev().collect::<Vec<_>>()
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM github_event_history", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT last_receipt_id FROM archive_index_state WHERE name = 'github'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    connection
        .execute_batch("DROP TRIGGER reject_history")
        .unwrap();
    assert_eq!(archive.github_page(None, 10).unwrap().events.len(), 2);
}

#[cfg(unix)]
#[test]
fn database_and_wal_sidecars_are_private() {
    use std::os::unix::fs::PermissionsExt;

    let path = TestPath::new();
    std::fs::write(&path.0, []).unwrap();
    std::fs::set_permissions(&path.0, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut archive = EventArchive::open(&path.0).unwrap();
    archive.append("github", "poll", &[json!({})]).unwrap();
    for file in [
        path.0.clone(),
        path.0.with_extension("sqlite3-wal"),
        path.0.with_extension("sqlite3-shm"),
    ] {
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600,
            "{}",
            file.display()
        );
    }
}

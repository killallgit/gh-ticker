use super::*;

fn branch_batch(app: &mut App, second: &mut u64) -> graphql::Dispatch {
    let first = next_branch(app, second);
    let base = Clock::now();
    app.github
        .batch_branches(
            &first,
            app.preferences.poll_interval,
            Clock {
                monotonic: base.monotonic + Duration::from_secs(*second),
                wall: base.wall + Duration::from_secs(*second),
            },
        )
        .expect("GraphQL dispatch")
}

fn branch_batch_response(dispatch: &graphql::Dispatch, sha: &str) -> Response {
    let mut data = serde_json::Map::new();
    data.insert(
        "rateLimit".into(),
        serde_json::json!({"cost":1,"remaining":4999}),
    );
    for (i, r) in dispatch.members.iter().enumerate() {
        data.insert(format!("r{i}"), serde_json::json!({"databaseId":r.repository_id().unwrap(),"refs":{"nodes":[{"name":"main","target":{"oid":sha}}],"pageInfo":{"hasNextPage":false}}}));
    }
    Response {
        status: 200,
        headers: Default::default(),
        body: serde_json::to_vec(&serde_json::json!({"data":data})).unwrap(),
    }
}

#[test]
fn receipt_and_each_durable_commit_gate_batch_acceptance() {
    let (mut app, path) = resource_app_with_repos(
        "graphql-durable",
        serde_json::json!([
        {"id":201,"full_name":"fixture/one"},{"id":202,"full_name":"fixture/two"}]),
    );
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer.execute_batch("CREATE TRIGGER fail_graphql BEFORE INSERT ON github_graphql_receipts BEGIN SELECT RAISE(FAIL,'receipt unavailable'); END;").unwrap();
    let mut second = 4;
    let dispatch = branch_batch(&mut app, &mut second);
    assert_eq!(dispatch.members.len(), 2);
    let response = branch_batch_response(&dispatch, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let bytes = response.body.clone();
    let _ = app.receive_graphql_reply(app.github_epoch, dispatch, Ok(response), Clock::now());
    assert_eq!(app.graphql_receipts.len(), 1);
    assert_eq!(app.pending_graphql.len(), 2);
    assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
    assert_eq!(app.poll_github().units(), 0);
    assert!(!app.sound_playing);
    writer.execute_batch("DROP TRIGGER fail_graphql; CREATE TRIGGER fail_snapshot BEFORE INSERT ON resource_committed_snapshots BEGIN SELECT RAISE(FAIL,'snapshot unavailable'); END;").unwrap();
    app.archive_retry_due = None;
    app.flush_archive();
    let _ = app.flush_pending_replies();
    assert!(app.graphql_receipts.is_empty());
    assert_eq!(archive_count(&path, "github_graphql_receipts"), 1);
    assert_eq!(app.pending_resources.len(), 1);
    assert_eq!(app.pending_graphql.len(), 1);
    assert!(app.github.resource_commit_pending());
    assert!(app.data.events.is_empty());
    assert_eq!(archive_count(&path, "resource_observation_history"), 0);
    writer.execute_batch("DROP TRIGGER fail_snapshot").unwrap();
    app.archive_retry_due = None;
    let _ = app.flush_resource_snapshots();
    let _ = app.flush_pending_replies();
    assert!(app.pending_resources.is_empty());
    assert!(app.pending_graphql.is_empty());
    assert_eq!(archive_count(&path, "resource_committed_snapshots"), 2);
    let stored: Vec<u8> = writer
        .query_row("SELECT body FROM github_graphql_receipts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, bytes);
    assert!(app.data.events.is_empty());
    assert!(app.arrivals.is_empty());
    assert!(!app.sound_playing);
    // A changed ordinary sample emits once per repository, not on the quiet baseline.
    second = 65;
    let dispatch = branch_batch(&mut app, &mut second);
    let response = branch_batch_response(&dispatch, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let _ = app.receive_graphql_reply(app.github_epoch, dispatch, Ok(response), Clock::now());
    assert_eq!(archive_count(&path, "resource_observation_history"), 2);
    assert_eq!(app.arrivals.len(), 2);
    app.stop_sounds();
    app.arrivals.clear();
    second = 130;
    let dispatch = branch_batch(&mut app, &mut second);
    let response = branch_batch_response(&dispatch, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let _ = app.receive_graphql_reply(app.github_epoch, dispatch, Ok(response), Clock::now());
    assert_eq!(archive_count(&path, "resource_observation_history"), 2);
    assert!(app.arrivals.is_empty());
    assert!(!app.sound_playing);
    drop((app, writer));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn canceled_response_remains_raw_only_after_resume() {
    let (mut app, path) = resource_app("graphql-cancel");
    let mut second = 4;
    let dispatch = branch_batch(&mut app, &mut second);
    let response = branch_batch_response(&dispatch, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let epoch = app.github_epoch;
    app.cancel_github();
    let _ = app.receive_graphql_reply(epoch, dispatch, Ok(response), Clock::now());
    assert_eq!(archive_count(&path, "github_graphql_receipts"), 1);
    assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
    assert!(app.pending_graphql.is_empty());
    assert!(app.data.events.is_empty());
    assert!(!app.sound_playing);
    drop(app);
    std::fs::remove_file(path).unwrap();
}

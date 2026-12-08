use gh_ticker::sources::github::{
    Feed, Filters,
    client::Response,
    graphql::{self, Dispatch, MemberError},
    live::{Clock, Completion, LiveState, PollInterval},
    resources::{self, ResourceKind, ResourceScope},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime};

fn response(body: Value) -> Response {
    Response {
        status: 200,
        headers: Default::default(),
        body: serde_json::to_vec(&body).unwrap(),
    }
}
struct H {
    state: LiveState,
    now: Clock,
    filters: Filters,
    feed: Feed,
}
impl H {
    fn new(repos: u64) -> Self {
        let now = Clock {
            monotonic: Instant::now(),
            wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        };
        let mut h = Self {
            state: LiveState::for_app(now),
            now,
            filters: Filters::default(),
            feed: Feed::default(),
        };
        for body in [
            json!({"id":101,"login":"fixture"}),
            json!(
                (201..201 + repos)
                    .map(|id| json!({"id":id,"full_name":format!("fixture/repo{id}")}))
                    .collect::<Vec<_>>()
            ),
        ] {
            let r = h
                .state
                .next_request(&h.filters, PollInterval::default(), h.now)
                .unwrap();
            h.state
                .finish_batch(r, Ok(response(body)), &mut h.feed, h.now);
            h.advance(2);
        }
        h
    }
    fn advance(&mut self, seconds: u64) {
        self.now.monotonic += Duration::from_secs(seconds);
        self.now.wall += Duration::from_secs(seconds);
    }
    fn dispatch(&mut self) -> Dispatch {
        for _ in 0..2000 {
            let Some(r) = self
                .state
                .next_request(&self.filters, PollInterval::default(), self.now)
            else {
                self.advance(1);
                continue;
            };
            if let Some(d) = self
                .state
                .batch_branches(&r, PollInterval::default(), self.now)
            {
                return d;
            }
            let body = if r
                .resource_context()
                .is_some_and(|(_, k)| k == ResourceKind::WorkflowRuns)
            {
                json!({"workflow_runs":[]})
            } else {
                json!([])
            };
            if let Completion::ResourceSnapshot(s) =
                self.state
                    .finish_batch(r, Ok(response(body)), &mut self.feed, self.now)
            {
                self.state.ack_resource(&s.token, self.now);
            }
            self.advance(2);
        }
        panic!("branch batch starved");
    }
    fn apply(&mut self, d: &Dispatch, response: &Response) -> Vec<resources::ResourceSnapshot> {
        self.state
            .account_graphql_response(d, Some(response), self.now);
        d.members
            .iter()
            .cloned()
            .zip(graphql::parse(d, response))
            .filter_map(|(r, result)| {
                match self
                    .state
                    .finish_graphql_member(r, result, self.now, self.now)
                {
                    Completion::ResourceSnapshot(s) => {
                        assert!(self.state.ack_resource(&s.token, self.now));
                        Some(s)
                    }
                    _ => None,
                }
            })
            .collect()
    }
}
fn payload(d: &Dispatch, sha: &str) -> Value {
    let mut data = serde_json::Map::new();
    data.insert(
        "rateLimit".into(),
        json!({"cost":1,"remaining":4999,"resetAt":"2027-01-15T09:00:00Z"}),
    );
    for (i, r) in d.members.iter().enumerate() {
        data.insert(format!("r{i}"), json!({"databaseId":r.repository_id().unwrap(),"refs":{"nodes":[{"name":"main","target":{"oid":sha}}],"pageInfo":{"hasNextPage":false}}}));
    }
    json!({"data":data})
}
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[tokio::test]
#[ignore = "explicit opt-in: reads OS credential store and queries public GitHub repositories"]
async fn configured_http_client_public_graphql_and_conditional_rest_smoke() {
    let client = gh_ticker::sources::github::credentials::load_client().unwrap();
    let query = "query { rateLimit { cost } r0: repository(owner: \"octokit\", name: \"rest.js\") { databaseId refs(refPrefix: \"refs/heads/\", first: 100, orderBy: {field: ALPHABETICAL, direction: ASC}) { nodes { name target { oid } } pageInfo { hasNextPage } } } r1: repository(owner: \"octokit\", name: \"graphql-schema\") { databaseId refs(refPrefix: \"refs/heads/\", first: 100) { nodes { name target { oid } } pageInfo { hasNextPage } } } }";
    let reply = client.graphql(query).await.unwrap();
    assert_eq!(reply.status, 200);
    let root: Value = serde_json::from_slice(&reply.body).unwrap();
    assert!(
        root.get("errors").is_none(),
        "GraphQL returned errors (details suppressed)"
    );
    for alias in ["r0", "r1"] {
        assert!(root["data"][alias]["databaseId"].as_u64().is_some());
        assert!(root["data"][alias]["refs"]["nodes"].as_array().is_some());
    }
    let cost = root
        .pointer("/data/rateLimit/cost")
        .and_then(Value::as_u64)
        .unwrap();
    eprintln!("Configured Rust HTTP/keyring client: public GraphQL members=2, cost={cost}");
    let endpoint = "/repos/octokit/rest.js/branches?per_page=100";
    let rest = client.get(endpoint, None).await.unwrap();
    assert_eq!(rest.status, 200);
    assert!(resources::parse(ResourceKind::Branches, &rest.body).is_ok());
    let etag = rest.header("etag").expect("public REST ETag");
    assert_eq!(client.get(endpoint, Some(etag)).await.unwrap().status, 304);
}

#[test]
fn reserves_at_most_eight_due_repositories_in_one_dispatch() {
    let mut h = H::new(10);
    let d = h.dispatch();
    assert_eq!(d.members.len(), graphql::MAX_MEMBERS);
    assert_eq!(d.query.matches("repository(owner:").count(), 8);
    assert_eq!(d.query.matches("first: 100").count(), 8);
    assert!(d.query.starts_with("query BranchInventories"));
    assert!(d.query.contains("rateLimit { cost remaining resetAt }"));
    h.advance(3);
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    );
    let snapshots = h.apply(&d, &response(payload(&d, SHA)));
    assert_eq!(snapshots.len(), 8);
    assert!(snapshots.iter().all(|s| s.baseline));
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    ); // 1s transport gate
    h.advance(2);
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_some()
    );
}

#[test]
fn graphql_projection_preserves_rest_identity_label_and_meaningful_version() {
    let mut h = H::new(2);
    let d = h.dispatch();
    let parsed = graphql::parse(&d, &response(payload(&d, SHA)));
    let rest = resources::parse(
        ResourceKind::Branches,
        &serde_json::to_vec(&json!([{"name":"main","commit":{"sha":SHA}}])).unwrap(),
    )
    .unwrap();
    for records in parsed {
        let records = records.unwrap();
        assert_eq!(records[0].key, rest[0].key);
        assert_eq!(records[0].label, rest[0].label);
        assert_eq!(records[0].version, rest[0].version);
        assert_eq!(records[0].created_at, None);
        assert!(records[0].raw.get("_graphql").is_some());
    }
}

#[test]
fn alias_errors_identity_mismatch_and_incomplete_inventory_never_apply_partial_state() {
    let mut h = H::new(3);
    let d = h.dispatch();
    let mut body = payload(&d, SHA);
    body["errors"] = json!([{"path":["r1","refs"],"message":"private server text"}]);
    body["data"]["r2"]["databaseId"] = json!(999);
    let parsed = graphql::parse(&d, &response(body));
    assert!(parsed[0].is_ok());
    assert_eq!(parsed[1], Err(MemberError::Fallback));
    assert_eq!(parsed[2], Err(MemberError::Fallback));
    let mut body = payload(&d, SHA);
    body["data"]["r0"]["refs"]["pageInfo"]["hasNextPage"] = json!(true);
    assert_eq!(
        graphql::parse(&d, &response(body))[0],
        Err(MemberError::Incomplete)
    );
    for errors in [json!([{"message":"global error"}]), json!("malformed")] {
        let mut body = payload(&d, SHA);
        body["errors"] = errors;
        assert!(
            graphql::parse(&d, &response(body))
                .iter()
                .all(Result::is_err)
        );
    }
}

#[test]
fn durable_ack_gates_batch_members_and_later_polling() {
    let mut h = H::new(2);
    let d = h.dispatch();
    let mut results = graphql::parse(&d, &response(payload(&d, SHA))).into_iter();
    let Completion::ResourceSnapshot(first) =
        h.state
            .finish_graphql_member(d.members[0].clone(), results.next().unwrap(), h.now, h.now)
    else {
        panic!("snapshot")
    };
    assert!(h.state.resource_commit_pending());
    h.advance(3);
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    );
    assert!(h.state.ack_resource(&first.token, h.now));
    let Completion::ResourceSnapshot(second) =
        h.state
            .finish_graphql_member(d.members[1].clone(), results.next().unwrap(), h.now, h.now)
    else {
        panic!("snapshot")
    };
    assert!(h.state.ack_resource(&second.token, h.now));
    assert!(matches!(
        h.state
            .finish_graphql_member(d.members[0].clone(), Ok(vec![]), h.now, h.now),
        Completion::Ignored
    ));
}

#[test]
fn pause_invalidates_entire_batch_but_stale_reply_still_accounts_budget_once() {
    let mut h = H::new(2);
    let d = h.dispatch();
    h.state.pause();
    let mut r = response(payload(&d, SHA));
    r.headers.insert("retry-after".into(), "120".into());
    assert!(h.apply(&d, &r).is_empty());
    let summary = h.state.debug_summary(h.now);
    h.advance(10);
    h.state.account_graphql_response(&d, Some(&r), h.now);
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    );
    assert_eq!(
        h.state.debug_summary(Clock {
            monotonic: h.now.monotonic - Duration::from_secs(10),
            wall: h.now.wall - Duration::from_secs(10)
        }),
        summary
    );
}

#[test]
fn graphql_primary_budget_is_not_mistaken_for_rest_core_budget() {
    let mut h = H::new(1);
    let d = h.dispatch();
    let mut r = response(payload(&d, SHA));
    r.headers.insert("x-ratelimit-remaining".into(), "0".into());
    r.headers
        .insert("x-ratelimit-reset".into(), "1800003600".into());
    assert_eq!(h.apply(&d, &r).len(), 1);
    h.advance(2);
    let rest = h
        .state
        .next_request(&h.filters, PollInterval::default(), h.now)
        .unwrap();
    assert_eq!(
        rest.resource_context().unwrap().1,
        ResourceKind::PullRequests
    );
    assert!(
        h.state
            .batch_branches(&rest, PollInterval::default(), h.now)
            .is_none()
    );
    assert!(
        h.state
            .debug_summary(h.now)
            .contains("rate_remaining: None")
    );
}

#[test]
fn graphql_rate_limited_primary_exhaustion_keeps_rest_dispatchable() {
    let mut h = H::new(1);
    let d = h.dispatch();
    let mut reply =
        response(json!({"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}));
    reply
        .headers
        .insert("x-ratelimit-remaining".into(), "0".into());
    reply
        .headers
        .insert("x-ratelimit-reset".into(), "1800003600".into());
    assert!(h.apply(&d, &reply).is_empty());
    assert!(
        h.state
            .debug_summary(h.now)
            .contains("next_global_delay_ms: 1000")
    );
    assert!(
        h.state
            .next_collection_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    );
    h.advance(1);
    let rest = h
        .state
        .next_collection_request(&h.filters, PollInterval::default(), h.now)
        .expect("healthy REST remains eligible after the shared floor");
    assert_eq!(
        rest.resource_context().unwrap().1,
        ResourceKind::PullRequests
    );
    assert!(
        h.state
            .batch_branches(&rest, PollInterval::default(), h.now)
            .is_none()
    );
    let until_reset = 1_800_003_601
        - h.now
            .wall
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
    assert!(
        h.state
            .debug_summary(h.now)
            .contains(&format!("next_graphql_delay_ms: {}", until_reset * 1000))
    );
}

#[test]
fn incomplete_graphql_inventory_retries_using_complete_rest_pagination() {
    let mut h = H::new(1);
    let d = h.dispatch();
    let mut body = payload(&d, SHA);
    body["data"]["r0"]["refs"]["pageInfo"]["hasNextPage"] = json!(true);
    assert!(h.apply(&d, &response(body)).is_empty());
    h.advance(2);
    // Other older due streams retain fairness before the fallback inventory.
    let r = loop {
        let r = h
            .state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .unwrap();
        if r.resource_context()
            .is_some_and(|(_, kind)| kind == ResourceKind::Branches)
        {
            break r;
        }
        let empty = if r
            .resource_context()
            .is_some_and(|(_, kind)| kind == ResourceKind::WorkflowRuns)
        {
            json!({"workflow_runs":[]})
        } else {
            json!([])
        };
        if let Completion::ResourceSnapshot(s) =
            h.state
                .finish_batch(r, Ok(response(empty)), &mut h.feed, h.now)
        {
            h.state.ack_resource(&s.token, h.now);
        }
        h.advance(2);
    };
    assert_eq!(r.resource_context().unwrap().1, ResourceKind::Branches);
    assert!(
        h.state
            .batch_branches(&r, PollInterval::default(), h.now)
            .is_none()
    );
    let mut page = response(json!([{"name":"main","commit":{"sha":SHA}}]));
    page.headers.insert(
        "link".into(),
        "<https://api.github.com/repositories/201/branches?per_page=100&page=2>; rel=\"next\""
            .into(),
    );
    assert!(matches!(
        h.state.finish_batch(r, Ok(page), &mut h.feed, h.now),
        Completion::AppliedQuietly
    ));
    h.advance(2);
    let r = h
        .state
        .next_request(&h.filters, PollInterval::default(), h.now)
        .unwrap();
    assert!(r.endpoint.contains("page=2"));
}

#[test]
fn http_200_graphql_throttling_enforces_shared_backoff_without_rest_fallback() {
    for (error, remaining, retry) in [
        (
            json!({"type":"RATE_LIMITED","message":"private detail"}),
            4999,
            None,
        ),
        (
            json!({"extensions":{"code":"RATE_LIMITED"},"message":"private detail"}),
            4999,
            None,
        ),
        (
            json!({"message":"You have exceeded a secondary rate limit. private detail"}),
            4999,
            None,
        ),
        (
            json!({"type":"RATE_LIMITED","message":"secondary rate limit. private detail"}),
            0,
            None,
        ),
        (
            json!({"type":"RATE_LIMITED","message":"abuse detection. private detail"}),
            0,
            None,
        ),
        (
            json!({"type":"RATE_LIMITED","message":"private detail"}),
            0,
            Some("120"),
        ),
        (
            json!({"type":"RATE_LIMITED","message":"private detail"}),
            5,
            None,
        ),
    ] {
        let mut h = H::new(2);
        let d = h.dispatch();
        let mut value = payload(&d, SHA);
        value["errors"] = json!([error]);
        value["data"]["rateLimit"]["cost"] = json!(10);
        let mut reply = response(value);
        reply
            .headers
            .insert("x-ratelimit-remaining".into(), remaining.to_string());
        reply
            .headers
            .insert("x-ratelimit-reset".into(), "1800000060".into());
        if let Some(retry) = retry {
            reply.headers.insert("retry-after".into(), retry.into());
        }
        assert!(h.apply(&d, &reply).is_empty());
        assert!(h.state.debug_summary(h.now).contains(if retry.is_some() {
            "next_global_delay_ms: 120000"
        } else {
            "next_global_delay_ms: 60000"
        }));
        assert!(!h.state.debug_summary(h.now).contains("private detail"));
        h.advance(2);
        assert!(
            h.state
                .next_collection_request(&h.filters, PollInterval::default(), h.now)
                .is_none()
        );
        // Throttling retries GraphQL after the shared wait, not a REST escape hatch.
        let retried = h.dispatch();
        assert_eq!(retried.members.len(), 2);
    }
}

#[test]
fn graphql_primary_classification_requires_reset_and_no_explicit_retry() {
    for (reset, retry) in [
        (None, None),
        (Some("invalid"), None),
        (Some("1800000060"), Some("0")),
        (Some("1800000060"), Some("Thu, 01 Jan 1970 00:00:00 GMT")),
    ] {
        let mut h = H::new(1);
        let d = h.dispatch();
        let mut reply = response(json!({"errors":[{"type":"RATE_LIMITED"}]}));
        reply
            .headers
            .insert("x-ratelimit-remaining".into(), "0".into());
        if let Some(reset) = reset {
            reply
                .headers
                .insert("x-ratelimit-reset".into(), reset.into());
        }
        if let Some(retry) = retry {
            reply.headers.insert("retry-after".into(), retry.into());
        }
        assert!(h.apply(&d, &reply).is_empty());
        assert!(
            h.state
                .debug_summary(h.now)
                .contains("next_global_delay_ms: 60000")
        );
        h.advance(1);
        assert!(
            h.state
                .next_collection_request(&h.filters, PollInterval::default(), h.now)
                .is_none()
        );
    }
}

#[test]
fn graphql_primary_pacing_uses_measured_points_per_query() {
    let mut h = H::new(1);
    let d = h.dispatch();
    let mut value = payload(&d, SHA);
    value["data"]["rateLimit"]["cost"] = json!(10);
    let mut reply = response(value);
    reply
        .headers
        .insert("x-ratelimit-remaining".into(), "100".into());
    let reset = h
        .now
        .wall
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    reply
        .headers
        .insert("x-ratelimit-reset".into(), reset.to_string());
    h.apply(&d, &reply);
    assert!(
        h.state
            .debug_summary(h.now)
            .contains("next_graphql_delay_ms: 360000")
    );
}

#[test]
fn rest_primary_exhaustion_does_not_stop_eligible_graphql_work() {
    let mut h = H::new(1);
    let r = h
        .state
        .next_request(&h.filters, PollInterval::default(), h.now)
        .unwrap();
    let mut rest = response(json!([]));
    rest.headers
        .insert("x-ratelimit-remaining".into(), "0".into());
    rest.headers
        .insert("x-ratelimit-reset".into(), "1800003600".into());
    let Completion::ResourceSnapshot(s) = h.state.finish_batch(r, Ok(rest), &mut h.feed, h.now)
    else {
        panic!("snapshot")
    };
    h.state.ack_resource(&s.token, h.now);
    h.advance(61);
    assert!(
        h.state
            .next_request(&h.filters, PollInterval::default(), h.now)
            .is_none()
    );
    let r = h
        .state
        .next_collection_request(&h.filters, PollInterval::default(), h.now)
        .unwrap();
    let d = h
        .state
        .batch_branches(&r, PollInterval::default(), h.now)
        .unwrap();
    assert_eq!(h.apply(&d, &response(payload(&d, SHA))).len(), 1);
    assert!(
        h.state
            .debug_summary(h.now)
            .contains("rate_remaining: Some(0)")
    );
}

#[test]
fn unwatch_then_rewatch_cannot_resurrect_a_reserved_alias() {
    let mut h = H::new(2);
    let d = h.dispatch();
    h.filters.set_repository_watched(201, false);
    h.state.reconcile_collection(&h.filters);
    h.filters.set_repository_watched(201, true);
    h.state.reconcile_collection(&h.filters);
    let snapshots = h.apply(&d, &response(payload(&d, SHA)));
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].scope.repository_id, 202);
}

#[test]
fn short_http_5xx_preserves_warm_branch_comparison() {
    let mut h = H::new(1);
    let d = h.dispatch();
    assert!(h.apply(&d, &response(payload(&d, SHA)))[0].baseline);
    h.advance(61);
    let d = h.dispatch();
    let mut error = response(json!({"message":"private upstream detail"}));
    error.status = 503;
    assert!(h.apply(&d, &error).is_empty());
    let retry = h.dispatch();
    let changed = response(payload(&retry, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"));
    let snapshots = h.apply(&retry, &changed);
    assert_eq!(snapshots.len(), 1);
    assert!(!snapshots[0].baseline);
    assert!(!h.state.debug_summary(h.now).contains("private upstream"));
}

#[test]
fn receipt_archive_is_byte_exact_idempotent_and_rejects_conflicting_replay() {
    use gh_ticker::event_archive::EventArchive;
    let mut h = H::new(2);
    let d = h.dispatch();
    let mut r = response(payload(&d, SHA));
    r.body.push(b'\n');
    let receipt = d.receipt(&r, "2027-01-15T08:00:00Z".into());
    let path = std::env::temp_dir().join(format!(
        "gh-ticker-graphql-{}-{}.sqlite3",
        std::process::id(),
        d.key()
    ));
    let mut archive = EventArchive::open(&path).unwrap();
    archive.append_graphql_receipt(&receipt).unwrap();
    archive.append_graphql_receipt(&receipt).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT body FROM github_graphql_receipts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bytes, r.body);
    let metadata: String = db
        .query_row(
            "SELECT receipt_json FROM github_graphql_receipts",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let metadata: Value = serde_json::from_str(&metadata).unwrap();
    assert!(metadata.get("body").is_none());
    assert!(metadata.get("body_sha256").is_some());
    let count: i64 = db
        .query_row("SELECT count(*) FROM github_graphql_receipts", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
    let mut changed = receipt;
    changed.body.push(b' ');
    assert!(archive.append_graphql_receipt(&changed).is_err());
    // New schema remains compatible with existing readers/writers.
    let scope = ResourceScope::new("github.com", 101, 201, "fixture/repo201").unwrap();
    assert!(
        archive
            .commit_resource_snapshot(&resources::ResourceSnapshot {
                token: "fixture".into(),
                scope,
                kind: ResourceKind::Branches,
                observed_at: "2027-01-15T08:00:00Z".into(),
                records: vec![],
                baseline: true
            })
            .is_ok()
    );
    drop(db);
    drop(archive);
    std::fs::remove_file(path).unwrap();
}

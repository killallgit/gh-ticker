use gh_ticker::sources::github::{
    Feed, Filters,
    client::{Error, Response},
    live::{Clock, Completion, LiveState, PollInterval, Request},
    resources::{ResourceKind, ResourceSnapshot},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

struct Harness {
    base: Instant,
    state: LiveState,
    feed: Feed,
    filters: Filters,
    second: u64,
}
fn response(status: u16, body: Value, headers: &[(&str, &str)]) -> Response {
    Response {
        status,
        body: serde_json::to_vec(&body).unwrap(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}
fn empty(kind: ResourceKind) -> Value {
    if kind == ResourceKind::WorkflowRuns {
        json!({"workflow_runs":[]})
    } else {
        json!([])
    }
}
fn branch(name: &str) -> Value {
    json!({"name":name,"commit":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}})
}
impl Harness {
    fn clock(&self) -> Clock {
        Clock {
            monotonic: self.base + Duration::from_secs(self.second),
            wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + self.second),
        }
    }
    fn new() -> Self {
        let base = Instant::now();
        let mut h = Self {
            base,
            state: LiveState::for_app(Clock {
                monotonic: base,
                wall: SystemTime::UNIX_EPOCH,
            }),
            feed: Feed::default(),
            filters: Filters::default(),
            second: 0,
        };
        h.discover(101, "alice");
        h
    }
    fn discover(&mut self, id: u64, login: &str) {
        let r = self.next().unwrap();
        assert_eq!(r.endpoint, "/user");
        assert!(matches!(
            self.finish(r, response(200, json!({"id":id,"login":login}), &[])),
            Completion::AppliedQuietly
        ));
        self.second += 1;
        let r = self.next().unwrap();
        assert!(r.endpoint.starts_with("/user/repos?"));
        self.finish(
            r,
            response(200, json!([{"id":201,"full_name":"org/repo"}]), &[]),
        );
        self.second += 1;
    }
    fn next(&mut self) -> Option<Request> {
        self.state
            .next_request(&self.filters, PollInterval::default(), self.clock())
    }
    fn finish(&mut self, r: Request, reply: Response) -> Completion {
        let now = self.clock();
        self.state.finish_batch(r, Ok(reply), &mut self.feed, now)
    }
    fn snapshot(&mut self, r: Request, reply: Response) -> ResourceSnapshot {
        match self.finish(r, reply) {
            Completion::ResourceSnapshot(s) => s,
            other => panic!("expected snapshot: {other:?}"),
        }
    }
    fn ack(&mut self, s: &ResourceSnapshot) {
        assert!(self.state.ack_resource(&s.token, self.clock()));
    }
    fn drain_initial(&mut self) {
        for expected in ResourceKind::ALL {
            let r = self.next().unwrap();
            assert_eq!(r.resource_context().unwrap().1, expected);
            let s = self.snapshot(r, response(200, empty(expected), &[("etag", "initial")]));
            self.ack(&s);
            self.second += 1;
        }
        let r = self.next().unwrap();
        assert!(r.is_event_feed());
        self.finish(r, response(200, json!([]), &[]));
        self.second += 1;
    }
    fn target(&mut self, kind: ResourceKind) -> Request {
        for _ in 0..1000 {
            let Some(r) = self.next() else {
                self.second += 1;
                continue;
            };
            if r.resource_context().is_some_and(|(_, k)| k == kind) {
                return r;
            }
            if let Some((_, k)) = r.resource_context() {
                let s = self.snapshot(r, response(200, empty(k), &[]));
                self.ack(&s);
            } else {
                self.finish(r, response(200, json!([]), &[]));
            }
            self.second += 1;
        }
        panic!("target stream never due");
    }
}

#[test]
fn production_discovers_then_polls_all_seven_native_endpoints() {
    let mut h = Harness::new();
    let mut tokens = Vec::new();
    for kind in ResourceKind::ALL {
        let r = h.next().unwrap();
        let (scope, actual) = r.resource_context().unwrap();
        assert_eq!(actual, kind);
        assert_eq!(scope.host, "github.com");
        assert_eq!(scope.account_id, 101);
        assert_eq!(r.repository_id(), Some(201));
        assert!(r.is_collection());
        assert!(!r.is_event_feed());
        assert_eq!(r.endpoint, kind.endpoint(&scope, 1).unwrap());
        assert!(r.endpoint.starts_with("/repositories/201/"));
        let key = r.request_key();
        let s = h.snapshot(r, response(200, empty(kind), &[]));
        assert_eq!(s.token, key);
        assert!(s.baseline);
        assert_eq!(
            s.observed_at,
            format!("1970-01-01T00:16:{:02}.000Z", 40 + h.second)
        );
        assert!(h.feed.events.is_empty());
        h.ack(&s);
        tokens.push(key);
        h.second += 1;
    }
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), 7);
}

#[test]
fn one_inflight_one_second_and_durable_ack_gate() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    h.second += 1;
    assert!(h.next().is_none());
    let s = h.snapshot(r, response(200, json!([]), &[("etag", "v1")]));
    h.second += 1;
    assert!(h.next().is_none());
    assert!(!h.state.ack_resource("wrong", h.clock()));
    assert!(h.next().is_none());
    h.ack(&s);
    assert!(!h.state.ack_resource(&s.token, h.clock()));
    let r = h.next().unwrap();
    let (_, kind) = r.resource_context().unwrap();
    let s = h.snapshot(r, response(200, empty(kind), &[]));
    h.ack(&s);
    assert!(h.next().is_none());
    h.second += 1;
    assert!(h.next().is_some());
}

#[test]
fn budget_metadata_paces_resources_and_events_together() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    let s = h.snapshot(
        r,
        response(
            200,
            json!([]),
            &[
                ("x-ratelimit-remaining", "2"),
                ("x-ratelimit-reset", "1102"),
            ],
        ),
    );
    h.ack(&s);
    h.second = 51;
    assert!(h.next().is_none());
    h.second = 52;
    assert!(h.next().is_some());
}

#[test]
fn endpoint_permission_403_disables_only_one_stream_until_refresh() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    assert!(matches!(
        h.finish(
            r,
            response(403, json!({"message":"Resource not accessible by integration", "secret":"never include body"}), &[])
        ),
        Completion::Ignored
    ));
    assert!(!h.state.problem().unwrap().contains("secret"));
    h.second += 1;
    assert_eq!(
        h.next().unwrap().resource_context().unwrap().1,
        ResourceKind::PullRequests
    );
    h.state.pause();
    h.second += 1;
    h.state.refresh();
    h.discover(101, "alice");
    assert_eq!(
        h.target(ResourceKind::Branches)
            .resource_context()
            .unwrap()
            .1,
        ResourceKind::Branches
    );
}

#[test]
fn rate_403_and_429_keep_global_deadline_across_refresh() {
    for status in [403, 429] {
        let mut h = Harness::new();
        let r = h.next().unwrap();
        h.finish(
            r,
            response(
                status,
                json!({}),
                &[
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "1200"),
                ],
            ),
        );
        h.state.refresh();
        h.second = 200;
        assert!(h.next().is_none());
        h.second = 201;
        assert!(h.next().is_some());
    }
}

#[test]
fn repository_451_blocks_all_resources_and_events_until_refresh() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    h.finish(r, response(451, json!({}), &[]));
    assert_eq!(h.state.blocked_repositories().len(), 1);
    assert!(
        h.state
            .polling_diagnostics(h.clock())
            .join("\n")
            .contains("suspended streams: 7")
    );
    h.second = 1000;
    assert!(h.next().is_none());
    h.state.refresh();
    h.discover(101, "alice");
    assert!(
        h.target(ResourceKind::Branches)
            .resource_context()
            .is_some()
    );
}

#[test]
fn branches_stage_every_page_and_commit_page_specific_etags_only_on_ack() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    assert!(matches!(
        h.finish(
            r,
            response(
                200,
                json!([branch("main")]),
                &[("etag", "p1"), ("link", "<ignored>; rel=\"next\"")]
            )
        ),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert!(r.endpoint.ends_with("page=2"));
    assert_eq!(r.etag, None);
    let s = h.snapshot(r, response(200, json!([branch("dev")]), &[("etag", "p2")]));
    assert_eq!(s.records.len(), 2);
    assert!(s.baseline);
    assert!(h.next().is_none());
    h.ack(&s);
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("p1"));
    assert!(matches!(
        h.finish(r, response(304, json!(null), &[])),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert!(r.endpoint.ends_with("page=2"));
    assert_eq!(r.etag.as_deref(), Some("p2"));
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert!(!s.baseline);
    assert_eq!(s.records.len(), 2);
    h.ack(&s);
}

#[test]
fn missing_304_cache_is_not_a_snapshot_and_retries_without_etag() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    assert!(matches!(
        h.finish(r, response(304, json!(null), &[])),
        Completion::Ignored
    ));
    assert!(h.state.problem().unwrap().contains("without cached page"));
    h.second = 62;
    let r = h.next().unwrap();
    assert_eq!(r.etag, None);
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn malformed_native_page_is_atomic_and_recovery_rebaselines() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    assert!(matches!(
        h.finish(
            r,
            response(
                200,
                json!([branch("main"),{"name":"bad"}]),
                &[("etag", "bad")]
            )
        ),
        Completion::Ignored
    ));
    h.second += 60;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("initial"));
    let s = h.snapshot(r, response(200, json!([branch("main")]), &[]));
    assert!(s.baseline);
    assert_eq!(s.records.len(), 1);
}

#[test]
fn later_page_failure_does_not_publish_or_commit_first_page_etag() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    h.finish(
        r,
        response(
            200,
            json!([branch("main")]),
            &[("etag", "uncommitted"), ("link", "<ignored>; rel=\"next\"")],
        ),
    );
    h.second += 1;
    let r = h.next().unwrap();
    assert_eq!(r.resource_context().unwrap().1, ResourceKind::Branches);
    h.finish(r, response(500, json!({}), &[]));
    h.second += 60;
    let r = h.target(ResourceKind::Branches);
    assert!(r.endpoint.ends_with("page=1"));
    assert_eq!(r.etag.as_deref(), Some("initial"));
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(
        !s.baseline,
        "HTTP 5xx drops staging but retains the committed comparison"
    );
}

#[test]
fn branch_cap_is_error_and_never_publishes_partial_inventory() {
    let mut h = Harness::new();
    for page in 1..=3 {
        let r = h.next().unwrap();
        assert!(r.endpoint.ends_with(&format!("page={page}")));
        let out = h.finish(
            r,
            response(
                200,
                json!([branch("main")]),
                &[("etag", "partial"), ("link", "<ignored>; rel=\"next\"")],
            ),
        );
        assert!(if page < 3 {
            matches!(out, Completion::AppliedQuietly)
        } else {
            matches!(out, Completion::Ignored)
        });
        h.second += 1;
    }
    assert!(h.state.problem().unwrap().contains("three pages"));
    h.second += 60;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag, None);
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn oversized_branch_inventory_does_not_back_off_healthy_streams() {
    let mut h = Harness::new();
    for page in 1..=3 {
        let r = h.next().unwrap();
        assert!(r.endpoint.ends_with(&format!("page={page}")));
        let completion = h.finish(
            r,
            response(
                200,
                json!([branch("main")]),
                &[("link", "<ignored>; rel=\"next\"")],
            ),
        );
        assert!(!matches!(completion, Completion::ResourceSnapshot(_)));
        h.second += 1;
    }
    let retry_at = h.second + 60;
    let r = h
        .next()
        .expect("coverage cap must not impose global backoff");
    assert_eq!(r.resource_context().unwrap().1, ResourceKind::PullRequests);
    let s = h.snapshot(r, response(200, empty(ResourceKind::PullRequests), &[]));
    h.ack(&s);
    h.second += 1;
    while h.second < retry_at {
        if let Some(r) = h.next() {
            if let Some((_, kind)) = r.resource_context() {
                assert_ne!(
                    kind,
                    ResourceKind::Branches,
                    "failed stream must retain its local cooldown"
                );
                let s = h.snapshot(r, response(200, empty(kind), &[]));
                h.ack(&s);
            } else {
                h.finish(r, response(200, json!([]), &[]));
            }
        }
        h.second += 1;
    }
    let r = h.target(ResourceKind::Branches);
    assert_eq!(
        r.etag, None,
        "incomplete branch pages must never become committed cache"
    );
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn short_http_5xx_retry_keeps_durable_comparison_and_emits_change_once() {
    use gh_ticker::event_archive::EventArchive;
    for status in [500, 502, 503, 504] {
        let mut h = Harness::new();
        let r = h.target(ResourceKind::Branches);
        let path = std::env::temp_dir().join(format!(
            "http-recovery-{status}-{}.sqlite3",
            r.request_key()
        ));
        let mut archive = EventArchive::open(&path).unwrap();
        let s = h.snapshot(
            r,
            response(200, json!([branch("main")]), &[("etag", "committed")]),
        );
        assert!(
            archive
                .commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
        h.ack(&s);
        h.second += 1;
        let r = h.target(ResourceKind::Branches);
        h.finish(r, response(status, json!({}), &[]));
        h.second += 60;
        let r = h.target(ResourceKind::Branches);
        assert_eq!(r.etag.as_deref(), Some("committed"));
        let mut changed = branch("main");
        changed["commit"]["sha"] = json!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let s = h.snapshot(r, response(200, json!([changed]), &[("etag", "recovered")]));
        assert!(
            !s.baseline,
            "short HTTP {status} retry must not swallow the change"
        );
        let committed = archive.commit_resource_snapshot(&s).unwrap();
        assert_eq!(committed.observations.len(), 1);
        assert!(archive.commit_resource_snapshot(&s).unwrap().replayed);
        h.ack(&s);
        h.second += 1;
        let r = h.target(ResourceKind::Branches);
        assert_eq!(r.etag.as_deref(), Some("recovered"));
        let s = h.snapshot(r, response(304, json!(null), &[]));
        assert!(!s.baseline);
        assert!(
            archive
                .commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
        h.ack(&s);
        drop(archive);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn successful_retry_checks_the_cutoff_at_final_sample_receipt() {
    for pages in [1, 2] {
        for (latency, queued) in [(1, false), (20, false), (20, true)] {
            let mut h = Harness::new();
            h.drain_initial();
            let r = h.target(ResourceKind::Branches);
            let failed_at = h.second;
            h.finish(r, response(503, json!({}), &[]));
            h.second += 888;
            let mut r = h.target(ResourceKind::Branches);
            if pages == 2 {
                assert!(matches!(
                    h.finish(
                        r,
                        response(
                            200,
                            json!([branch("other")]),
                            &[("link", "<next>; rel=\"next\"")]
                        )
                    ),
                    Completion::AppliedQuietly
                ));
                h.second += 1;
                r = h.next().unwrap();
                assert!(r.endpoint.ends_with("page=2"));
            }
            assert!(h.second - failed_at < 900, "retry starts within coverage");
            let early_receipt = h.clock();
            h.second += latency;
            let now = h.clock();
            let received_at = if queued { early_receipt } else { now };
            let Completion::ResourceSnapshot(s) = h.state.finish_batch_received_at(
                r,
                Ok(response(200, json!([branch("main")]), &[])),
                &mut h.feed,
                now,
                received_at,
            ) else {
                panic!("expected complete snapshot");
            };
            let sampled_age = received_at.monotonic.duration_since(h.base).as_secs() - failed_at;
            assert_eq!(
                s.baseline,
                sampled_age >= 900,
                "final receipt governs coverage; valid earlier samples stay valid while queued"
            );
            assert_eq!(s.records.len(), pages);
        }
    }
}

#[test]
fn suspension_after_http_5xx_checks_actual_retry_time_not_predicted_deadline() {
    for suspension in [100, 895, 900, 937, 1200] {
        let mut h = Harness::new();
        h.drain_initial();
        let r = h.target(ResourceKind::Branches);
        let failed_at = h.second;
        h.finish(r, response(503, json!({}), &[]));
        h.second += suspension;
        // Other healthy streams can dispatch first and reset global last_dispatch.
        let r = h.target(ResourceKind::Branches);
        let retry_age = h.second - failed_at;
        let s = h.snapshot(r, response(200, json!([branch("main")]), &[]));
        assert_eq!(
            s.baseline,
            retry_age >= 900,
            "retry after {retry_age}s must use the original recovery cutoff"
        );
    }
}

#[test]
fn repeated_http_5xx_does_not_extend_the_original_recovery_cutoff() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    let first_failure = h.second;
    h.finish(r, response(503, json!({}), &[]));
    h.second += 100;
    let r = h.target(ResourceKind::Branches);
    h.finish(r, response(502, json!({}), &[]));
    h.second += 800;
    let r = h.target(ResourceKind::Branches);
    assert!(h.second - first_failure >= 900);
    let s = h.snapshot(r, response(200, json!([branch("main")]), &[]));
    assert!(
        s.baseline,
        "another short retry must not renew stale coverage"
    );
}

#[test]
fn delayed_http_5xx_processing_does_not_hide_a_long_collection_gap() {
    for processing_delay in [0, 800, 840, 901, 2000] {
        let mut h = Harness::new();
        h.drain_initial();
        let r = h.target(ResourceKind::Branches);
        let received_at = h.clock();
        h.second += processing_delay;
        let now = h.clock();
        assert!(matches!(
            h.state.finish_batch_received_at(
                r,
                Ok(response(503, json!({}), &[])),
                &mut h.feed,
                now,
                received_at,
            ),
            Completion::Ignored
        ));
        h.second += 60;
        let r = h.target(ResourceKind::Branches);
        let s = h.snapshot(r, response(200, json!([branch("main")]), &[]));
        assert_eq!(
            s.baseline,
            processing_delay + 60 >= 900,
            "long processing/storage stalls must invalidate coverage before retry timestamps replace the gap"
        );
    }
}

#[test]
fn cold_or_long_interrupted_http_5xx_recovery_remains_quiet() {
    for warm in [false, true] {
        let mut h = Harness::new();
        if warm {
            h.drain_initial();
        }
        let r = h.target(ResourceKind::Branches);
        h.finish(
            r,
            response(
                503,
                json!({}),
                &[("retry-after", if warm { "2000" } else { "60" })],
            ),
        );
        h.second += if warm { 2000 } else { 60 };
        let r = h.target(ResourceKind::Branches);
        let s = h.snapshot(r, response(200, json!([branch("main")]), &[]));
        assert!(
            s.baseline,
            "cold start and actual long dispatch gaps stay quiet"
        );
    }
}

#[test]
fn recent_first_100_window_does_not_follow_next_link() {
    let mut h = Harness::new();
    for kind in ResourceKind::ALL {
        let r = h.next().unwrap();
        let headers = if kind == ResourceKind::Branches {
            vec![]
        } else {
            vec![("link", "<ignored>; rel=\"next\"")]
        };
        let s = h.snapshot(r, response(200, empty(kind), &headers));
        assert_eq!(s.kind, kind);
        h.ack(&s);
        h.second += 1;
    }
    assert!(h.next().unwrap().is_event_feed());
}

#[test]
fn unwatch_rewatch_cannot_resurrect_pending_response_or_durable_token() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    h.filters.set_repository_watched(201, false);
    h.state.reconcile_collection(&h.filters);
    h.filters.set_repository_watched(201, true);
    h.state.reconcile_collection(&h.filters);
    assert!(matches!(
        h.finish(r, response(200, json!([]), &[("etag", "stale")])),
        Completion::Ignored
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert_eq!(r.etag, None);
    let s = h.snapshot(r, response(200, json!([]), &[]));
    h.filters.set_repository_watched(201, false);
    h.state.reconcile_collection(&h.filters);
    assert!(!h.state.ack_resource(&s.token, h.clock()));
    h.filters.set_repository_watched(201, true);
    h.second += 1;
    let r = h.next().unwrap();
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn disabled_or_unwatched_repositories_do_not_schedule_collection() {
    for disabled in [false, true] {
        let mut h = Harness::new();
        if disabled {
            h.filters.set_repository_participating(201, false);
        } else {
            h.filters.set_repository_watched(201, false);
        }
        h.second = 2000;
        assert!(h.next().is_none());
    }
}

#[test]
fn pause_cancels_snapshot_and_stale_response_but_accounts_budget() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    h.state.pause();
    assert!(matches!(
        h.finish(
            r,
            response(
                200,
                json!([]),
                &[
                    ("etag", "stale"),
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "1200")
                ]
            )
        ),
        Completion::Ignored
    ));
    h.second = 200;
    assert!(h.next().is_none());
    h.second = 201;
    let r = h.next().unwrap();
    assert_eq!(r.etag, None);
    let s = h.snapshot(
        r,
        response(
            200,
            json!([]),
            &[
                ("x-ratelimit-remaining", "5000"),
                ("x-ratelimit-reset", "1200"),
            ],
        ),
    );
    h.state.pause();
    assert!(!h.state.ack_resource(&s.token, h.clock()));
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn snapshots_are_session_unique_and_restarts_start_baseline_without_etags() {
    let mut a = Harness::new();
    let mut b = Harness::new();
    let ar = a.next().unwrap();
    let br = b.next().unwrap();
    assert_ne!(ar.request_key(), br.request_key());
    let s = a.snapshot(ar, response(200, json!([]), &[("etag", "v1")]));
    a.ack(&s);
    assert_eq!(br.etag, None);
    let bs = b.snapshot(br, response(200, json!([]), &[]));
    assert!(bs.baseline);
    assert!(!b.state.ack_resource(&s.token, b.clock()));
}

#[test]
fn refresh_preserves_warm_cache_but_account_identity_changes_reset_everything() {
    for (id, login, baseline) in [
        (101, "alice", false),
        (102, "bob", true),
        (101, "renamed", true),
    ] {
        let mut h = Harness::new();
        h.drain_initial();
        h.state.refresh();
        h.discover(id, login);
        let r = h.target(ResourceKind::Branches);
        assert_eq!(
            r.etag.as_deref(),
            if baseline { None } else { Some("initial") }
        );
        assert_eq!(r.resource_context().unwrap().0.account_id, id);
        let s = h.snapshot(r, response(200, json!([]), &[]));
        assert_eq!(s.baseline, baseline);
    }
}

#[test]
fn late_old_account_response_has_no_read_write_effects() {
    let mut h = Harness::new();
    let old = h.next().unwrap();
    h.state.refresh();
    h.second += 1;
    h.discover(102, "bob");
    assert!(matches!(
        h.finish(old, response(451, json!({}), &[])),
        Completion::Ignored
    ));
    assert!(h.state.blocked_repositories().is_empty());
    h.second += 1; // stale transport reply still updates the global spacing budget
    let r = h.next().unwrap();
    assert_eq!(r.resource_context().unwrap().0.account_id, 102);
    let s = h.snapshot(r, response(200, json!([]), &[]));
    assert!(s.baseline);
}

#[test]
fn explicit_resume_helper_and_long_blocked_recovery_rebaseline() {
    for long_block in [false, true] {
        let mut h = Harness::new();
        h.drain_initial();
        if long_block {
            h.second += 2000;
        } else {
            h.state.rebase_all_resource_streams();
        }
        let r = h.target(ResourceKind::Branches);
        let s = h.snapshot(r, response(304, json!(null), &[]));
        assert!(s.baseline);
        h.ack(&s);
        h.second += 1;
        let r = h.target(ResourceKind::Branches);
        let s = h.snapshot(r, response(200, json!([branch("after-recovery")]), &[]));
        assert!(!s.baseline);
        assert_eq!(s.records[0].key, "after-recovery");
    }
}

#[test]
fn long_global_wait_rebaselines_even_when_scheduler_is_checked_continuously() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    let s = h.snapshot(r, response(304, json!(null), &[("retry-after", "2000")]));
    assert!(!s.baseline);
    h.ack(&s);
    let blocked_at = h.second;
    for second in blocked_at + 1..blocked_at + 2000 {
        h.second = second;
        assert!(h.next().is_none());
    }
    h.second = blocked_at + 2000;
    let r = h.target(ResourceKind::PullRequests);
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert!(
        s.baseline,
        "actual collection interruption must recover quietly"
    );
}

#[test]
fn transport_failure_does_not_commit_staged_etags_and_recovery_is_baseline() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    let now = h.clock();
    assert!(matches!(
        h.state
            .finish_batch(r, Err(Error::Transport), &mut h.feed, now),
        Completion::Ignored
    ));
    h.second += 60;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("initial"));
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert!(s.baseline);
}

#[test]
fn events_history_supplement_cannot_starve_behind_large_resource_backlog() {
    let mut h = Harness::new();
    h.state.refresh();
    h.second += 1;
    let r = h.next().unwrap();
    h.finish(r, response(200, json!({"id":101,"login":"alice"}), &[]));
    h.second += 1;
    let r = h.next().unwrap();
    let repos = (1..=165)
        .map(|id| json!({"id":id,"full_name":format!("org/repo-{id}")}))
        .collect::<Vec<_>>();
    h.finish(r, response(200, json!(repos), &[]));
    h.second += 1;
    let mut event_times = Vec::new();
    for _ in 0..1810 {
        let r = h.next().unwrap();
        if let Some((_, kind)) = r.resource_context() {
            let s = h.snapshot(r, response(200, empty(kind), &[]));
            h.ack(&s);
        } else {
            event_times.push(h.second);
            h.finish(r, response(200, json!([]), &[]));
        }
        h.second += 1;
    }
    assert!(event_times.len() >= 2);
    assert!(event_times[0] <= 900);
    assert!(event_times.windows(2).all(|pair| pair[1] - pair[0] >= 900));
}

#[test]
fn continuous_large_backlog_keeps_changed_snapshots_live_across_multiple_rounds() {
    let mut h = Harness::new();
    h.state.refresh();
    h.second += 1;
    let r = h.next().unwrap();
    h.finish(r, response(200, json!({"id":101,"login":"alice"}), &[]));
    h.second += 1;
    let r = h.next().unwrap();
    let repos = (1..=165)
        .map(|id| json!({"id":id,"full_name":format!("org/repo-{id}")}))
        .collect::<Vec<_>>();
    h.finish(r, response(200, json!(repos), &[]));
    h.second += 1;
    let mut rounds = BTreeMap::new();
    let mut branches = BTreeMap::new();
    let mut changed = 0;
    for _ in 0..3500 {
        let r = h
            .next()
            .expect("continuous dispatch despite resource backlog");
        if let Some((scope, kind)) = r.resource_context() {
            let index = ResourceKind::ALL.iter().position(|k| *k == kind).unwrap();
            let round = rounds.entry((scope.repository_id, index)).or_insert(0);
            let body = if kind == ResourceKind::Branches {
                json!([{"name":"main","commit":{"sha":format!("{:040x}", *round + 1)}}])
            } else {
                empty(kind)
            };
            let s = h.snapshot(r, response(200, body, &[]));
            assert_eq!(
                s.baseline,
                *round == 0,
                "repo {} {kind:?} round {round}",
                scope.repository_id
            );
            if kind == ResourceKind::Branches {
                assert_eq!(s.records.len(), 1);
                assert_eq!(s.records[0].key, "main");
                if let Some((previous, finished)) = branches.insert(
                    scope.repository_id,
                    (s.records[0].version.clone(), h.second),
                ) {
                    assert!(h.second - finished > 60 + 900);
                    assert_ne!(s.records[0].version, previous);
                    assert!(!s.baseline, "changed branch must not become quiet backfill");
                    changed += 1;
                }
            }
            h.ack(&s);
            *round += 1;
        } else {
            assert!(r.is_event_feed());
            h.finish(r, response(200, json!([]), &[]));
        }
        h.second += 1;
        if rounds.len() == 165 * 7 && rounds.values().all(|round| *round >= 3) {
            break;
        }
    }
    assert_eq!(rounds.len(), 165 * 7);
    assert!(rounds.values().all(|round| *round >= 3));
    assert_eq!(changed, 165 * 2);
}

#[test]
fn durable_storage_retry_reuses_snapshot_token_and_unchanged_refresh_emits_nothing() {
    use gh_ticker::event_archive::EventArchive;
    let mut h = Harness::new();
    let r = h.next().unwrap();
    let path = std::env::temp_dir().join(format!("resource-live-{}.sqlite3", r.request_key()));
    let mut archive = EventArchive::open(&path).unwrap();
    let s = h.snapshot(r, response(200, json!([branch("main")]), &[("etag", "v1")]));
    assert!(
        archive
            .commit_resource_snapshot(&s)
            .unwrap()
            .observations
            .is_empty()
    );
    assert!(archive.commit_resource_snapshot(&s).unwrap().replayed);
    h.second += 1;
    assert!(h.next().is_none());
    h.ack(&s);
    for conditional in [false, true] {
        let r = h.target(ResourceKind::Branches);
        assert_eq!(r.etag.as_deref(), Some("v1"));
        let s = h.snapshot(
            r,
            if conditional {
                response(304, json!(null), &[])
            } else {
                response(200, json!([branch("main")]), &[("etag", "v1")])
            },
        );
        assert!(!s.baseline);
        assert!(
            archive
                .commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
        h.ack(&s);
        h.second += 1;
    }
    assert!(h.feed.events.is_empty());
    drop(archive);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn late_durable_ack_rebaselines_next_sample_then_new_changes_are_live() {
    use gh_ticker::event_archive::EventArchive;

    for delay in [0, 900, 901, 2000] {
        let mut h = Harness::new();
        let r = h.target(ResourceKind::Branches);
        let path =
            std::env::temp_dir().join(format!("late-resource-ack-{}.sqlite3", r.request_key()));
        let mut archive = EventArchive::open(&path).unwrap();
        let s = h.snapshot(r, response(200, json!([branch("main")]), &[("etag", "v1")]));
        assert!(s.baseline);
        assert!(
            archive
                .commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
        h.ack(&s);
        h.second += 1;

        // A completed live sample remains durable-but-unacknowledged while storage stalls.
        let r = h.target(ResourceKind::Branches);
        let s = h.snapshot(r, response(304, json!(null), &[]));
        assert!(!s.baseline);
        h.second += delay;
        assert!(
            h.next().is_none(),
            "storage still owns the durable snapshot"
        );
        assert!(
            archive
                .commit_resource_snapshot(&s)
                .unwrap()
                .observations
                .is_empty()
        );
        h.ack(&s);
        h.second += 1;

        let r = h.target(ResourceKind::Branches);
        assert_eq!(r.etag.as_deref(), Some("v1"));
        let s = h.snapshot(
            r,
            response(
                200,
                json!([branch("main"), branch("during-storage")]),
                &[("etag", "v2")],
            ),
        );
        assert_eq!(s.baseline, delay > 900, "storage delay {delay}s");
        let committed = archive.commit_resource_snapshot(&s).unwrap();
        assert_eq!(committed.observations.is_empty(), delay > 900);
        h.ack(&s);
        h.second += 1;

        // Rebase must install the fresh sample, not replay the cached pre-outage inventory.
        let r = h.target(ResourceKind::Branches);
        assert_eq!(r.etag.as_deref(), Some("v2"));
        let s = h.snapshot(
            r,
            response(
                200,
                json!([
                    branch("main"),
                    branch("during-storage"),
                    branch("after-recovery")
                ]),
                &[],
            ),
        );
        assert!(!s.baseline);
        let committed = archive.commit_resource_snapshot(&s).unwrap();
        assert_eq!(committed.observations.len(), 1);
        assert_eq!(committed.observations[0].key, "after-recovery");
        h.ack(&s);
        drop(archive);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn events_permission_failure_is_not_a_repository_wide_resource_suspension() {
    let mut h = Harness::new();
    for kind in ResourceKind::ALL {
        let r = h.next().unwrap();
        let s = h.snapshot(r, response(200, empty(kind), &[]));
        h.ack(&s);
        h.second += 1;
    }
    let r = h.next().unwrap();
    assert!(r.is_event_feed());
    h.finish(
        r,
        response(403, json!({"message":"Insufficient permissions"}), &[]),
    );
    assert!(h.state.blocked_repositories().is_empty());
    let r = h.target(ResourceKind::Branches);
    assert!(r.resource_context().is_some());
}

#[test]
fn unwatch_then_rewatch_keeps_cache_but_forces_a_quiet_baseline() {
    let mut h = Harness::new();
    h.drain_initial();
    h.filters.set_repository_watched(201, false);
    h.state.reconcile_collection(&h.filters);
    h.filters.set_repository_watched(201, true);
    h.state.reconcile_collection(&h.filters);
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("initial"));
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert!(s.baseline);
}

#[test]
fn refresh_during_unacked_cycle_never_installs_staged_cache() {
    let mut h = Harness::new();
    h.drain_initial();
    let r = h.target(ResourceKind::Branches);
    let s = h.snapshot(r, response(200, json!([]), &[("etag", "not-committed")]));
    h.state.refresh();
    h.second += 1;
    h.discover(101, "alice");
    assert!(!h.state.ack_resource(&s.token, h.clock()));
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("initial"));
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert!(!s.baseline);
}

#[test]
fn legitimate_slow_poll_interval_does_not_look_like_a_coverage_gap() {
    let mut h = Harness::new();
    h.drain_initial();
    h.second = 3610;
    let interval = PollInterval::try_from(3600).unwrap();
    for _ in 0..20 {
        let r = h
            .state
            .next_request(&h.filters, interval, h.clock())
            .unwrap();
        if let Some((_, kind)) = r.resource_context() {
            let s = h.snapshot(r, response(304, json!(null), &[]));
            assert!(!s.baseline);
            h.ack(&s);
            if kind == ResourceKind::Branches {
                return;
            }
        } else {
            h.finish(r, response(200, json!([]), &[]));
        }
        h.second += 1;
    }
    panic!("branches missing");
}

#[test]
fn legacy_constructor_retains_165_repository_events_only_planner_and_boolean_finish() {
    let base = Instant::now();
    let clock = |second| Clock {
        monotonic: base + Duration::from_secs(second),
        wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + second),
    };
    let mut state = LiveState::new(clock(0));
    let mut feed = Feed::default();
    let filters = Filters::default();
    for (second, body) in [
        (0, json!({"id":101,"login":"alice"})),
        (
            1,
            json!(
                (1..=165)
                    .map(|id| json!({"id":id,"full_name":format!("org/repo-{id}")}))
                    .collect::<Vec<_>>()
            ),
        ),
    ] {
        let r = state
            .next_request(&filters, PollInterval::default(), clock(second))
            .unwrap();
        assert!(!r.is_collection());
        assert!(state.finish(r, Ok(response(200, body, &[])), &mut feed, clock(second)));
    }
    for second in 2..332 {
        let r = state
            .next_request(&filters, PollInterval::default(), clock(second))
            .unwrap();
        assert!(r.is_event_feed());
        assert!(r.resource_context().is_none());
        assert!(r.endpoint.ends_with("page=1"));
        assert_eq!(
            r.etag.as_deref(),
            if second < 167 { None } else { Some("cached") }
        );
        assert!(state.finish(
            r,
            Ok(if second < 167 {
                response(200, json!([]), &[("etag", "cached")])
            } else {
                response(304, json!(null), &[])
            }),
            &mut feed,
            clock(second)
        ));
    }
}

#[test]
fn body_only_secondary_and_unknown_403_pause_both_plans_without_disabling() {
    for events in [false, true] {
        for message in [
            "You have exceeded a secondary rate limit",
            "Abuse detection mechanism",
            "unknown denial",
        ] {
            let mut h = Harness::new();
            if events {
                for kind in ResourceKind::ALL {
                    let r = h.next().unwrap();
                    let s = h.snapshot(r, response(200, empty(kind), &[]));
                    h.ack(&s);
                    h.second += 1;
                }
            }
            let r = h.next().unwrap();
            assert_eq!(r.is_event_feed(), events);
            let failed_at = h.second;
            h.finish(
                r,
                response(
                    403,
                    json!({"message":message}),
                    &[("x-ratelimit-remaining", "5000")],
                ),
            );
            assert!(!h.state.problem().unwrap().contains(message));
            h.second = failed_at + 59;
            assert!(h.next().is_none());
            h.second += 1;
            assert!(h.next().is_some());
            h.state.pause();
            // The failed stream is still eligible without explicit refresh.
            if events {
                let mut resumed = false;
                h.second = failed_at + 1000;
                for _ in 0..20 {
                    if let Some(r) = h.next() {
                        if r.is_event_feed() {
                            resumed = true;
                            break;
                        }
                        let kind = r.resource_context().unwrap().1;
                        let s = h.snapshot(r, response(200, empty(kind), &[]));
                        h.ack(&s);
                    }
                    h.second += 1;
                }
                assert!(resumed);
            } else {
                assert!(
                    h.target(ResourceKind::Branches)
                        .resource_context()
                        .is_some()
                );
            }
        }
    }
}

#[test]
fn persistent_failed_branch_cycles_yield_to_healthy_jobs() {
    for failure in [0, 1, 2] {
        let mut h = Harness::new();
        h.state.refresh();
        h.second += 1;
        let r = h.next().unwrap();
        h.finish(r, response(200, json!({"id":101,"login":"alice"}), &[]));
        h.second += 1;
        let r = h.next().unwrap();
        h.finish(
            r,
            response(
                200,
                json!([
                    {"id":201,"full_name":"org/repo"},
                    {"id":202,"full_name":"org/healthy"}
                ]),
                &[],
            ),
        );
        h.second += 1;
        let mut failures = 0;
        let mut healthy = 0;
        let mut other_repo = 0;
        for _ in 0..800 {
            if let Some(r) = h.next() {
                if let Some((_, kind)) = r.resource_context() {
                    if kind == ResourceKind::Branches && r.repository_id() == Some(201) {
                        failures += 1;
                        if failure == 2 {
                            // Exercise pagination priority followed by a capped cycle failure.
                            for page in 1..=3 {
                                assert!(r.endpoint.ends_with("page=1") || page > 1);
                                let request = if page == 1 {
                                    r.clone()
                                } else {
                                    h.next().unwrap()
                                };
                                h.finish(
                                    request,
                                    response(
                                        200,
                                        json!([branch("main")]),
                                        &[("link", "<next>; rel=\"next\"")],
                                    ),
                                );
                                h.second += 1;
                            }
                        } else {
                            h.finish(
                                r,
                                response(if failure == 0 { 200 } else { 503 }, json!({}), &[]),
                            );
                        }
                    } else {
                        healthy += 1;
                        if r.repository_id() == Some(202) {
                            other_repo += 1;
                        }
                        let s = h.snapshot(r, response(200, empty(kind), &[]));
                        h.ack(&s);
                    }
                } else {
                    h.finish(r, response(200, json!([]), &[]));
                }
            }
            h.second += 1;
        }
        assert!(failures >= 3, "failed cycles must retry");
        assert!(other_repo > failures);
        assert!(
            healthy > failures * 2,
            "failed cycles must not monopolize dispatch"
        );
    }
}

#[test]
fn resource_404_is_capability_local_until_refresh() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    h.finish(r, response(404, json!({}), &[]));
    h.second += 1;
    for _ in 0..30 {
        if let Some(r) = h.next() {
            if let Some((_, kind)) = r.resource_context() {
                assert_ne!(kind, ResourceKind::Branches);
                let s = h.snapshot(r, response(200, empty(kind), &[]));
                h.ack(&s);
            } else {
                h.finish(r, response(200, json!([]), &[]));
            }
        }
        h.second += 60;
    }
    assert!(h.state.blocked_repositories().is_empty());
    h.state.refresh();
    h.discover(101, "alice");
    assert!(
        h.target(ResourceKind::Branches)
            .resource_context()
            .is_some()
    );
}

#[test]
fn resource_server_poll_minimum_survives_304_pause_and_refresh() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    let s = h.snapshot(
        r,
        response(
            200,
            json!([]),
            &[("etag", "branches"), ("x-poll-interval", "300")],
        ),
    );
    h.ack(&s);
    let first = h.second;
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    assert!(h.second >= first + 300);
    let s = h.snapshot(r, response(304, json!(null), &[("x-poll-interval", "400")]));
    h.ack(&s);
    let finished = h.second;
    h.state.pause();
    h.state.refresh();
    h.second += 1;
    h.discover(101, "alice");
    let r = h.target(ResourceKind::Branches);
    assert!(h.second >= finished + 400);
    let s = h.snapshot(r, response(304, json!(null), &[]));
    h.ack(&s);
    let finished = h.second;
    h.second += 1;
    h.target(ResourceKind::Branches);
    assert!(h.second >= finished + 400);
}

#[test]
fn discarded_old_response_accounts_budget_without_clobbering_new_pending() {
    for (headers, deadline) in [
        (
            vec![
                ("x-ratelimit-remaining", "2"),
                ("x-ratelimit-reset", "1204"),
            ],
            105,
        ),
        (
            vec![
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1100"),
            ],
            101,
        ),
        (vec![("retry-after", "90")], 96),
    ] {
        let mut h = Harness::new();
        let old = h.next().unwrap();
        h.state.pause();
        h.state.refresh();
        h.second += 1;
        h.discover(102, "bob");
        // Use a fixed accounting clock after rediscovery.
        h.second = 6;
        let newer = h.next().unwrap();
        let now = h.clock();
        let reply = response(200, json!({"id":999,"login":"must-not-apply"}), &headers);
        h.state.account_discarded_response(&old, Some(&reply), now);
        assert_eq!(h.state.account.as_ref().unwrap().id, 102);
        assert!(h.state.problem().is_none());
        let s = h.snapshot(newer, response(200, json!([]), &headers));
        assert_eq!(s.scope.account_id, 102);
        h.ack(&s);
        // The old identity is consumed once, even if a duplicate advertises a longer retry.
        let duplicate = response(429, json!({}), &[("retry-after", "10000")]);
        h.state
            .account_discarded_response(&old, Some(&duplicate), now);
        h.state.pause();
        h.state.refresh();
        h.second = deadline - 1;
        assert!(h.next().is_none());
        h.second = deadline;
        assert_eq!(h.next().unwrap().endpoint, "/user");
    }
}

#[test]
fn discarded_reply_requires_same_session_and_known_identity() {
    let mut h = Harness::new();
    let mut other = Harness::new();
    let foreign = other.next().unwrap();
    let reply = response(429, json!({}), &[("retry-after", "10000")]);
    h.state
        .account_discarded_response(&foreign, Some(&reply), h.clock());
    let r = h.next().unwrap();
    let now = h.clock();
    h.state.account_discarded_response(&r, None, now);
    assert!(h.next().is_none()); // discarded matching pending is cleared, but spacing remains
    h.second += 1;
    let r = h.next().unwrap();
    assert_eq!(r.resource_context().unwrap().1, ResourceKind::Branches);
    let s = h.snapshot(r.clone(), response(200, json!([]), &[]));
    h.ack(&s);
    // An ordinary finish already consumed the identity.
    h.state
        .account_discarded_response(&r, Some(&reply), h.clock());
    h.second += 1;
    assert!(h.next().is_some());
}

#[test]
fn duplicate_inventories_never_publish_and_retry_quietly_without_poisoning_scheduler() {
    for cross_page in [false, true] {
        let mut h = Harness::new();
        h.drain_initial();
        let r = h.target(ResourceKind::Branches);
        let rejected_token = if cross_page {
            assert!(matches!(
                h.finish(
                    r,
                    response(
                        200,
                        json!([branch("main")]),
                        &[("etag", "invalid-p1"), ("link", "<ignored>; rel=\"next\"")]
                    )
                ),
                Completion::AppliedQuietly
            ));
            h.second += 1;
            let r = h.next().unwrap();
            assert!(r.endpoint.ends_with("page=2"));
            let token = r.request_key();
            assert!(matches!(
                h.finish(
                    r,
                    response(200, json!([branch("main")]), &[("etag", "invalid-p2")])
                ),
                Completion::Ignored
            ));
            token
        } else {
            let token = r.request_key();
            assert!(matches!(
                h.finish(
                    r,
                    response(
                        200,
                        json!([branch("main"), branch("main")]),
                        &[("etag", "invalid-p1")]
                    )
                ),
                Completion::Ignored
            ));
            token
        };
        assert!(h.state.problem().unwrap().contains("duplicate"));
        assert!(!h.state.ack_resource(&rejected_token, h.clock()));
        assert!(h.next().is_none());
        h.second += 60;
        let healthy = h
            .next()
            .expect("healthy jobs resume at bounded backoff deadline");
        assert_ne!(
            healthy.resource_context().map(|(_, kind)| kind),
            Some(ResourceKind::Branches)
        );
        if let Some((_, kind)) = healthy.resource_context() {
            let s = h.snapshot(healthy, response(200, empty(kind), &[]));
            h.ack(&s);
        } else {
            h.finish(healthy, response(200, json!([]), &[]));
        }
        h.second += 1;
        let retry = h.target(ResourceKind::Branches);
        assert!(retry.endpoint.ends_with("page=1"));
        assert_eq!(retry.etag.as_deref(), Some("initial"));
        let s = h.snapshot(
            retry,
            response(200, json!([branch("clean")]), &[("etag", "clean")]),
        );
        assert!(s.baseline);
        assert_eq!(s.records.len(), 1);
        assert!(h.feed.events.is_empty());
        h.ack(&s);
        h.second += 1;
        let retry = h.target(ResourceKind::Branches);
        assert_eq!(retry.etag.as_deref(), Some("clean"));
        let s = h.snapshot(retry, response(304, json!(null), &[]));
        assert!(!s.baseline);
        assert_eq!(s.records.len(), 1);
        h.ack(&s);
    }
}

#[test]
fn conditional_branch_link_transitions_replace_cached_pagination_and_etags() {
    let mut h = Harness::new();
    let r = h.next().unwrap();
    let s = h.snapshot(r, response(200, json!([branch("main")]), &[("etag", "p1")]));
    h.ack(&s);
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("p1"));
    assert!(matches!(
        h.finish(
            r,
            response(
                304,
                json!(null),
                &[("etag", "p1-new"), ("link", "<ignored>; rel=\"next\"")]
            )
        ),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert!(r.endpoint.ends_with("page=2"));
    assert_eq!(r.etag, None);
    assert!(matches!(
        h.finish(
            r,
            response(
                200,
                json!([branch("dev")]),
                &[("etag", "p2"), ("link", "<ignored>; rel=\"next\"")]
            )
        ),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert!(r.endpoint.ends_with("page=3"));
    let s = h.snapshot(
        r,
        response(200, json!([branch("third")]), &[("etag", "p3")]),
    );
    assert_eq!(s.records.len(), 3);
    assert!(!s.baseline);
    h.ack(&s);
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    assert_eq!(r.etag.as_deref(), Some("p1-new"));
    // Absent Link keeps the committed next-page relationship.
    assert!(matches!(
        h.finish(r, response(304, json!(null), &[])),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert!(r.endpoint.ends_with("page=2"));
    assert_eq!(r.etag.as_deref(), Some("p2"));
    // Explicit Link without next terminates the inventory, dropping cached page 3.
    let s = h.snapshot(
        r,
        response(
            304,
            json!(null),
            &[("etag", "p2-new"), ("link", "<ignored>; rel=\"prev\"")],
        ),
    );
    assert_eq!(s.records.len(), 2);
    h.ack(&s);
    h.second += 1;
    let r = h.target(ResourceKind::Branches);
    assert!(matches!(
        h.finish(r, response(304, json!(null), &[])),
        Completion::AppliedQuietly
    ));
    h.second += 1;
    let r = h.next().unwrap();
    assert_eq!(r.etag.as_deref(), Some("p2-new"));
    let s = h.snapshot(r, response(304, json!(null), &[]));
    assert_eq!(s.records.len(), 2);
    h.ack(&s);
}

#[test]
fn discovery_refresh_reuses_all_exact_stream_caches_and_drops_lost_scopes() {
    fn rediscover(h: &mut Harness, repositories: Value) {
        h.state.refresh();
        h.second += 1;
        let r = h.next().unwrap();
        assert_eq!(r.endpoint, "/user");
        h.finish(r, response(200, json!({"id":101,"login":"alice"}), &[]));
        h.second += 1;
        let r = h.next().unwrap();
        assert!(r.endpoint.starts_with("/user/repos?"));
        h.finish(r, response(200, repositories, &[]));
        h.second += 1;
    }

    let mut h = Harness::new();
    rediscover(
        &mut h,
        json!([
            {"id":203,"full_name":"org/lost"},
            {"id":201,"full_name":"org/repo"},
            {"id":202,"full_name":"org/old-name"}
        ]),
    );
    for id in 201..=203 {
        for kind in ResourceKind::ALL {
            let r = h.next().unwrap();
            assert_eq!(r.repository_id(), Some(id));
            assert_eq!(r.resource_context().unwrap().1, kind);
            let etag = format!("{id}-{kind:?}");
            let s = h.snapshot(r, response(200, empty(kind), &[("etag", &etag)]));
            assert!(s.baseline);
            h.ack(&s);
            h.second += 1;
        }
    }
    rediscover(
        &mut h,
        json!([
            {"id":204,"full_name":"org/new"},
            {"id":202,"full_name":"org/renamed"},
            {"id":201,"full_name":"org/repo"}
        ]),
    );
    // All retained streams are due; ties among fresh streams retain catalog/kind order.
    h.second = 100;
    for id in 201..=204 {
        if id == 203 {
            continue;
        }
        for kind in ResourceKind::ALL {
            let r = h.next().unwrap();
            assert_eq!(r.repository_id(), Some(id));
            let (scope, actual) = r.resource_context().unwrap();
            assert_eq!(actual, kind);
            assert_eq!(scope.account_id, 101);
            assert_eq!(scope.host, "github.com");
            if id == 202 {
                assert_eq!(scope.repository_name, "org/renamed");
            }
            let reply = if id == 201 {
                assert_eq!(r.etag, Some(format!("{id}-{kind:?}")));
                response(304, json!(null), &[])
            } else {
                assert_eq!(r.etag, None);
                response(200, empty(kind), &[])
            };
            let s = h.snapshot(r, reply);
            assert_eq!(s.baseline, id != 201);
            h.ack(&s);
            h.second += 1;
        }
    }
    rediscover(&mut h, json!([{"id":203,"full_name":"org/lost"}]));
    for kind in ResourceKind::ALL {
        let r = h.next().unwrap();
        assert_eq!(r.repository_id(), Some(203));
        assert_eq!(r.resource_context().unwrap().1, kind);
        assert_eq!(r.etag, None);
        let s = h.snapshot(r, response(200, empty(kind), &[]));
        assert!(s.baseline);
        h.ack(&s);
        h.second += 1;
    }
}

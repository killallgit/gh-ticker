use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

use gh_ticker::sources::github::{
    Feed, Filters,
    client::{Error, Response},
    live::{Clock, LiveState, PollInterval},
};
use serde_json::{Value, json};

fn clock(base: Instant, seconds: u64) -> Clock {
    Clock {
        monotonic: base + Duration::from_secs(seconds),
        wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + seconds),
    }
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
fn ready(base: Instant) -> (LiveState, Feed) {
    ready_with_repositories(
        base,
        json!([{"id":201,"full_name":"sample-org/widget-api"}]),
    )
}
fn ready_with_repositories(base: Instant, repositories: Value) -> (LiveState, Feed) {
    let mut state = LiveState::new(clock(base, 0));
    let mut feed = Feed::default();
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
        .unwrap();
    assert_eq!(request.endpoint, "/user");
    assert!(state.finish(
        request,
        Ok(response(200, json!({"id":101,"login":"sample-alex"}), &[])),
        &mut feed,
        clock(base, 0),
    ));
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 1))
        .unwrap();
    assert!(request.endpoint.starts_with("/user/repos?"));
    assert!(state.finish(
        request,
        Ok(response(200, repositories, &[])),
        &mut feed,
        clock(base, 1),
    ));
    (state, feed)
}
fn events() -> Value {
    json!([serde_json::from_str::<Value>(include_str!(
        "../fixtures/sources/github/events/push.json"
    ))
    .unwrap()])
}

#[test]
fn cancelling_pending_discovery_preserves_dispatch_spacing() {
    let base = Instant::now();
    for refresh in [false, true] {
        let mut state = LiveState::new(clock(base, 0));
        let request = state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
            .unwrap();
        assert_eq!(request.endpoint, "/user");
        let mut early = clock(base, 0);
        early.monotonic += Duration::from_millis(100);
        early.wall += Duration::from_millis(100);
        if refresh {
            state.refresh();
        } else {
            state.pause();
        }
        assert!(
            state
                .next_request(&Filters::default(), PollInterval::default(), early)
                .is_none()
        );
        assert!(
            state
                .next_request(&Filters::default(), PollInterval::default(), clock(base, 1))
                .is_some()
        );
    }
}

#[test]
fn discovery_paginates_without_following_arbitrary_links() {
    let base = Instant::now();
    let mut state = LiveState::new(clock(base, 0));
    let mut feed = Feed::default();
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
        .unwrap();
    state.finish(
        request,
        Ok(response(200, json!({"id":101,"login":"sample-alex"}), &[])),
        &mut feed,
        clock(base, 0),
    );
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 1))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            &[("link", "<https://untrusted.invalid/steal>; rel=\"next\"")],
        )),
        &mut feed,
        clock(base, 1),
    );
    assert!(feed.repositories.is_empty());
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    assert!(request.endpoint.starts_with("/user/repos?"));
    assert!(request.endpoint.contains("page=2"));
    state.finish(
        request,
        Ok(response(
            200,
            json!([{"id":202,"full_name":"sample-org/other"}]),
            &[],
        )),
        &mut feed,
        clock(base, 2),
    );
    assert_eq!(feed.repositories.len(), 2);
}

#[test]
fn conditional_polling_retains_events_and_obeys_server_interval() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    assert_eq!(
        request.endpoint,
        "/repos/sample-org/widget-api/events?per_page=100&page=1"
    );
    assert!(request.etag.is_none());
    assert!(
        state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 3))
            .is_none()
    );
    assert!(state.finish(
        request,
        Ok(response(
            200,
            events(),
            &[("etag", "\"v1\""), ("x-poll-interval", "120")],
        )),
        &mut feed,
        clock(base, 2),
    ));
    assert_eq!(feed.events.len(), 1);
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 121)
            )
            .is_none()
    );
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 122),
        )
        .unwrap();
    assert_eq!(request.etag.as_deref(), Some("\"v1\""));
    assert!(state.finish(
        request,
        Ok(response(304, json!(null), &[])),
        &mut feed,
        clock(base, 122),
    ));
    assert_eq!(feed.events.len(), 1);
}

#[test]
fn large_catalog_keeps_dispatch_busy_without_rediscovery_or_retries() {
    let base = Instant::now();
    let repositories = (1..=165)
        .map(|id| json!({"id":id,"full_name":format!("sample-org/repo-{id}")}))
        .collect::<Vec<_>>();
    let (mut state, mut feed) = ready_with_repositories(base, json!(repositories));
    let mut endpoints = Vec::new();
    for second in 2..332 {
        let request = state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, second),
            )
            .expect("the catalog backlog keeps one request due every second");
        assert!(request.is_event_feed());
        assert!(request.endpoint.ends_with("page=1"));
        let conditional = endpoints.len() >= 165;
        assert_eq!(request.etag.as_deref(), conditional.then_some("cached"));
        endpoints.push(request.endpoint.clone());
        assert!(state.finish(
            request,
            Ok(if conditional {
                response(304, json!(null), &[])
            } else {
                response(
                    200,
                    json!([]),
                    &[("etag", "cached"), ("x-poll-interval", "60")],
                )
            }),
            &mut feed,
            clock(base, second),
        ));
        assert!(state.problem().is_none());
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, second)
                )
                .is_none()
        );
    }
    assert_eq!(endpoints[..165], endpoints[165..]);
    assert_eq!(
        endpoints[..165]
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        165
    );
    assert!(state.catalog_ready());
}

#[test]
fn large_catalog_backlog_cannot_bypass_shared_budget_spacing() {
    let base = Instant::now();
    let repositories = (1..=165)
        .map(|id| json!({"id":id,"full_name":format!("sample-org/repo-{id}")}))
        .collect::<Vec<_>>();
    let (mut state, mut feed) = ready_with_repositories(base, json!(repositories));
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    assert!(state.finish(
        request,
        Ok(response(
            200,
            json!([]),
            &[
                ("x-ratelimit-remaining", "2"),
                ("x-ratelimit-reset", "1022"),
            ]
        )),
        &mut feed,
        clock(base, 2),
    ));
    for second in 3..12 {
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, second)
                )
                .is_none()
        );
    }
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 12),
        )
        .unwrap();
    assert!(request.endpoint.contains("/repo-2/events?"));
}

#[test]
fn missing_budget_headers_do_not_restore_full_speed() {
    let base = Instant::now();
    let mut state = LiveState::new(clock(base, 0));
    let mut feed = Feed::default();
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!({"id":101,"login":"sample-alex"}),
            &[
                ("x-ratelimit-remaining", "3"),
                ("x-ratelimit-reset", "1030"),
            ],
        )),
        &mut feed,
        clock(base, 0),
    );
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 10),
        )
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            &[],
        )),
        &mut feed,
        clock(base, 10),
    );
    // Conservatively charge the headerless 200 to the cached three-request budget.
    assert!(
        state
            .debug_summary(clock(base, 10))
            .contains("rate_remaining: Some(2)")
    );
    for second in 11..20 {
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, second)
                )
                .is_none()
        );
    }
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 20)
            )
            .is_some()
    );
}

#[test]
fn footer_countdown_reads_deadline_without_scheduling_requests() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            429,
            json!({}),
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1300"),
            ],
        )),
        &mut feed,
        clock(base, 2),
    );
    for (second, expected) in [
        (2, "Resuming in 04:59"),
        (29, "Resuming in 04:32"),
        (300, "Resuming in 00:01"),
    ] {
        for _ in 0..10 {
            assert_eq!(
                state
                    .waiting_status(
                        &Filters::default(),
                        PollInterval::default(),
                        clock(base, second)
                    )
                    .as_deref(),
                Some(expected)
            );
        }
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, second)
                )
                .is_none()
        );
    }
    let mut fractional = clock(base, 300);
    fractional.monotonic += Duration::from_millis(500);
    assert_eq!(
        state
            .waiting_status(&Filters::default(), PollInterval::default(), fractional)
            .as_deref(),
        Some("Resuming in 00:01")
    );
    fractional.monotonic += Duration::from_nanos(499_999_999);
    assert_eq!(
        state
            .waiting_status(&Filters::default(), PollInterval::default(), fractional)
            .as_deref(),
        Some("Resuming in 00:01")
    );
    assert!(
        state
            .waiting_status(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 301)
            )
            .is_none()
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 301)
            )
            .is_some()
    );
}

#[test]
fn unknown_rate_limit_timing_does_not_claim_a_resume_deadline() {
    let base = Instant::now();
    for (status, headers) in [
        (429, vec![]),
        (200, vec![("x-ratelimit-remaining", "0")]),
        (403, vec![]),
        (
            403,
            vec![
                ("x-ratelimit-remaining", "10"),
                ("x-ratelimit-reset", "1300"),
            ],
        ),
        (
            429,
            vec![
                ("x-ratelimit-remaining", "10"),
                ("x-ratelimit-reset", "1300"),
            ],
        ),
    ] {
        let (mut state, mut feed) = ready(base);
        let request = state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
            .unwrap();
        state.finish(
            request,
            Ok(response(status, json!([]), &headers)),
            &mut feed,
            clock(base, 2),
        );
        assert_eq!(
            state
                .waiting_status(&Filters::default(), PollInterval::default(), clock(base, 3))
                .as_deref(),
            Some("Waiting for GitHub")
        );
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, 61)
                )
                .is_none()
        );
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, 62)
                )
                .is_some()
        );
    }
}

#[test]
fn retry_after_countdown_survives_pause_refresh_and_cache_clear() {
    let base = Instant::now();
    let resets: [fn(&mut LiveState); 3] = [
        LiveState::pause,
        LiveState::refresh,
        LiveState::clear_cache_and_refresh,
    ];
    for reset in resets {
        let (mut state, mut feed) = ready(base);
        let request = state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
            .unwrap();
        state.finish(
            request,
            Ok(response(429, json!({}), &[("retry-after", "90")])),
            &mut feed,
            clock(base, 2),
        );
        reset(&mut state);
        assert_eq!(
            state
                .waiting_status(&Filters::default(), PollInterval::default(), clock(base, 3))
                .as_deref(),
            Some("Resuming in 01:29")
        );
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, 91)
                )
                .is_none()
        );
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, 92)
                )
                .is_some()
        );
    }
}

#[test]
fn footer_budget_wait_accounts_for_server_interval_and_repository_gates() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([]),
            &[
                ("x-ratelimit-remaining", "2"),
                ("x-ratelimit-reset", "1042"),
                ("x-poll-interval", "120"),
            ],
        )),
        &mut feed,
        clock(base, 2),
    );
    assert_eq!(
        state
            .waiting_status(&Filters::default(), PollInterval::default(), clock(base, 3))
            .as_deref(),
        Some("Resuming in 01:59")
    );
    let mut filters = Filters::default();
    // Display exclusions no longer stop collection after watch migration.
    filters.set_repository_watched(201, false);
    assert!(
        state
            .waiting_status(&filters, PollInterval::default(), clock(base, 3))
            .is_none()
    );
    assert_eq!(
        state
            .waiting_status(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 62)
            )
            .as_deref(),
        Some("Resuming in 01:00")
    );
    for second in 3..122 {
        assert!(
            state
                .next_request(
                    &Filters::default(),
                    PollInterval::default(),
                    clock(base, second)
                )
                .is_none()
        );
    }
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 122)
            )
            .is_some()
    );
}

#[test]
fn headerless_304_preserves_budget_until_its_reset() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([]),
            &[
                ("etag", "cached"),
                ("x-ratelimit-remaining", "3"),
                ("x-ratelimit-reset", "1182"),
            ],
        )),
        &mut feed,
        clock(base, 2),
    );
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 62),
        )
        .unwrap();
    assert_eq!(request.etag.as_deref(), Some("cached"));
    state.finish(
        request,
        Ok(response(304, json!(null), &[])),
        &mut feed,
        clock(base, 62),
    );
    let summary = state.debug_summary(clock(base, 62));
    assert!(summary.contains("rate_remaining: Some(3) rate_reset_unix: Some(1182)"));
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 183),
        )
        .unwrap();
    state.finish(
        request,
        Ok(response(304, json!(null), &[])),
        &mut feed,
        clock(base, 183),
    );
    assert!(
        state
            .debug_summary(clock(base, 183))
            .contains("rate_remaining: None rate_reset_unix: None")
    );
    assert!(
        state
            .waiting_status(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 183)
            )
            .is_none()
    );
}

#[test]
fn invalid_event_batches_are_not_accepted_or_ingested() {
    let base = Instant::now();
    let mut wrong_repository = events()[0].clone();
    wrong_repository["repo"]["id"] = json!(202);
    for body in [
        json!({}),
        json!([events()[0].clone(), {"id":"malformed"}]),
        json!([events()[0].clone(), wrong_repository]),
    ] {
        let (mut state, mut feed) = ready(base);
        let request = state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
            .unwrap();
        assert!(!state.finish(
            request,
            Ok(response(200, body, &[("etag", "invalid")])),
            &mut feed,
            clock(base, 2),
        ));
        assert!(feed.events.is_empty());
        assert!(state.problem().is_some());
        let retry = state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 62),
            )
            .unwrap();
        assert!(retry.etag.is_none());
    }
}

#[test]
fn shown_but_unwatched_repositories_are_not_polled() {
    let base = Instant::now();
    let (mut state, _) = ready(base);
    let mut filters = Filters::default();
    // Legacy tests used display-off here; collection now has its own preference.
    filters.set_repository_watched(201, false);
    assert!(filters.repository_allowed(201, "sample-org/widget-api"));
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .is_none()
    );
    filters.set_repository_watched(201, true);
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .is_some()
    );
}

#[test]
fn unwatched_owner_baseline_is_not_polled_but_an_explicit_child_can_be() {
    let base = Instant::now();
    let (mut state, _) = ready(base);
    let mut filters = Filters::default();
    filters.set_owner_watched("sample-org", false);
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .is_none()
    );
    filters.set_owner_repository("sample-org", 201, true);
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .is_some()
    );
}

#[test]
fn retries_and_refresh_cannot_bypass_global_limits() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(429, json!({}), &[("retry-after", "120")])),
        &mut feed,
        clock(base, 2),
    );
    state.refresh();
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 121)
            )
            .is_none()
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 122)
            )
            .is_some()
    );
}

#[test]
fn rate_reset_is_honored_even_on_success() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            events(),
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1600"),
            ],
        )),
        &mut feed,
        clock(base, 2),
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 600)
            )
            .is_none()
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 601)
            )
            .is_some()
    );
}

#[test]
fn etag_is_not_committed_until_all_event_pages_succeed() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            events(),
            &[
                ("etag", "\"candidate\""),
                ("link", "<https://api.github.com/example>; rel=\"next\""),
            ],
        )),
        &mut feed,
        clock(base, 2),
    );
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 3))
        .unwrap();
    assert!(request.endpoint.ends_with("page=2"));
    assert!(!state.finish(request, Err(Error::Timeout), &mut feed, clock(base, 3)));
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 903),
        )
        .unwrap();
    assert!(request.endpoint.ends_with("page=1"));
    assert!(request.etag.is_none());
    state.finish(
        request,
        Ok(response(200, events(), &[])),
        &mut feed,
        clock(base, 903),
    );
    assert_eq!(feed.events.len(), 1);
}

#[test]
fn unsafe_repository_names_are_rejected_before_building_requests() {
    let base = Instant::now();
    let mut state = LiveState::new(clock(base, 0));
    let mut feed = Feed::default();
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
        .unwrap();
    state.finish(
        request,
        Ok(response(200, json!({"id":101,"login":"sample-alex"}), &[])),
        &mut feed,
        clock(base, 0),
    );
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 1))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([{"id":201,"full_name":"owner/../private"}]),
            &[],
        )),
        &mut feed,
        clock(base, 1),
    );
    assert!(feed.repositories.is_empty());
    assert!(state.problem().is_some());
}

#[test]
fn transport_metadata_debug_output_does_not_log_payloads() {
    let response = response(
        200,
        json!({"private":"not-for-logs"}),
        &[("sensitive", "not-for-logs")],
    );
    assert!(!format!("{response:?}").contains("not-for-logs"));
}

#[test]
fn http_date_retry_and_low_budget_spacing_are_supported() {
    let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let date = httpdate::fmt_http_date(wall + Duration::from_secs(200));
    let response = response(429, json!({}), &[("retry-after", &date)]);
    assert_eq!(
        gh_ticker::sources::github::live::request_delay(&response, wall),
        Duration::from_secs(200)
    );
    let response = self::response(
        200,
        json!({}),
        &[
            ("x-ratelimit-remaining", "2"),
            ("x-ratelimit-reset", "1020"),
        ],
    );
    assert_eq!(
        gh_ticker::sources::github::live::request_delay(&response, wall),
        Duration::from_secs(10)
    );
}

#[test]
fn stale_reply_after_refresh_is_ignored() {
    let base = Instant::now();
    let mut state = LiveState::new(clock(base, 0));
    let mut feed = Feed::default();
    let old = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 0))
        .unwrap();
    state.refresh();
    let _new = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 1))
        .unwrap();
    assert!(!state.finish(
        old,
        Ok(response(200, json!({"id":101,"login":"old-account"}), &[])),
        &mut feed,
        clock(base, 1),
    ));
    assert!(state.account.is_none());
}

#[test]
fn changed_account_clears_old_session_data() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(200, events(), &[])),
        &mut feed,
        clock(base, 2),
    );
    assert_eq!(feed.events.len(), 1);
    state.refresh();
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 3))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!({"id":999,"login":"different-account"}),
            &[],
        )),
        &mut feed,
        clock(base, 3),
    );
    assert!(feed.events.is_empty());
    assert!(feed.repositories.is_empty());
}

#[test]
fn clearing_a_session_cache_does_not_bypass_rate_limits() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            events(),
            &[("etag", "old"), ("retry-after", "120")],
        )),
        &mut feed,
        clock(base, 2),
    );
    state.clear_cache_and_refresh();
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 121)
            )
            .is_none()
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 122)
            )
            .is_some()
    );
}

#[test]
fn session_feed_is_bounded_and_duplicates_are_not_shown() {
    let mut feed = Feed::default();
    let raw = events()[0].clone();
    let data = (0..2_010)
        .map(|id| {
            let mut raw = raw.clone();
            raw["id"] = json!(id.to_string());
            gh_ticker::sources::github::FeedEvent::from_value(raw).unwrap()
        })
        .collect::<Vec<_>>();
    feed.ingest(data.clone(), gh_ticker::sources::github::EventOrigin::Live);
    feed.ingest(data, gh_ticker::sources::github::EventOrigin::Live);
    assert_eq!(feed.events.len(), gh_ticker::sources::github::MAX_EVENTS);
    let unique = feed
        .events
        .iter()
        .map(|entry| entry.event.id())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(unique.len(), feed.events.len());
}

#[test]
fn legal_block_is_not_retried_while_other_repositories_continue() {
    let base = Instant::now();
    let (mut state, mut feed) = ready_with_repositories(
        base,
        json!([
            {"id":201,"full_name":"sample-org/widget-api"},
            {"id":202,"full_name":"sample-org/other"}
        ]),
    );
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    assert!(!state.finish(
        request,
        Ok(response(451, json!({"message":"private-body"}), &[])),
        &mut feed,
        clock(base, 2),
    ));
    assert!(state.problem().unwrap().contains("451"));
    assert!(
        state
            .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
            .is_none()
    );
    for seconds in [3, 63, 3_600, 86_400] {
        let request = state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, seconds),
            )
            .unwrap();
        assert!(request.endpoint.contains("/other/events"));
        state.finish(
            request,
            Ok(response(200, json!([]), &[])),
            &mut feed,
            clock(base, seconds),
        );
        assert!(state.problem().unwrap().contains("451"));
    }
}

#[test]
fn explicit_refresh_allows_legal_block_retry_without_bypassing_global_delay() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(200, events(), &[("etag", "cached")])),
        &mut feed,
        clock(base, 2),
    );
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 62),
        )
        .unwrap();
    assert_eq!(request.etag.as_deref(), Some("cached"));
    state.finish(
        request,
        Ok(response(451, json!({}), &[("retry-after", "120")])),
        &mut feed,
        clock(base, 62),
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 181)
            )
            .is_none()
    );
    state.refresh();
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 181)
            )
            .is_none()
    );
    for (seconds, body) in [
        (182, json!({"id":101,"login":"sample-alex"})),
        (183, json!([{"id":201,"full_name":"sample-org/widget-api"}])),
    ] {
        let request = state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, seconds),
            )
            .unwrap();
        state.finish(
            request,
            Ok(response(200, body, &[])),
            &mut feed,
            clock(base, seconds),
        );
    }
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 184),
        )
        .unwrap();
    assert!(request.is_event_feed());
    assert_eq!(request.etag.as_deref(), Some("cached"));
}

#[test]
fn debug_summary_reports_scheduler_metadata_without_payloads_or_etags() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    let summary = state.debug_summary(clock(base, 2));
    assert_eq!(state.inflight_endpoint(), Some(request.endpoint.as_str()));
    let diagnostics = state.polling_diagnostics(clock(base, 2));
    assert!(
        diagnostics
            .iter()
            .any(|line| line.contains("Resource streams: 0"))
    );
    assert_eq!(
        state.debug_summary(clock(base, 2)),
        summary,
        "rendering diagnostics must not mutate scheduling"
    );
    assert!(
        summary
            .contains("inflight: Events { id: 201, page: 1 } /repos/sample-org/widget-api/events")
    );
    state.finish(
        request,
        Ok(response(200, events(), &[("etag", "private-etag")])),
        &mut feed,
        clock(base, 2),
    );
    let request = state
        .next_request(
            &Filters::default(),
            PollInterval::default(),
            clock(base, 62),
        )
        .unwrap();
    state.finish(
        request,
        Ok(response(
            451,
            json!({"message":"private-body"}),
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1600"),
            ],
        )),
        &mut feed,
        clock(base, 62),
    );
    let summary = state.debug_summary(clock(base, 62));
    for expected in [
        "status:",
        "inflight: none",
        "repositories: 1 queued: 0 paginating: 0 blocked: 1",
        "next_global_delay_ms: 1000",
        "next_rest_delay_ms: 539000",
        "rate_remaining: Some(0)",
        "rate_reset_unix: Some(1600)",
        "cached_etags: 1 retry_interval_secs: 0",
    ] {
        assert!(summary.contains(expected), "{summary}");
    }
    assert!(!summary.contains("private-"));
    assert_eq!(state.inflight_endpoint(), None);
    let diagnostics = state.polling_diagnostics(clock(base, 62)).join("\n");
    assert!(diagnostics.contains("GitHub budget remaining: 0"));
    assert!(diagnostics.contains("Budget reset (Unix seconds): 1600"));
    assert!(!diagnostics.contains("private-"));
    let blocked = state.blocked_repositories();
    assert_eq!(blocked.len(), 1);
    assert_eq!((blocked[0].0, blocked[0].1), (201, "sample-org/widget-api"));
    assert!(blocked[0].2.contains("451 (UnavailableForLegalReasons)"));
    assert!(!blocked[0].2.contains("private-body"));
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 10_000)
            )
            .is_none()
    );
    state.refresh();
    assert!(state.blocked_repositories().is_empty());
}

#[test]
fn forbidden_still_uses_global_backoff_and_is_not_a_legal_block() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let request = state
        .next_request(&Filters::default(), PollInterval::default(), clock(base, 2))
        .unwrap();
    assert!(!state.finish(
        request,
        Ok(response(403, json!({}), &[])),
        &mut feed,
        clock(base, 2),
    ));
    assert!(state.blocked_repositories().is_empty());
    assert!(
        state
            .debug_summary(clock(base, 2))
            .contains("retry_interval_secs: 60")
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 61)
            )
            .is_none()
    );
    assert!(
        state
            .next_request(
                &Filters::default(),
                PollInterval::default(),
                clock(base, 62)
            )
            .is_some()
    );
}

#[test]
fn hidden_but_watched_repositories_keep_polling_and_wait_feedback() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let mut filters = Filters::default();
    filters.set_repository_watched(201, true);
    filters.set_repository(201, false);
    state.reconcile_collection(&filters);
    assert!(!filters.repository_allowed(201, "sample-org/widget-api"));
    let request = state
        .next_request(&filters, PollInterval::default(), clock(base, 2))
        .unwrap();
    assert!(state.finish(
        request,
        Ok(response(200, events(), &[("retry-after", "90")])),
        &mut feed,
        clock(base, 2),
    ));
    assert_eq!(feed.events.len(), 1);
    assert_eq!(
        state
            .waiting_status(&filters, PollInterval::default(), clock(base, 3))
            .as_deref(),
        Some("Resuming in 01:29")
    );
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 92))
            .is_some()
    );
}

#[test]
fn actor_and_type_filters_preserve_requests_inflight_pages_and_raw_receipts() {
    use gh_ticker::{event_archive::EventArchive, sources::github::FeedEvent};

    let base = Instant::now();
    let raw = events()[0].clone();
    let event = FeedEvent::from_value(raw.clone()).unwrap();
    let mut baseline = None;
    for scope in [
        "none",
        "actor",
        "type",
        "repository-type",
        "all-repository-types",
        "combined",
    ] {
        let (mut state, mut feed) = ready(base);
        let mut filters = Filters::default();
        filters.reconcile_repositories(&feed.repositories);
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .unwrap();
        assert_eq!(
            request.endpoint,
            "/repos/sample-org/widget-api/events?per_page=100&page=1"
        );
        assert!(request.etag.is_none());

        // Change display settings while the first page is in flight. Collection
        // reconciliation must neither discard that reply nor reset pagination.
        match scope {
            "none" => {}
            "actor" => filters.set_actor(event.actor().id, false),
            "type" => filters.set_kind(event.kind().into(), false),
            "repository-type" => filters.set_repository_kind(201, event.kind().into(), false),
            "all-repository-types" => filters.set_all_repository_kinds(201, false),
            "combined" => {
                filters.set_actor(event.actor().id, false);
                filters.set_kind(event.kind().into(), false);
                filters.set_all_repository_kinds(201, false);
            }
            _ => unreachable!(),
        }
        state.reconcile_collection(&filters);
        assert_eq!(filters.allows(&event), scope == "none");
        assert!(filters.repository_watched(201, "sample-org/widget-api"));

        let path = std::env::temp_dir().join(format!(
            "gh-ticker-display-filter-{}-{}-{scope}.sqlite3",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let mut archive = EventArchive::open(&path).unwrap();
        let reply = response(
            200,
            json!([raw.clone(), raw.clone()]),
            &[
                ("etag", "cached"),
                ("x-poll-interval", "120"),
                ("link", "<ignored>; rel=\"next\""),
            ],
        );
        // Exercise the raw-receipt boundary separately from live dedup/display.
        // App's raw_received_events_are_archived_before_deduplication_and_filters
        // test covers the production archive-before-finish orchestration.
        let receipts: Vec<Value> = serde_json::from_slice(&reply.body).unwrap();
        archive.append("github", "live", &receipts).unwrap();
        assert!(state.finish(request, Ok(reply), &mut feed, clock(base, 2)));
        assert_eq!(feed.events.len(), 1);
        assert_eq!(
            feed.events
                .iter()
                .filter(|entry| filters.allows_activity(&entry.event))
                .count(),
            usize::from(scope == "none")
        );
        drop(archive);
        let archive = EventArchive::open(&path).unwrap();
        assert_eq!(
            archive.recent("github", "live", 10).unwrap(),
            vec![raw.clone(); 2]
        );
        drop(archive);
        std::fs::remove_file(path).unwrap();

        let mut trace = Vec::new();
        for second in [2, 3, 3, 4, 122, 123, 123, 124] {
            state.reconcile_collection(&filters);
            let next = state.next_request(&filters, PollInterval::default(), clock(base, second));
            trace.push(
                next.as_ref()
                    .map(|request| (second, request.endpoint.clone(), request.etag.clone())),
            );
            if let Some(request) = next {
                let reply = if second == 3 {
                    assert!(request.endpoint.ends_with("page=2"));
                    response(200, json!([]), &[])
                } else {
                    assert_eq!(second, 123);
                    assert!(request.endpoint.ends_with("page=1"));
                    assert_eq!(request.etag.as_deref(), Some("cached"));
                    response(304, json!(null), &[])
                };
                assert!(state.finish(request, Ok(reply), &mut feed, clock(base, second)));
            }
        }
        assert_eq!(trace.iter().flatten().count(), 2);
        if let Some(expected) = &baseline {
            assert_eq!(&trace, expected, "{scope}");
        } else {
            baseline = Some(trace);
        }
        filters.reset_display();
        state.reconcile_collection(&filters);
        assert!(filters.allows_activity(&feed.events[0].event));
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 125))
                .is_none()
        );
    }
}

#[test]
fn participation_gates_saved_watch_and_wait_feedback() {
    let base = Instant::now();
    for owner in [false, true] {
        let (mut state, mut feed) = ready(base);
        let mut filters = Filters::default();
        filters.set_repository_watched(201, true);
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .unwrap();
        state.finish(
            request,
            Ok(response(200, json!([]), &[("retry-after", "90")])),
            &mut feed,
            clock(base, 2),
        );
        if owner {
            filters.set_owner_participating("sample-org", false);
        } else {
            filters.set_repository_participating(201, false);
        }
        state.reconcile_collection(&filters);
        assert!(
            state
                .waiting_status(&filters, PollInterval::default(), clock(base, 3))
                .is_none()
        );
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 92))
                .is_none()
        );
        if owner {
            filters.set_owner_participating("sample-org", true);
        } else {
            filters.set_repository_participating(201, true);
        }
        state.reconcile_collection(&filters);
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 92))
                .is_some()
        );
    }
}

#[test]
fn off_on_discards_inflight_events_but_keeps_budget_and_resets_pagination() {
    let base = Instant::now();
    for page_two in [false, true] {
        let (mut state, mut feed) = ready(base);
        let mut filters = Filters::default();
        let mut request = state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .unwrap();
        if page_two {
            assert!(state.finish(
                request,
                Ok(response(
                    200,
                    json!([]),
                    &[("etag", "candidate"), ("link", "<ignored>; rel=\"next\"")]
                )),
                &mut feed,
                clock(base, 2)
            ));
            request = state
                .next_request(&filters, PollInterval::default(), clock(base, 3))
                .unwrap();
            assert!(request.endpoint.ends_with("page=2"));
        }
        filters.set_repository_watched(201, false);
        state.reconcile_collection(&filters);
        filters.set_repository_watched(201, true);
        state.reconcile_collection(&filters);
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 4))
                .is_none(),
            "pending request must still be drained"
        );
        assert!(!state.finish(
            request,
            Ok(response(
                200,
                events(),
                &[
                    ("etag", "discarded"),
                    ("link", "<ignored>; rel=\"next\""),
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "1100")
                ]
            )),
            &mut feed,
            clock(base, 4)
        ));
        assert!(feed.events.is_empty());
        assert!(state.problem().is_none());
        assert!(
            state
                .debug_summary(clock(base, 4))
                .contains("rate_remaining: Some(0) rate_reset_unix: Some(1100)")
        );
        assert_eq!(
            state
                .waiting_status(&filters, PollInterval::default(), clock(base, 4))
                .as_deref(),
            Some("Resuming in 01:37")
        );
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 100))
                .is_none()
        );
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 101))
            .unwrap();
        assert!(request.endpoint.ends_with("page=1"));
        assert!(request.etag.is_none());
        // A later success must not commit the old pagination candidate or inherit discard.
        assert!(state.finish(
            request,
            Ok(response(200, json!([]), &[])),
            &mut feed,
            clock(base, 101)
        ));
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 161))
            .unwrap();
        assert!(request.etag.is_none());
    }
}

#[test]
fn reconciliation_resets_idle_pagination_without_bypassing_dispatch_spacing() {
    let base = Instant::now();
    let (mut state, mut feed) = ready(base);
    let mut filters = Filters::default();
    let request = state
        .next_request(&filters, PollInterval::default(), clock(base, 2))
        .unwrap();
    state.finish(
        request,
        Ok(response(
            200,
            json!([]),
            &[("etag", "candidate"), ("link", "<ignored>; rel=\"next\"")],
        )),
        &mut feed,
        clock(base, 2),
    );
    filters.set_repository_watched(201, false);
    state.reconcile_collection(&filters);
    filters.set_repository_watched(201, true);
    state.reconcile_collection(&filters);
    assert!(
        state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .is_none()
    );
    let request = state
        .next_request(&filters, PollInterval::default(), clock(base, 3))
        .unwrap();
    assert!(request.endpoint.ends_with("page=1"));
    assert!(request.etag.is_none());
    state.finish(
        request,
        Ok(response(200, json!([]), &[])),
        &mut feed,
        clock(base, 3),
    );
    let request = state
        .next_request(&filters, PollInterval::default(), clock(base, 63))
        .unwrap();
    assert!(request.etag.is_none());
}

#[test]
fn discarded_requests_still_report_transport_http_and_legal_errors() {
    let base = Instant::now();
    for status in [None, Some(429), Some(451)] {
        let (mut state, mut feed) = ready(base);
        let mut filters = Filters::default();
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .unwrap();
        filters.set_repository_watched(201, false);
        state.reconcile_collection(&filters);
        filters.set_repository_watched(201, true);
        state.reconcile_collection(&filters);
        let result = status.map_or(Err(Error::Timeout), |status| {
            Ok(response(
                status,
                json!({}),
                &[("retry-after", "90"), ("x-ratelimit-remaining", "4")],
            ))
        });
        assert!(!state.finish(request, result, &mut feed, clock(base, 2)));
        assert!(state.problem().is_some());
        assert!(feed.events.is_empty());
        assert_eq!(
            state.blocked_repositories().len(),
            usize::from(status == Some(451))
        );
        if status.is_some() {
            assert!(
                state
                    .debug_summary(clock(base, 2))
                    .contains("rate_remaining: Some(4)")
            );
            assert!(
                state
                    .next_request(&filters, PollInterval::default(), clock(base, 91))
                    .is_none()
            );
            if status == Some(429) {
                assert_eq!(
                    state
                        .waiting_status(&filters, PollInterval::default(), clock(base, 3))
                        .as_deref(),
                    Some("Resuming in 01:29")
                );
                assert!(
                    state
                        .next_request(&filters, PollInterval::default(), clock(base, 92))
                        .is_some()
                );
            }
        } else {
            assert!(
                state
                    .next_request(&filters, PollInterval::default(), clock(base, 61))
                    .is_none()
            );
            assert!(
                state
                    .next_request(&filters, PollInterval::default(), clock(base, 62))
                    .is_some()
            );
        }
    }
}

#[test]
fn pause_and_refresh_clear_discard_without_accepting_stale_replies() {
    let base = Instant::now();
    for refresh in [false, true] {
        let (mut state, mut feed) = ready(base);
        let mut filters = Filters::default();
        let old = state
            .next_request(&filters, PollInterval::default(), clock(base, 2))
            .unwrap();
        filters.set_repository_watched(201, false);
        state.reconcile_collection(&filters);
        if refresh {
            state.refresh();
        } else {
            state.pause();
        }
        filters.set_repository_watched(201, true);
        state.reconcile_collection(&filters);
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 2))
                .is_none()
        );
        if refresh {
            for (second, body) in [
                (3, json!({"id":101,"login":"sample-alex"})),
                (4, json!([{"id":201,"full_name":"sample-org/widget-api"}])),
            ] {
                let request = state
                    .next_request(&filters, PollInterval::default(), clock(base, second))
                    .unwrap();
                assert!(state.finish(
                    request,
                    Ok(response(200, body, &[])),
                    &mut feed,
                    clock(base, second)
                ));
            }
        }
        let request = state
            .next_request(&filters, PollInterval::default(), clock(base, 5))
            .unwrap();
        assert!(!state.finish(
            old,
            Ok(response(200, events(), &[("retry-after", "900")])),
            &mut feed,
            clock(base, 5)
        ));
        assert!(state.finish(
            request,
            Ok(response(200, events(), &[])),
            &mut feed,
            clock(base, 5)
        ));
        assert_eq!(feed.events.len(), 1);
        assert!(
            state
                .next_request(&filters, PollInterval::default(), clock(base, 65))
                .is_some()
        );
    }
}

#[test]
fn polling_interval_is_a_validated_persistent_value() {
    assert!(PollInterval::try_from(0).is_err());
    assert!(PollInterval::try_from(14).is_err());
    assert!(PollInterval::try_from(86_401).is_err());
    let interval = PollInterval::try_from(120).unwrap();
    assert_eq!(serde_json::to_string(&interval).unwrap(), "120");
    assert_eq!(
        serde_json::from_str::<PollInterval>("120").unwrap(),
        interval
    );
}

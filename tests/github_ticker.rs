use gh_ticker::sources::github::{EventOrigin, FeedEvent, Filters, MockDataset};
use serde_json::json;

fn push() -> FeedEvent {
    FeedEvent::from_value(
        serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json")).unwrap(),
    )
    .unwrap()
}

#[test]
fn loads_captured_events_and_labeled_supplemental_examples() {
    let data = MockDataset::load().unwrap();
    assert_eq!(data.events.len(), 25);
    assert_eq!(
        data.events
            .iter()
            .filter(|item| item.origin == EventOrigin::Captured)
            .count(),
        20
    );
    assert_eq!(
        data.events
            .iter()
            .filter(|item| item.origin == EventOrigin::Synthetic)
            .count(),
        5
    );
    assert!(data.events.windows(2).all(|pair| {
        !gh_ticker::event_time::compare(pair[0].event.sort_at(), pair[1].event.sort_at()).is_lt()
    }));
}

#[test]
fn preserves_original_payload_including_unknown_fields() {
    let mut raw = push().raw().clone();
    raw["future_field"] = json!({"nested": [1, 2, 3]});
    let event = FeedEvent::from_value(raw.clone()).unwrap();
    assert_eq!(event.raw(), &raw);
}

#[test]
fn rejects_a_feed_without_its_required_envelope() {
    assert!(FeedEvent::from_value(json!({"type": "PushEvent", "payload": {}})).is_err());
    let mut raw = push().raw().clone();
    raw["payload"] = json!(null);
    assert!(FeedEvent::from_value(raw).is_err());
}

#[test]
fn unknown_types_are_kept_and_have_a_readable_fallback() {
    let mut raw = push().raw().clone();
    raw["type"] = json!("FutureGitHubEvent");
    raw["payload"] = json!({"new_action": true});
    let event = FeedEvent::from_value(raw).unwrap();
    assert_eq!(event.kind(), "FutureGitHubEvent");
    assert!(event.title().contains("FutureGitHubEvent"));
    assert!(Filters::default().allows(&event));
}

#[test]
fn push_title_does_not_invent_a_commit_count_or_commit_author() {
    let event = push();
    assert!(event.title().contains("sample-alex"));
    assert!(event.title().contains("fix-session"));
    assert!(!event.title().contains("commits"));
    assert_eq!(event.title(), "sample-alex pushed to fix-session");
    assert_eq!(event.kind(), "PushEvent");
    assert!(!event.title().contains("PR"));
}

#[test]
fn pull_request_actions_are_truthful_without_changing_source_fields() {
    let captured: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../fixtures/sources/github/captured/events.json"
    ))
    .unwrap();
    for (action, merged, verb) in [
        (Some("synchronize"), None, "pushed commits to"),
        (Some("opened"), Some(true), "opened"),
        (Some("reopened"), None, "reopened"),
        (Some("closed"), Some(true), "merged"),
        (Some("closed"), Some(false), "closed"),
        (Some("closed"), None, "closed"),
        (None, Some(true), "updated"),
    ] {
        let mut raw = captured[0].clone();
        raw["type"] = json!("PullRequestEvent");
        raw["payload"] = json!({"pull_request": {"title": "Fix session expiry"}});
        if let Some(action) = action {
            raw["payload"]["action"] = json!(action);
        }
        if let Some(merged) = merged {
            raw["payload"]["pull_request"]["merged"] = json!(merged);
        }
        let event = FeedEvent::from_value(raw.clone()).unwrap();
        assert_eq!(
            event.title(),
            format!("tasteee {verb} PR: Fix session expiry")
        );
        assert_eq!(event.kind(), "PullRequestEvent");
        assert_eq!(event.action(), action);
        assert_eq!(event.raw(), &raw);
        let mut filters = Filters::default();
        filters.set_kind("PushEvent".into(), false);
        assert!(filters.allows(&event));
        filters.set_kind("PullRequestEvent".into(), false);
        assert!(!filters.allows(&event));
    }
}

#[test]
fn opening_pull_request_fixture_is_unchanged() {
    let raw = serde_json::from_str(include_str!(
        "../fixtures/sources/github/events/pull-request.json"
    ))
    .unwrap();
    let event = FeedEvent::from_value(raw).unwrap();
    assert_eq!(event.title(), "sample-alex opened PR: Fix session expiry");
    assert_eq!(event.action(), Some("opened"));
}

#[test]
fn repository_filters_use_stable_ids_not_display_names() {
    let mut event = push().raw().clone();
    event["repo"]["name"] = json!("renamed-org/renamed-repository");
    let event = FeedEvent::from_value(event).unwrap();
    let mut filters = Filters::default();
    filters.set_repository(201, false);
    assert!(!filters.allows(&event));
    filters.set_repository(201, true);
    assert!(filters.allows(&event));
}

#[test]
fn types_and_people_intersect_with_repository_selection() {
    let event = push();
    let mut filters = Filters::default();
    filters.set_kind("PushEvent".into(), false);
    assert!(!filters.allows(&event));
    filters.set_kind("PushEvent".into(), true);
    filters.set_actor(101, false);
    assert!(!filters.allows(&event));
    filters.set_repository(201, false);
    filters.set_actor(101, true);
    assert!(!filters.allows(&event));
}

#[test]
fn search_is_temporary_and_does_not_bypass_settings() {
    let data = MockDataset::load().unwrap();
    let mut filters = Filters::default();
    assert_eq!(data.visible(&filters, "  FIX-SESSION  ").len(), 1);
    filters.set_repository(201, false);
    assert!(data.visible(&filters, "fix-session").is_empty());
    assert_eq!(data.visible(&filters, "").len(), 20);
}

#[test]
fn settings_catalog_includes_empty_repositories_and_all_feed_types() {
    let data = MockDataset::load().unwrap();
    assert_eq!(data.repositories.len(), 6);
    assert!(data.event_types().iter().any(|kind| kind == "CreateEvent"));
    assert!(data.event_types().iter().any(|kind| kind == "PushEvent"));
    assert!(
        data.actors()
            .iter()
            .any(|actor| actor.login == "sample-alex")
    );
}

#[test]
fn all_filters_default_to_included_and_survive_serialization() {
    let mut filters = Filters::default();
    assert!(filters.allows(&push()));
    filters.set_repository(201, false);
    filters.set_kind("PushEvent".into(), false);
    filters.set_actor(101, false);
    let bytes = serde_json::to_vec(&filters).unwrap();
    let restored: Filters = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored, filters);
}

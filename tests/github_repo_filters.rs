use gh_ticker::sources::github::{FeedEvent, Filters};
use serde_json::{Value, json};

fn event(repository: u64, kind: &str) -> FeedEvent {
    let mut raw: Value =
        serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json")).unwrap();
    raw["repo"]["id"] = json!(repository);
    raw["type"] = json!(kind);
    FeedEvent::from_value(raw).unwrap()
}

#[test]
fn per_repo_type_selection_does_not_affect_other_repositories() {
    let mut filters = Filters::default();
    filters.set_all_repository_kinds(201, false);
    filters.set_repository_kind(201, "PushEvent".into(), true);
    assert!(filters.allows(&event(201, "PushEvent")));
    assert!(!filters.allows(&event(201, "IssueCommentEvent")));
    assert!(filters.allows(&event(202, "IssueCommentEvent")));
    assert!(!filters.allows(&event(201, "FutureEvent")));
}

#[test]
fn global_filters_and_parent_repo_still_apply_to_selected_children() {
    let mut filters = Filters::default();
    filters.set_repository_kind(201, "PushEvent".into(), true);
    filters.set_kind("PushEvent".into(), false);
    assert!(!filters.allows(&event(201, "PushEvent")));
    filters.set_kind("PushEvent".into(), true);
    filters.set_repository(201, false);
    assert!(!filters.allows(&event(201, "PushEvent")));
    assert!(filters.repository_kind_selected(201, "PushEvent"));
}

#[test]
fn repo_all_on_restores_default_including_future_types() {
    let mut filters = Filters::default();
    filters.set_all_repository_kinds(201, false);
    filters.set_all_repository_kinds(201, true);
    assert_eq!(filters, Filters::default());
    assert!(filters.allows(&event(201, "FutureEvent")));
}

#[test]
fn per_repo_selections_round_trip_and_older_settings_still_parse() {
    let mut filters = Filters::default();
    filters.set_all_repository_kinds(201, false);
    filters.set_repository_kind(201, "PushEvent".into(), true);
    filters.set_repository_kind(201, "PullRequestReviewEvent".into(), true);
    let restored: Filters =
        serde_json::from_str(&serde_json::to_string(&filters).unwrap()).unwrap();
    assert_eq!(restored, filters);
    assert!(restored.allows(&event(201, "PullRequestReviewEvent")));
    let old: Filters = serde_json::from_str(r#"{"hidden_repositories":[201]}"#).unwrap();
    assert!(!old.allows(&event(201, "PushEvent")));
    assert!(old.allows(&event(202, "PushEvent")));
}

use gh_ticker::sources::github::{FeedEvent, Filters, Repository, owners::group_repositories};
use serde_json::{Value, json};

fn event(id: u64, name: &str) -> FeedEvent {
    let mut raw: Value =
        serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json")).unwrap();
    raw["repo"]["id"] = json!(id);
    raw["repo"]["name"] = json!(name);
    FeedEvent::from_value(raw).unwrap()
}

#[test]
fn owner_off_includes_future_repos_and_child_can_enable_only_itself() {
    let mut filters = Filters::default();
    filters.set_owner("Sample-Org", false);
    assert!(!filters.allows(&event(201, "sample-org/first")));
    assert!(!filters.allows(&event(202, "sample-org/new-repo")));
    assert!(filters.allows(&event(203, "other-org/repo")));
    filters.set_owner_repository("sample-org", 201, true);
    assert!(filters.allows(&event(201, "sample-org/first")));
    assert!(!filters.allows(&event(202, "sample-org/new-repo")));
    filters.set_owner("sample-org", true);
    assert!(filters.allows(&event(202, "sample-org/new-repo")));
}

#[test]
fn owner_rules_and_all_child_filters_survive_serialization() {
    let mut filters = Filters::default();
    filters.set_owner("sample-org", false);
    filters.set_owner_repository("sample-org", 201, true);
    filters.set_repository_kind(201, "PushEvent".into(), false);
    let restored: Filters =
        serde_json::from_str(&serde_json::to_string(&filters).unwrap()).unwrap();
    assert_eq!(restored, filters);
    assert!(restored.repository_allowed(201, "sample-org/first"));
    assert!(!restored.allows(&event(201, "sample-org/first")));
    assert!(!restored.repository_allowed(202, "sample-org/future"));
}

#[test]
fn catalog_owner_controls_old_events_after_a_repository_transfer() {
    use gh_ticker::sources::github::{EventOrigin, Feed};
    let mut feed = Feed::default();
    feed.ingest(vec![event(201, "old-owner/repo")], EventOrigin::Live);
    feed.set_repositories(vec![Repository {
        id: 201,
        full_name: "new-owner/repo".into(),
    }]);
    let mut filters = Filters::default();
    filters.set_owner("new-owner", false);
    assert!(feed.visible(&filters, "").is_empty());
    filters.set_owner("new-owner", true);
    filters.set_owner("old-owner", false);
    assert_eq!(feed.visible(&filters, "").len(), 1);
    assert_eq!(feed.visible(&filters, "new-owner").len(), 1);
    assert_eq!(feed.events[0].event.repository_name(), "old-owner/repo");
}

#[test]
fn search_keeps_the_owner_and_all_children_for_owner_bulk_selection() {
    let repos = vec![
        Repository {
            id: 1,
            full_name: "org-a/api".into(),
        },
        Repository {
            id: 2,
            full_name: "org-a/web".into(),
        },
        Repository {
            id: 3,
            full_name: "org-b/api".into(),
        },
    ];
    let groups = group_repositories(&repos, "org-a/api");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].owner, "org-a");
    assert_eq!(groups[0].repositories.len(), 2);
    assert_eq!(groups[0].matching.len(), 1);
    assert_eq!(groups[0].matching[0].id, 1);
}

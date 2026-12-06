use gh_ticker::sources::github::{FeedEvent, Filters, Repository};
use serde_json::{Value, json};

fn repository(id: u64, name: &str) -> Repository {
    Repository {
        id,
        full_name: name.into(),
    }
}

fn event(id: u64, name: &str) -> FeedEvent {
    let mut raw: Value =
        serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json")).unwrap();
    raw["repo"]["id"] = json!(id);
    raw["repo"]["name"] = json!(name);
    FeedEvent::from_value(raw).unwrap()
}

fn restart(filters: &Filters) -> Filters {
    let restored = serde_json::from_str(&serde_json::to_string(filters).unwrap()).unwrap();
    assert_eq!(*filters, restored);
    restored
}

#[test]
fn default_states_are_enabled_shown_and_watched() {
    let filters = Filters::default();
    assert!(filters.owner_participating("Org"));
    assert!(filters.owner_watched("Org"));
    assert!(filters.repository_participating(1, "org/repo"));
    assert!(filters.repository_enabled(1));
    assert!(filters.repository_allowed(1, "org/repo"));
    assert!(filters.repository_watched(1, "org/repo"));
}

#[test]
fn old_json_migrates_display_eligibility_not_parent_gated_state() {
    let mut filters: Filters = serde_json::from_value(json!({
        "hidden_repositories": [2],
        "owner_selections": {"org": [3]},
        "hidden_types": ["PushEvent"],
        "hidden_actors": [99],
        "repository_types": {"1": {"default_enabled": false, "exceptions": []}}
    }))
    .unwrap();
    let catalog = [
        repository(1, "other/shown"),
        repository(2, "other/hidden"),
        repository(3, "org/selected"),
        repository(4, "org/unselected"),
    ];
    for (repo, expected) in catalog.iter().zip([true, false, true, false]) {
        assert_eq!(
            filters.repository_watched(repo.id, &repo.full_name),
            expected
        );
        assert!(filters.repository_participating(repo.id, &repo.full_name));
    }
    assert!(!filters.owner_watched("ORG"));
    assert!(filters.reconcile_repositories(&catalog));
    assert!(!filters.reconcile_repositories(&catalog));
    filters = restart(&filters);
    filters.set_owner("org", true);
    filters.set_repository(2, true);
    assert!(filters.repository_watched(1, "other/shown"));
    assert!(!filters.repository_watched(2, "other/hidden"));
    assert!(filters.repository_watched(3, "org/selected"));
    assert!(!filters.repository_watched(4, "org/unselected"));
    assert!(!filters.kind_enabled("PushEvent"));
    assert!(!filters.actor_enabled(99));
    assert!(!filters.repository_kind_selected(1, "PushEvent"));
}

#[test]
fn display_hide_preserves_collection_and_unwatch_preserves_history_visibility() {
    let mut filters = Filters::default();
    filters.reconcile_repositories(&[repository(1, "org/repo")]);
    filters.set_owner_repository("org", 1, false);
    assert!(!filters.allows(&event(1, "org/repo")));
    assert!(filters.repository_watched(1, "org/repo"));
    filters.set_owner_repository("org", 1, true);
    filters.set_repository_watched(1, false);
    assert!(filters.allows(&event(1, "org/repo")));
    assert!(!filters.repository_watched(1, "org/repo"));
    filters.set_owner_repository("org", 1, true);
    assert!(filters.repository_watched(1, "org/repo"));
    restart(&filters);
}

#[test]
fn hiding_without_reconciliation_captures_legacy_fallback_before_mutation() {
    let mut filters = Filters::default();
    filters.set_owner_repository("org", 1, false);
    assert!(filters.repository_watched(1, "org/repo"));
    filters.set_repository(2, false);
    assert!(filters.repository_watched(2, "other/repo"));
    let mut old: Filters = serde_json::from_value(json!({"hidden_repositories": [3]})).unwrap();
    old.set_owner_repository("org", 3, false);
    assert!(!old.repository_watched(3, "org/hidden"));
    old.set_owner_repository("org", 3, true);
    assert!(old.repository_watched(3, "org/hidden"));
}

#[test]
fn repository_disable_preserves_both_saved_watch_choices_and_display() {
    for watched in [true, false] {
        let mut filters = Filters::default();
        filters.set_repository_watched(1, watched);
        filters.set_repository_participating(1, false);
        assert!(filters.repository_enabled(1));
        assert!(!filters.repository_allowed(1, "org/repo"));
        assert!(!filters.repository_watched(1, "org/repo"));
        filters = restart(&filters);
        filters.set_repository_participating(1, true);
        assert!(filters.repository_allowed(1, "org/repo"));
        assert_eq!(filters.repository_watched(1, "org/repo"), watched);
    }
}

#[test]
fn showing_a_disabled_repository_never_starts_watch_or_enables_it() {
    let mut filters = Filters::default();
    filters.set_repository_watched(1, false);
    filters.set_repository_participating(1, false);
    filters.set_owner_repository("org", 1, true);
    assert!(!filters.repository_participating(1, "org/repo"));
    filters.set_repository_participating(1, true);
    assert!(!filters.repository_watched(1, "org/repo"));
    filters.set_owner_participating("ORG", false);
    filters.set_owner_repository("org", 1, true);
    filters.set_owner_participating("org", true);
    assert!(!filters.repository_watched(1, "org/repo"));
}

#[test]
fn owner_disable_is_a_parent_gate_not_a_child_preference_mutation() {
    let catalog = [repository(1, "org/watched"), repository(2, "org/unwatched")];
    let mut filters = Filters::default();
    filters.reconcile_repositories(&catalog);
    filters.set_repository_watched(2, false);
    filters.set_owner_participating("ORG", false);
    filters.set_repository_participating(1, true);
    assert!(!filters.repository_allowed(1, "org/watched"));
    assert!(!filters.repository_watched(1, "org/watched"));
    filters = restart(&filters);
    filters.set_owner_participating("org", true);
    assert!(filters.repository_participating(1, "org/watched"));
    assert!(filters.repository_participating(2, "org/unwatched"));
    assert!(filters.repository_watched(1, "org/watched"));
    assert!(!filters.repository_watched(2, "org/unwatched"));
}

#[test]
fn discovery_under_disabled_owner_explicitly_disables_only_new_children() {
    let mut filters = Filters::default();
    filters.reconcile_repositories(&[repository(1, "org/existing")]);
    filters.set_owner_participating("org", false);
    let catalog = [repository(1, "org/existing"), repository(2, "ORG/new")];
    assert!(filters.reconcile_repositories(&catalog));
    assert!(!filters.reconcile_repositories(&catalog));
    filters = restart(&filters);
    filters.set_owner_participating("ORG", true);
    assert!(filters.repository_participating(1, "org/existing"));
    assert!(!filters.repository_participating(2, "org/new"));
    filters.set_repository_participating(2, true);
    assert!(filters.repository_watched(2, "org/new"));
}

#[test]
fn owner_baselines_apply_to_discovery_not_existing_children() {
    let mut filters = Filters::default();
    filters.reconcile_repositories(&[repository(1, "org/existing")]);
    filters.set_owner_watched("ORG", false);
    assert!(!filters.owner_watched("org"));
    assert!(filters.repository_watched(1, "org/existing"));
    filters.reconcile_repositories(&[repository(2, "org/new-unwatched")]);
    assert!(filters.repository_participating(2, "org/new-unwatched"));
    assert!(filters.repository_allowed(2, "org/new-unwatched"));
    assert!(!filters.repository_watched(2, "org/new-unwatched"));
    filters.set_owner_watched("org", true);
    filters.reconcile_repositories(&[repository(3, "org/new-watched")]);
    assert!(filters.repository_watched(3, "org/new-watched"));
    assert!(!filters.repository_watched(2, "org/new-unwatched"));
    restart(&filters);
}

#[test]
fn legacy_owner_hide_preserves_registered_watch_and_future_baseline() {
    let mut filters = Filters::default();
    filters.reconcile_repositories(&[repository(1, "org/watched"), repository(2, "org/unwatched")]);
    filters.set_repository_watched(2, false);
    filters.set_owner("ORG", false);
    assert!(filters.repository_watched(1, "org/watched"));
    assert!(!filters.repository_watched(2, "org/unwatched"));
    assert!(!filters.repository_allowed(1, "org/watched"));
    assert!(filters.owner_watched("org"));
    filters.set_owner("org", true);
    assert!(filters.owner_watched("org"));
    filters.reconcile_repositories(&[repository(3, "org/new")]);
    assert!(filters.repository_watched(3, "org/new"));
    filters.set_owner("org", false);
    filters.set_owner_watched("ORG", true);
    filters = restart(&filters);
    filters.reconcile_repositories(&[repository(4, "org/new-watched")]);
    assert!(filters.repository_watched(4, "org/new-watched"));
    assert!(!filters.repository_allowed(4, "org/new-watched"));
    filters.set_owner("org", true);
    assert!(!filters.repository_watched(2, "org/unwatched"));
    assert!(filters.repository_watched(3, "org/new"));
}

#[test]
fn legacy_owner_json_keeps_future_children_unwatched_unless_explicitly_overridden() {
    let mut filters: Filters =
        serde_json::from_value(json!({"owner_selections": {"org": []}})).unwrap();
    assert!(!filters.owner_watched("ORG"));
    filters.reconcile_repositories(&[repository(1, "org/new")]);
    assert!(filters.repository_participating(1, "org/new"));
    assert!(!filters.repository_watched(1, "org/new"));
    filters.set_owner_watched("org", true);
    filters.reconcile_repositories(&[repository(2, "org/next")]);
    assert!(filters.repository_watched(2, "org/next"));
    assert!(!filters.repository_watched(1, "org/new"));
}

#[test]
fn stable_ids_preserve_preferences_across_catalog_renames_and_transfers() {
    let mut filters = Filters::default();
    filters.set_owner_watched("old", false);
    filters.reconcile_repositories(&[repository(1, "old/repo")]);
    assert!(!filters.reconcile_repositories(&[repository(1, "new/renamed")]));
    assert!(!filters.repository_watched(1, "new/renamed"));
    filters.set_repository_watched(1, true);
    filters.set_owner_participating("new", false);
    assert!(!filters.repository_watched(1, "new/renamed"));
    assert!(filters.repository_watched(1, "old/repo"));
}

#[test]
fn explicit_preferences_survive_discovery_and_disabled_parent() {
    let mut filters = Filters::default();
    filters.set_owner_participating("org", false);
    filters.set_repository_participating(1, true);
    filters.set_repository_watched(1, false);
    filters.reconcile_repositories(&[repository(1, "org/repo")]);
    filters.set_owner_participating("org", true);
    assert!(filters.repository_participating(1, "org/repo"));
    assert!(!filters.repository_watched(1, "org/repo"));
    filters.set_repository_participating(1, false);
    filters.set_repository_watched(1, true);
    filters = restart(&filters);
    filters.set_repository_participating(1, true);
    assert!(filters.repository_watched(1, "org/repo"));
}

#[test]
fn type_and_actor_filters_never_change_collection() {
    let event = event(1, "org/repo");
    for scope in [
        "actor",
        "type",
        "repository-type",
        "all-repository-types",
        "combined",
    ] {
        for watched in [true, false] {
            let mut filters = Filters::default();
            filters.reconcile_repositories(&[repository(1, "org/repo")]);
            filters.set_repository_watched(1, watched);
            match scope {
                "actor" => filters.set_actor(event.actor().id, false),
                "type" => filters.set_kind(event.kind().into(), false),
                "repository-type" => filters.set_repository_kind(1, event.kind().into(), false),
                "all-repository-types" => filters.set_all_repository_kinds(1, false),
                "combined" => {
                    filters.set_actor(event.actor().id, false);
                    filters.set_kind(event.kind().into(), false);
                    filters.set_all_repository_kinds(1, false);
                }
                _ => unreachable!(),
            }
            filters = restart(&filters);
            assert!(!filters.allows(&event), "{scope}");
            assert!(filters.repository_participating(1, "org/repo"));
            assert!(filters.repository_allowed(1, "org/repo"));
            assert_eq!(
                filters.repository_watched(1, "org/repo"),
                watched,
                "{scope}"
            );
            filters.reset_display();
            assert!(filters.allows(&event));
            assert_eq!(
                filters.repository_watched(1, "org/repo"),
                watched,
                "{scope}"
            );
            restart(&filters);
        }
    }
}

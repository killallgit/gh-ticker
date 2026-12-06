use gh_ticker::sources::github::{
    Filters, MockDataset,
    drilldown::{Drilldown, GroupKey, Grouping, groups},
};

#[test]
fn groups_events_by_repository_type_and_actor() {
    let data = MockDataset::load().unwrap();
    let entries = data.visible(&Filters::default(), "");
    let repos = groups(&entries, Grouping::Repositories);
    assert_eq!(repos.len(), 2);
    assert_eq!(
        repos
            .iter()
            .find(|group| group.key == GroupKey::Repository(201))
            .unwrap()
            .count,
        5
    );
    let types = groups(&entries, Grouping::EventTypes);
    assert_eq!(types.iter().map(|group| group.count).sum::<usize>(), 25);
    let people = groups(&entries, Grouping::People);
    assert_eq!(
        people
            .iter()
            .find(|group| group.key == GroupKey::Actor(101))
            .unwrap()
            .count,
        2
    );
}

#[test]
fn latest_events_and_latest_groups_are_first_even_if_arrival_order_differs() {
    use gh_ticker::sources::github::{EventOrigin, Feed, FeedEvent};
    use serde_json::{Value, json};
    let raw: Value =
        serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json")).unwrap();
    let make = |id: &str, repository: u64, date: &str| {
        let mut value = raw.clone();
        value["id"] = json!(id);
        value["repo"]["id"] = json!(repository);
        value["created_at"] = json!(date);
        FeedEvent::from_value(value).unwrap()
    };
    let mut feed = Feed::default();
    feed.ingest(
        vec![
            make("old", 201, "2026-01-01T00:00:00Z"),
            make("latest", 202, "2026-03-01T00:00:00Z"),
        ],
        EventOrigin::Live,
    );
    feed.ingest(
        vec![make("late-arriving-old", 201, "2026-02-01T00:00:00Z")],
        EventOrigin::Live,
    );
    let visible = feed.visible(&Filters::default(), "");
    assert_eq!(visible[0].event.id(), "latest");
    let grouped = groups(&visible, Grouping::Repositories);
    assert_eq!(grouped[0].key, GroupKey::Repository(202));
    assert_eq!(grouped[0].count, 1);
    assert_eq!(grouped[1].count, 2);
}

#[test]
fn drilldown_combines_facets_and_does_not_mutate_settings() {
    let data = MockDataset::load().unwrap();
    let mut drill = Drilldown::default();
    drill.select(GroupKey::Repository(201));
    drill.select(GroupKey::Kind("PushEvent".into()));
    drill.select(GroupKey::Actor(101));
    let filters = Filters::default();
    let entries: Vec<_> = data
        .visible(&filters, "fix-session")
        .into_iter()
        .filter(|item| drill.matches_activity(&item.event))
        .collect();
    assert_eq!(entries.len(), 1);
    let mut hidden = filters.clone();
    hidden.set_repository(201, false);
    assert!(
        data.visible(&hidden, "")
            .into_iter()
            .all(|item| !drill.matches_activity(&item.event))
    );
    assert_eq!(filters, Filters::default());
}

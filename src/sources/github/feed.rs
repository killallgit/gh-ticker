use std::collections::{BTreeMap, BTreeSet};

use super::{ActivityRecord, Actor, FeedEvent, Filters, Repository, events::FEED_TYPES};

pub const MAX_EVENTS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventOrigin {
    Live,
    Observed,
    Captured,
    Synthetic,
}

impl EventOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Live => "GitHub",
            Self::Observed => "Observed",
            Self::Captured => "Captured",
            Self::Synthetic => "Synthetic",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub event: ActivityRecord,
    pub origin: EventOrigin,
}

/// In-memory GitHub feed. Other providers are not required to use this shape.
#[derive(Debug, Default)]
pub struct Feed {
    pub events: Vec<Entry>,
    pub repositories: Vec<Repository>,
}

impl Feed {
    pub fn ingest(&mut self, events: Vec<FeedEvent>, origin: EventOrigin) {
        self.ingest_records(
            events.into_iter().map(ActivityRecord::from).collect(),
            origin,
        );
    }

    pub fn ingest_records(&mut self, events: Vec<ActivityRecord>, origin: EventOrigin) {
        let mut seen: BTreeSet<_> = self
            .events
            .iter()
            .map(|item| item.event.id().to_owned())
            .collect();
        for event in events {
            if seen.insert(event.id().to_owned()) {
                self.events.push(Entry { event, origin });
            }
        }
        self.events.sort_by(|a, b| {
            crate::event_time::compare(b.event.sort_at(), a.event.sort_at())
                .then_with(|| b.event.id().cmp(a.event.id()))
        });
        self.events.truncate(MAX_EVENTS);
    }

    pub fn set_repositories(&mut self, repositories: Vec<Repository>) {
        self.repositories = repositories
            .into_iter()
            .map(|repo| (repo.id, repo))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect();
        self.repositories
            .sort_by_key(|repo| repo.full_name.to_lowercase());
        let ids: BTreeSet<_> = self.repositories.iter().map(|repo| repo.id).collect();
        self.events
            .retain(|item| ids.contains(&item.event.repository_id()));
    }

    pub fn visible(&self, filters: &Filters, query: &str) -> Vec<&Entry> {
        self.visible_in_catalog(filters, query, &self.repositories)
    }

    pub fn visible_in_catalog<'a>(
        &'a self,
        filters: &Filters,
        query: &str,
        repositories: &[Repository],
    ) -> Vec<&'a Entry> {
        let normalized_query = query.trim().to_lowercase();
        let names: BTreeMap<_, _> = repositories
            .iter()
            .map(|repo| (repo.id, repo.full_name.as_str()))
            .collect();
        self.events
            .iter()
            .filter(|item| {
                let current_name = names
                    .get(&item.event.repository_id())
                    .copied()
                    .unwrap_or(item.event.repository_name());
                filters.allows_activity_in_repository(&item.event, current_name)
                    && (normalized_query.is_empty()
                        || item.event.matches_text(query)
                        || current_name.to_lowercase().contains(&normalized_query))
            })
            .collect()
    }

    pub fn event_types(&self) -> Vec<String> {
        FEED_TYPES
            .iter()
            .map(|kind| (*kind).to_owned())
            .chain(
                super::resources::ResourceKind::ALL
                    .into_iter()
                    .map(|kind| kind.observation_kind().to_owned()),
            )
            .chain(self.events.iter().map(|item| item.event.kind().to_owned()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn actors(&self) -> Vec<Actor> {
        let mut actors: Vec<_> = self
            .events
            .iter()
            .filter_map(|item| item.event.actor())
            .map(|actor| (actor.id, actor.clone()))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect();
        actors.sort_by_key(|actor| actor.login.to_lowercase());
        actors
    }
}

#[cfg(test)]
mod activity_tests {
    use super::super::{
        drilldown::{Drilldown, Grouping, groups},
        resources::{ResourceChange, ResourceKind, ResourceObservation, ResourceScope},
    };
    use super::*;

    fn observation(id: &str, at: &str) -> ActivityRecord {
        ResourceObservation {
            id: id.into(),
            scope: ResourceScope {
                host: "github.com".into(),
                account_id: 1,
                repository_id: 201,
                repository_name: "org/repo".into(),
            },
            kind: ResourceKind::Branches,
            key: "main".into(),
            label: "main".into(),
            observed_at: at.into(),
            source_updated_at: Some("2026-01-01T00:00:00Z".into()),
            change: ResourceChange::Changed,
            raw: serde_json::json!({"author":"not-an-actor"}),
        }
        .into()
    }

    #[test]
    fn unknown_actors_are_not_people_or_positive_actor_matches() {
        let record = observation("obs", "2026-01-02T00:00:00.123Z");
        let mut filters = Filters::default();
        filters.set_actor(0, false);
        filters.set_actor(1, false);
        assert!(filters.allows_activity(&record));
        assert!(Drilldown::default().matches_activity(&record));
        assert!(
            !Drilldown {
                actor: Some(0),
                ..Default::default()
            }
            .matches_activity(&record)
        );
        assert!(!record.matches_text("not-an-actor"));
        for query in ["main", "org/repo", "BranchObservation"] {
            assert!(record.matches_text(query));
        }
        let mut feed = Feed::default();
        feed.ingest_records(vec![record], EventOrigin::Observed);
        assert!(feed.actors().is_empty());
        let visible = feed.visible(&filters, "");
        assert!(groups(&visible, Grouping::People).is_empty());
        assert_eq!(
            groups(&visible, Grouping::EventTypes)[0].label,
            "BranchObservation"
        );
        assert_eq!(
            feed.event_types()
                .iter()
                .filter(|kind| *kind == "BranchObservation")
                .count(),
            1
        );
    }

    #[test]
    fn legacy_preferences_fall_back_until_explicit_new_kind_choice() {
        let record = observation("obs", "2026-01-02T00:00:00Z");
        let mut filters: Filters =
            serde_json::from_value(serde_json::json!({"hidden_types":["PushEvent"]})).unwrap();
        let before = filters.clone();
        assert!(!filters.allows_activity(&record));
        assert!(!filters.kind_enabled("BranchObservation"));
        assert_eq!(filters, before);
        filters.set_kind("BranchObservation".into(), true);
        assert!(filters.allows_activity(&record));
        filters.set_repository_kind(201, "PushEvent".into(), false);
        assert!(!filters.allows_activity(&record));
        filters.set_repository_kind(201, "BranchObservation".into(), true);
        assert!(filters.allows_activity(&record));
        let restored: Filters =
            serde_json::from_str(&serde_json::to_string(&filters).unwrap()).unwrap();
        assert!(restored.allows_activity(&record));
        filters.set_all_repository_kinds(201, false);
        assert!(!filters.allows_activity(&record));
        assert!(!filters.repository_kind_selected(201, "WorkflowRunObservation"));
        filters.set_repository_kind(201, "PushEvent".into(), true);
        assert!(filters.allows_activity(&record));
        filters.set_repository_kind(201, "BranchObservation".into(), false);
        assert!(!filters.allows_activity(&record));
        filters.set_all_repository_kinds(201, true);
        assert!(filters.allows_activity(&record));
        filters.set_repository(201, false);
        assert!(!filters.allows_activity(&record));
    }

    #[test]
    fn mixed_precision_and_offset_times_sort_by_instant_with_id_ties() {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../fixtures/sources/github/events/push.json"
        ))
        .unwrap();
        let make_event = |id: &str, at: &str| {
            let mut value = raw.clone();
            value["id"] = serde_json::json!(id);
            value["created_at"] = serde_json::json!(at);
            FeedEvent::from_value(value).unwrap().into()
        };
        let mut feed = Feed::default();
        feed.ingest_records(
            vec![
                make_event("early", "2026-01-02T02:00:00+02:00"),
                observation("middle", "2026-01-02T00:00:00.123Z"),
                make_event("latest", "2026-01-02T00:00:01Z"),
                observation("z-tie", "2026-01-02T00:00:01.000Z"),
            ],
            EventOrigin::Observed,
        );
        assert_eq!(
            feed.events
                .iter()
                .map(|entry| entry.event.id())
                .collect::<Vec<_>>(),
            ["z-tie", "latest", "middle", "early"]
        );
        let visible = feed.visible(&Filters::default(), "");
        let grouped = groups(&visible, Grouping::Repositories);
        assert!(!crate::event_time::compare(&grouped[0].latest_at, "2026-01-02T00:00:01Z").is_lt());
        let tooltip = crate::event_time::tooltip(&feed.events[0].event, EventOrigin::Observed);
        assert!(tooltip.contains("not occurrence time"));
        assert!(tooltip.contains("Source updated 2026-01-01"));
    }
}

use std::collections::{BTreeMap, BTreeSet};

use super::{Actor, FeedEvent, Filters, Repository, events::FEED_TYPES};

pub const MAX_EVENTS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventOrigin {
    Live,
    Captured,
    Synthetic,
}

impl EventOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Live => "GitHub",
            Self::Captured => "Captured",
            Self::Synthetic => "Synthetic",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub event: FeedEvent,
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
            b.event
                .created_at()
                .cmp(a.event.created_at())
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
                filters.allows_in_repository(&item.event, current_name)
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
            .chain(self.events.iter().map(|item| item.event.kind().to_owned()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn actors(&self) -> Vec<Actor> {
        let mut actors: Vec<_> = self
            .events
            .iter()
            .map(|item| (item.event.actor().id, item.event.actor().clone()))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect();
        actors.sort_by_key(|actor| actor.login.to_lowercase());
        actors
    }
}

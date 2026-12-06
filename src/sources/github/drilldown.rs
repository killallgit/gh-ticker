use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{ActivityRecord, Entry, FeedEvent};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Grouping {
    #[default]
    All,
    Repositories,
    EventTypes,
    People,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    Repository(u64),
    Kind(String),
    Actor(u64),
}

#[derive(Debug)]
pub struct Group {
    pub key: GroupKey,
    pub label: String,
    pub count: usize,
    pub latest_at: String,
}

/// View facets, independent of repository subscriptions and global display settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drilldown {
    pub repository: Option<u64>,
    pub kind: Option<String>,
    pub actor: Option<u64>,
}

impl Drilldown {
    pub fn select(&mut self, key: GroupKey) {
        match key {
            GroupKey::Repository(id) => self.repository = Some(id),
            GroupKey::Kind(kind) => self.kind = Some(kind),
            GroupKey::Actor(id) => self.actor = Some(id),
        }
    }
    pub fn matches(&self, event: &FeedEvent) -> bool {
        self.repository.is_none_or(|id| id == event.repository_id())
            && self.kind.as_ref().is_none_or(|kind| kind == event.kind())
            && self.actor.is_none_or(|id| id == event.actor().id)
    }
    pub fn matches_activity(&self, activity: &ActivityRecord) -> bool {
        self.repository
            .is_none_or(|id| id == activity.repository_id())
            && self
                .kind
                .as_ref()
                .is_none_or(|kind| kind == activity.kind())
            && self
                .actor
                .is_none_or(|id| activity.actor().is_some_and(|actor| id == actor.id))
    }
    pub fn is_active(&self) -> bool {
        self.repository.is_some() || self.kind.is_some() || self.actor.is_some()
    }
}

pub fn groups(entries: &[&Entry], grouping: Grouping) -> Vec<Group> {
    let mut grouped: BTreeMap<GroupKey, Group> = BTreeMap::new();
    for entry in entries {
        let event = &entry.event;
        let (key, label) = match grouping {
            Grouping::Repositories => (
                GroupKey::Repository(event.repository_id()),
                event.repository_name().to_owned(),
            ),
            Grouping::EventTypes => (
                GroupKey::Kind(event.kind().to_owned()),
                event.kind().to_owned(),
            ),
            Grouping::People => {
                let Some(actor) = event.actor() else { continue };
                (GroupKey::Actor(actor.id), actor.login.clone())
            }
            Grouping::All => continue,
        };
        let group = grouped.entry(key.clone()).or_insert(Group {
            key,
            label,
            count: 0,
            latest_at: event.sort_at().to_owned(),
        });
        group.count += 1;
        if crate::event_time::compare(event.sort_at(), &group.latest_at).is_gt() {
            group.latest_at = event.sort_at().to_owned();
        }
    }
    let mut grouped: Vec<_> = grouped.into_values().collect();
    grouped.sort_by(|a, b| {
        crate::event_time::compare(&b.latest_at, &a.latest_at)
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    grouped
}

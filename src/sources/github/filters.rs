use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::FeedEvent;

/// Exclusions default to empty, so unseen repos, actors, and types are included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    hidden_repositories: BTreeSet<u64>,
    owner_selections: BTreeMap<String, BTreeSet<u64>>,
    hidden_types: BTreeSet<String>,
    hidden_actors: BTreeSet<u64>,
    repository_types: BTreeMap<u64, TypeSelection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct TypeSelection {
    default_enabled: bool,
    exceptions: BTreeSet<String>,
}

impl Default for TypeSelection {
    fn default() -> Self {
        Self {
            default_enabled: true,
            exceptions: BTreeSet::new(),
        }
    }
}

impl Filters {
    pub fn repository_enabled(&self, id: u64) -> bool {
        !self.hidden_repositories.contains(&id)
    }
    /// Missing owner rule includes all repos; an explicit rule whitelists its children.
    pub fn repository_allowed(&self, id: u64, full_name: &str) -> bool {
        self.repository_enabled(id)
            && self
                .owner_selections
                .get(&super::owners::owner_of(full_name).to_ascii_lowercase())
                .is_none_or(|selected| selected.contains(&id))
    }

    pub fn set_owner(&mut self, owner: &str, enabled: bool) {
        let key = owner.to_ascii_lowercase();
        if enabled {
            self.owner_selections.remove(&key);
        } else {
            self.owner_selections.insert(key, BTreeSet::new());
        }
    }

    pub fn set_owner_repository(&mut self, owner: &str, id: u64, enabled: bool) {
        self.set_repository(id, enabled);
        if let Some(selected) = self.owner_selections.get_mut(&owner.to_ascii_lowercase()) {
            if enabled {
                selected.insert(id);
            } else {
                selected.remove(&id);
            }
        }
    }

    pub fn kind_enabled(&self, kind: &str) -> bool {
        !self.hidden_types.contains(kind)
    }
    pub fn actor_enabled(&self, id: u64) -> bool {
        !self.hidden_actors.contains(&id)
    }

    pub fn set_repository(&mut self, id: u64, enabled: bool) {
        set_enabled(&mut self.hidden_repositories, id, enabled);
    }
    pub fn set_kind(&mut self, kind: String, enabled: bool) {
        set_enabled(&mut self.hidden_types, kind, enabled);
    }
    pub fn set_actor(&mut self, id: u64, enabled: bool) {
        set_enabled(&mut self.hidden_actors, id, enabled);
    }

    /// Local checkbox state; global type and repository exclusions still apply.
    pub fn repository_kind_selected(&self, id: u64, kind: &str) -> bool {
        self.repository_types.get(&id).is_none_or(|selection| {
            selection.default_enabled != selection.exceptions.contains(kind)
        })
    }

    pub fn set_repository_kind(&mut self, id: u64, kind: String, enabled: bool) {
        let selection = self.repository_types.entry(id).or_default();
        if enabled == selection.default_enabled {
            selection.exceptions.remove(&kind);
        } else {
            selection.exceptions.insert(kind);
        }
        if selection.default_enabled && selection.exceptions.is_empty() {
            self.repository_types.remove(&id);
        }
    }

    pub fn set_all_repository_kinds(&mut self, id: u64, enabled: bool) {
        if enabled {
            self.repository_types.remove(&id);
        } else {
            self.repository_types.insert(
                id,
                TypeSelection {
                    default_enabled: false,
                    exceptions: BTreeSet::new(),
                },
            );
        }
    }

    pub fn allows(&self, event: &FeedEvent) -> bool {
        self.allows_in_repository(event, event.repository_name())
    }

    pub fn allows_in_repository(&self, event: &FeedEvent, current_name: &str) -> bool {
        self.repository_allowed(event.repository_id(), current_name)
            && self.kind_enabled(event.kind())
            && self.repository_kind_selected(event.repository_id(), event.kind())
            && self.actor_enabled(event.actor().id)
    }
}

fn set_enabled<T: Ord>(excluded: &mut BTreeSet<T>, key: T, enabled: bool) {
    if enabled {
        excluded.remove(&key);
    } else {
        excluded.insert(key);
    }
}

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{ActivityRecord, FeedEvent, Repository, resources::ResourceKind};

/// Exclusions default to empty, so unseen repos, actors, and types are included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    hidden_repositories: BTreeSet<u64>,
    owner_selections: BTreeMap<String, BTreeSet<u64>>,
    hidden_types: BTreeSet<String>,
    // Explicit on choices must survive legacy-kind fallback after reload.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    kind_overrides: BTreeMap<String, bool>,
    hidden_actors: BTreeSet<u64>,
    repository_types: BTreeMap<u64, TypeSelection>,
    disabled_repositories: BTreeSet<u64>,
    disabled_owners: BTreeSet<String>,
    repository_watch_overrides: BTreeMap<u64, bool>,
    unwatched_owners: BTreeSet<String>,
    // Explicit watch-on must override a legacy owner display whitelist.
    watched_owners: BTreeSet<String>,
    known_repositories: BTreeSet<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct TypeSelection {
    default_enabled: bool,
    exceptions: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    overrides: BTreeMap<String, bool>,
}

impl Default for TypeSelection {
    fn default() -> Self {
        Self {
            default_enabled: true,
            exceptions: BTreeSet::new(),
            overrides: BTreeMap::new(),
        }
    }
}

impl Filters {
    /// Reset visibility without re-enabling participation or changing collection.
    pub fn reset_display(&mut self) {
        let legacy_selected = self
            .owner_selections
            .iter()
            .flat_map(|(owner, ids)| ids.iter().map(move |id| (*id, format!("{owner}/"))))
            .collect::<Vec<_>>();
        for (id, name) in legacy_selected {
            let watched = self.saved_repository_watch(id, &name);
            self.repository_watch_overrides.entry(id).or_insert(watched);
        }
        for owner in self.owner_selections.keys().cloned().collect::<Vec<_>>() {
            let watched = self.owner_watched(&owner);
            self.set_owner_watched(&owner, watched);
        }
        for id in &self.hidden_repositories {
            self.repository_watch_overrides.entry(*id).or_insert(false);
        }
        self.hidden_repositories.clear();
        self.owner_selections.clear();
        self.hidden_types.clear();
        self.kind_overrides.clear();
        self.hidden_actors.clear();
        self.repository_types.clear();
    }

    pub fn repository_enabled(&self, id: u64) -> bool {
        !self.hidden_repositories.contains(&id)
    }
    /// Missing owner rule includes all repos; an explicit rule whitelists its children.
    pub fn repository_allowed(&self, id: u64, full_name: &str) -> bool {
        self.repository_participating(id, full_name)
            && self.legacy_repository_allowed(id, full_name)
    }

    fn legacy_repository_allowed(&self, id: u64, full_name: &str) -> bool {
        self.repository_enabled(id)
            && self
                .owner_selections
                .get(&super::owners::owner_of(full_name).to_ascii_lowercase())
                .is_none_or(|selected| selected.contains(&id))
    }

    /// Participation gates display and collection without changing either preference.
    pub fn repository_participating(&self, id: u64, full_name: &str) -> bool {
        !self.disabled_repositories.contains(&id)
            && self.owner_participating(super::owners::owner_of(full_name))
    }

    pub fn set_repository_participating(&mut self, id: u64, enabled: bool) {
        self.known_repositories.insert(id);
        set_enabled(&mut self.disabled_repositories, id, enabled);
    }

    pub fn owner_participating(&self, owner: &str) -> bool {
        !self.disabled_owners.contains(&owner.to_ascii_lowercase())
    }

    pub fn set_owner_participating(&mut self, owner: &str, enabled: bool) {
        set_enabled(
            &mut self.disabled_owners,
            owner.to_ascii_lowercase(),
            enabled,
        );
    }

    /// Effective collection state. Display, type and actor filters are not gates.
    pub fn repository_watched(&self, id: u64, full_name: &str) -> bool {
        self.repository_participating(id, full_name) && self.saved_repository_watch(id, full_name)
    }

    fn saved_repository_watch(&self, id: u64, full_name: &str) -> bool {
        self.repository_watch_overrides
            .get(&id)
            .copied()
            .unwrap_or_else(|| {
                let owner = super::owners::owner_of(full_name).to_ascii_lowercase();
                (!self.unwatched_owners.contains(&owner) || self.watched_owners.contains(&owner))
                    && self.repository_enabled(id)
                    && (self.watched_owners.contains(&owner)
                        || self.legacy_repository_allowed(id, full_name))
            })
    }

    /// Save the preference even while a repository or its owner is disabled.
    pub fn set_repository_watched(&mut self, id: u64, watched: bool) {
        self.repository_watch_overrides.insert(id, watched);
    }

    /// Baseline for discovery, not an aggregate or a gate on existing children.
    pub fn owner_watched(&self, owner: &str) -> bool {
        let key = owner.to_ascii_lowercase();
        self.watched_owners.contains(&key)
            || (!self.unwatched_owners.contains(&key) && !self.owner_selections.contains_key(&key))
    }

    pub fn set_owner_watched(&mut self, owner: &str, watched: bool) {
        let key = owner.to_ascii_lowercase();
        set_enabled(&mut self.unwatched_owners, key.clone(), watched);
        if watched {
            self.watched_owners.insert(key);
        } else {
            self.watched_owners.remove(&key);
        }
    }

    /// Freeze migration/discovery defaults by stable ID. Repeated catalogs are a no-op.
    pub fn reconcile_repositories(&mut self, repositories: &[Repository]) -> bool {
        let mut changed = false;
        for repository in repositories {
            let id = repository.id;
            if !self.repository_watch_overrides.contains_key(&id) {
                let watched = self.saved_repository_watch(id, &repository.full_name);
                self.repository_watch_overrides.insert(id, watched);
                changed = true;
            }
            if self.known_repositories.insert(id) {
                changed = true;
                if !self.owner_participating(repository.owner()) {
                    self.disabled_repositories.insert(id);
                }
            }
        }
        changed
    }

    pub fn set_owner(&mut self, owner: &str, enabled: bool) {
        let key = owner.to_ascii_lowercase();
        // Display changes do not change the discovery watch baseline.
        let watched = self.owner_watched(owner);
        self.set_owner_watched(owner, watched);
        if enabled {
            self.owner_selections.remove(&key);
        } else {
            self.owner_selections.insert(key, BTreeSet::new());
        }
    }

    pub fn set_owner_repository(&mut self, owner: &str, id: u64, enabled: bool) {
        // Capture legacy eligibility before changing either display rule.
        let full_name = format!("{owner}/");
        let watched = self.saved_repository_watch(id, &full_name);
        self.repository_watch_overrides.entry(id).or_insert(watched);
        if enabled && self.repository_participating(id, &full_name) {
            self.set_repository_watched(id, true);
        }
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
        self.kind_overrides.get(kind).copied().unwrap_or_else(|| {
            !self.hidden_types.contains(kind)
                && legacy_kind(kind).is_none_or(|legacy| !self.hidden_types.contains(legacy))
        })
    }
    pub fn actor_enabled(&self, id: u64) -> bool {
        !self.hidden_actors.contains(&id)
    }

    pub fn set_repository(&mut self, id: u64, enabled: bool) {
        // Registered repositories already have an owner-aware saved preference.
        // For an unregistered ID only its legacy local display state is known.
        let watched = self.repository_enabled(id);
        self.repository_watch_overrides.entry(id).or_insert(watched);
        set_enabled(&mut self.hidden_repositories, id, enabled);
    }
    pub fn set_kind(&mut self, kind: String, enabled: bool) {
        self.kind_overrides.insert(kind.clone(), enabled);
        set_enabled(&mut self.hidden_types, kind, enabled);
    }
    pub fn set_actor(&mut self, id: u64, enabled: bool) {
        set_enabled(&mut self.hidden_actors, id, enabled);
    }

    /// Local checkbox state; global type and repository exclusions still apply.
    pub fn repository_kind_selected(&self, id: u64, kind: &str) -> bool {
        self.repository_types.get(&id).is_none_or(|selection| {
            selection.overrides.get(kind).copied().unwrap_or_else(|| {
                let key = if selection.exceptions.contains(kind) {
                    kind
                } else {
                    legacy_kind(kind).unwrap_or(kind)
                };
                selection.default_enabled != selection.exceptions.contains(key)
            })
        })
    }

    pub fn set_repository_kind(&mut self, id: u64, kind: String, enabled: bool) {
        let selection = self.repository_types.entry(id).or_default();
        selection.overrides.insert(kind.clone(), enabled);
        if enabled == selection.default_enabled {
            selection.exceptions.remove(&kind);
        } else {
            selection.exceptions.insert(kind);
        }
        if selection.default_enabled
            && selection.exceptions.is_empty()
            && selection.overrides.is_empty()
        {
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
                    overrides: BTreeMap::new(),
                },
            );
        }
    }

    pub fn allows_activity(&self, activity: &ActivityRecord) -> bool {
        self.allows_activity_in_repository(activity, activity.repository_name())
    }

    pub fn allows_activity_in_repository(
        &self,
        activity: &ActivityRecord,
        current_name: &str,
    ) -> bool {
        self.repository_allowed(activity.repository_id(), current_name)
            && self.kind_enabled(activity.kind())
            && self.repository_kind_selected(activity.repository_id(), activity.kind())
            && activity
                .actor()
                .is_none_or(|actor| self.actor_enabled(actor.id))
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

fn legacy_kind(kind: &str) -> Option<&'static str> {
    ResourceKind::ALL
        .into_iter()
        .find(|resource| resource.observation_kind() == kind)
        .and_then(ResourceKind::legacy_filter_kind)
}

fn set_enabled<T: Ord>(excluded: &mut BTreeSet<T>, key: T, enabled: bool) {
    if enabled {
        excluded.remove(&key);
    } else {
        excluded.insert(key);
    }
}

//! Session-only repository discovery notices; no collection or persistence policy.
//!
//! Call `observe` ONLY for a complete, successfully accepted catalog, AFTER
//! `Filters::reconcile_repositories`. Do not pass partial/failed catalogs or a
//! temporary empty feed during refresh. The first complete catalog (even empty)
//! is silent. Later catalogs accumulate known stable IDs, including disabled
//! repositories, so disappearance or disable/re-enable never rediscovers an ID.
//! Reset on source/account changes, not on ordinary refresh or preference changes.

use std::collections::{BTreeSet, VecDeque};

use gh_ticker::sources::github::{Filters, Repository};

#[derive(Debug, Default)]
pub(super) struct DiscoveryNotices {
    known: Option<BTreeSet<u64>>,
    pending: VecDeque<u64>,
}

impl DiscoveryNotices {
    /// Observe an authoritative complete catalog without changing preferences.
    /// Watched repositories still get notices; watching is never approval-gated.
    pub(super) fn observe(&mut self, repositories: &[Repository], filters: &Filters) {
        let Some(known) = self.known.as_mut() else {
            self.known = Some(repositories.iter().map(|repo| repo.id).collect());
            return;
        };
        for repo in repositories {
            // Record suppressed IDs too: enabling them later is not discovery.
            if known.insert(repo.id) && eligible(repo, filters) {
                self.pending.push_back(repo.id);
            }
        }
        // Removed or newly disabled repositories must not leave stale notices.
        self.pending.retain(|id| {
            repositories
                .iter()
                .any(|repo| repo.id == *id && eligible(repo, filters))
        });
    }

    /// Resolve current names and participation at render time, not cached state.
    /// No catalog/filter mutation is needed to hide a newly disabled parent.
    pub(super) fn iter<'a>(
        &'a self,
        repositories: &'a [Repository],
        filters: &'a Filters,
    ) -> impl Iterator<Item = &'a Repository> + 'a {
        self.pending.iter().filter_map(move |id| {
            repositories
                .iter()
                .find(|repo| repo.id == *id && eligible(repo, filters))
        })
    }

    pub(super) fn first<'a>(
        &'a self,
        repositories: &'a [Repository],
        filters: &'a Filters,
    ) -> Option<&'a Repository> {
        self.iter(repositories, filters).next()
    }

    /// Dismissal only changes this queue. The known ID remains session-suppressed.
    pub(super) fn dismiss(&mut self, id: u64) {
        self.pending.retain(|pending| *pending != id);
    }

    /// A new source/account starts a new silent baseline and dismissal session.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Display/actor/type filters do not gate discovery; participation does.
pub(super) fn eligible(repository: &Repository, filters: &Filters) -> bool {
    filters.repository_participating(repository.id, &repository.full_name)
}

/// Optional plus action only. Recheck against the current repository and filters
/// on activation before setting watch-on; never enable a disabled repository/owner.
pub(super) fn can_watch(repository: &Repository, filters: &Filters) -> bool {
    eligible(repository, filters)
        && !filters.repository_watched(repository.id, &repository.full_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(id: u64, name: &str) -> Repository {
        Repository {
            id,
            full_name: name.into(),
        }
    }

    fn complete(notices: &mut DiscoveryNotices, repos: &[Repository], filters: &mut Filters) {
        filters.reconcile_repositories(repos);
        notices.observe(repos, filters);
    }

    fn ids(notices: &DiscoveryNotices, repos: &[Repository], filters: &Filters) -> Vec<u64> {
        notices.iter(repos, filters).map(|repo| repo.id).collect()
    }

    #[test]
    fn first_complete_catalog_is_silent_including_disabled_repositories() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        filters.set_owner_participating("org", false);
        let repos = [repo(1, "org/old")];
        complete(&mut notices, &repos, &mut filters);
        assert!(notices.first(&repos, &filters).is_none());
        filters.set_owner_participating("org", true);
        filters.set_repository_participating(1, true);
        complete(&mut notices, &repos, &mut filters);
        assert!(ids(&notices, &repos, &filters).is_empty());
    }

    #[test]
    fn empty_complete_baseline_allows_later_discovery() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new")];
        complete(&mut notices, &repos, &mut filters);
        assert_eq!(ids(&notices, &repos, &filters), [2]);
    }

    #[test]
    fn repeated_ids_and_dismissal_are_session_only_and_read_only() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new"), repo(2, "org/new"), repo(3, "org/next")];
        filters.reconcile_repositories(&repos);
        let before = filters.clone();
        notices.observe(&repos, &filters);
        notices.observe(&repos, &filters);
        assert_eq!(ids(&notices, &repos, &filters), [2, 3]);
        notices.dismiss(2);
        notices.dismiss(999);
        notices.observe(&repos, &filters);
        assert_eq!(notices.first(&repos, &filters).unwrap().id, 3);
        assert_eq!(ids(&notices, &repos, &filters), [3]);
        assert_eq!(filters, before);
    }

    #[test]
    fn newly_discovered_watched_children_notify_without_approval() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        filters.set_owner_watched("org", true);
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new")];
        complete(&mut notices, &repos, &mut filters);
        assert!(filters.repository_watched(2, "org/new"));
        assert_eq!(ids(&notices, &repos, &filters), [2]);
        assert!(!can_watch(&repos[0], &filters));
    }

    #[test]
    fn unwatched_children_offer_watch_but_disabled_parents_never_do() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        filters.set_owner_watched("org", false);
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new")];
        complete(&mut notices, &repos, &mut filters);
        assert!(can_watch(&repos[0], &filters));
        filters.set_owner_participating("ORG", false);
        assert!(!can_watch(&repos[0], &filters));
        assert!(notices.first(&repos, &filters).is_none());
        filters.set_owner_participating("org", true);
        filters.set_repository_watched(2, true);
        assert!(!can_watch(&repos[0], &filters));
        assert_eq!(ids(&notices, &repos, &filters), [2]);
    }

    #[test]
    fn disabled_discoveries_are_known_even_after_reenable() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        filters.set_owner_participating("org", false);
        filters.set_repository_participating(3, false);
        let repos = [repo(2, "org/new"), repo(3, "other/new")];
        complete(&mut notices, &repos, &mut filters);
        assert!(!filters.repository_watched(2, "org/new"));
        assert!(ids(&notices, &repos, &filters).is_empty());
        filters.set_owner_participating("org", true);
        for repository in &repos {
            filters.set_repository_participating(repository.id, true);
        }
        complete(&mut notices, &repos, &mut filters);
        assert!(ids(&notices, &repos, &filters).is_empty());
    }

    #[test]
    fn disappearance_rename_and_return_do_not_rediscover_stable_ids() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        complete(&mut notices, &[repo(2, "org/new")], &mut filters);
        let renamed = [repo(2, "other/renamed")];
        complete(&mut notices, &renamed, &mut filters);
        assert_eq!(
            notices.first(&renamed, &filters).unwrap().full_name,
            "other/renamed"
        );
        complete(&mut notices, &[], &mut filters);
        complete(&mut notices, &renamed, &mut filters);
        assert!(ids(&notices, &renamed, &filters).is_empty());
    }

    #[test]
    fn source_reset_clears_queue_known_ids_and_dismissals() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new"), repo(3, "org/next")];
        complete(&mut notices, &repos, &mut filters);
        notices.dismiss(2);
        notices.reset();
        assert!(notices.known.is_none());
        assert!(notices.pending.is_empty());
        complete(&mut notices, &[], &mut filters);
        complete(&mut notices, &repos, &mut filters);
        assert_eq!(ids(&notices, &repos, &filters), [2, 3]);
    }

    #[test]
    fn display_filters_do_not_suppress_notices_or_watch_actions() {
        let mut notices = DiscoveryNotices::default();
        let mut filters = Filters::default();
        complete(&mut notices, &[], &mut filters);
        let repos = [repo(2, "org/new")];
        filters.set_repository(2, false);
        filters.set_repository_watched(2, false);
        filters.set_kind("PushEvent".into(), false);
        filters.set_actor(1, false);
        complete(&mut notices, &repos, &mut filters);
        assert_eq!(ids(&notices, &repos, &filters), [2]);
        assert!(can_watch(&repos[0], &filters));
    }
}

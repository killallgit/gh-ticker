use std::collections::BTreeMap;

use super::Repository;

pub(crate) fn owner_of(full_name: &str) -> &str {
    full_name
        .split_once('/')
        .map_or(full_name, |(owner, _)| owner)
}

#[derive(Debug)]
pub struct OwnerGroup<'a> {
    pub key: String,
    pub owner: String,
    pub repositories: Vec<&'a Repository>,
    pub matching: Vec<&'a Repository>,
}

/// Search narrows visible children, not the owner checkbox's full scope.
pub fn group_repositories<'a>(repositories: &'a [Repository], query: &str) -> Vec<OwnerGroup<'a>> {
    let query = query.trim().to_lowercase();
    let mut owners: BTreeMap<String, OwnerGroup<'a>> = BTreeMap::new();
    for repo in repositories {
        let owner = repo.owner();
        let key = owner.to_ascii_lowercase();
        owners
            .entry(key.clone())
            .or_insert_with(|| OwnerGroup {
                key,
                owner: owner.to_owned(),
                repositories: Vec::new(),
                matching: Vec::new(),
            })
            .repositories
            .push(repo);
    }
    owners
        .into_values()
        .filter_map(|mut group| {
            group
                .repositories
                .sort_by_key(|repo| repo.full_name.to_lowercase());
            group.matching = group
                .repositories
                .iter()
                .copied()
                .filter(|repo| repo.full_name.to_lowercase().contains(&query))
                .collect();
            (!group.matching.is_empty()).then_some(group)
        })
        .collect()
}

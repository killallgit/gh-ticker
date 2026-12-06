use std::{collections::BTreeSet, fs, io, path::PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

pub use crate::sound::{SoundMode, SoundPreferences, SoundTarget};
use crate::sources::github::{
    Filters,
    drilldown::{Drilldown, Grouping},
    live::PollInterval,
};
use crate::window_layout::WindowPreferences;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub position: Option<[f32; 2]>,
    pub collapsed: bool,
    pub github: Filters,
    pub live_github: bool,
    pub activity_enabled: bool,
    pub sounds: SoundPreferences,
    pub poll_interval: PollInterval,
    pub view: ViewPreferences,
    pub expanded_repositories: BTreeSet<u64>,
    pub expanded_owners: BTreeSet<String>,
    #[serde(alias = "settings")]
    pub subscriptions: SubscriptionPreferences,
    pub window: WindowPreferences,
    pub settings_window: WindowPreferences,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPreferences {
    pub query: String,
    pub grouping: Grouping,
    pub drill: Drilldown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum SubscriptionTab {
    #[default]
    #[serde(alias = "App")]
    Repositories,
    Types,
    People,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubscriptionPreferences {
    pub tab: SubscriptionTab,
    repository_query: String,
    type_query: String,
    people_query: String,
}

impl SubscriptionPreferences {
    pub fn query(&self, tab: SubscriptionTab) -> &str {
        match tab {
            SubscriptionTab::Repositories => &self.repository_query,
            SubscriptionTab::Types => &self.type_query,
            SubscriptionTab::People => &self.people_query,
        }
    }
    pub fn set_query(&mut self, tab: SubscriptionTab, query: String) {
        match tab {
            SubscriptionTab::Repositories => self.repository_query = query,
            SubscriptionTab::Types => self.type_query = query,
            SubscriptionTab::People => self.people_query = query,
        }
    }
}

impl Preferences {
    /// Navigation starts fresh; subscriptions and layout remain intact.
    pub fn reset_main_view(&mut self) {
        self.collapsed = false;
        self.view = ViewPreferences::default();
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            position: None,
            collapsed: false,
            github: Filters::default(),
            live_github: true,
            activity_enabled: true,
            sounds: SoundPreferences::default(),
            poll_interval: PollInterval::default(),
            view: ViewPreferences::default(),
            expanded_repositories: BTreeSet::new(),
            expanded_owners: BTreeSet::new(),
            subscriptions: SubscriptionPreferences::default(),
            window: WindowPreferences::default(),
            settings_window: WindowPreferences::default(),
        }
    }
}

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn for_app() -> io::Result<Self> {
        let dirs = ProjectDirs::from("dev", "killallgit", "gh-ticker")
            .ok_or_else(|| io::Error::other("Could not locate the user configuration directory"))?;
        Ok(Self {
            path: dirs.config_dir().join("preferences.json"),
        })
    }

    pub fn for_mock() -> io::Result<Self> {
        let mut store = Self::for_app()?;
        store.path.set_file_name("mock-preferences.json");
        Ok(store)
    }

    pub fn load(&self) -> io::Result<Preferences> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Preferences::default()),
            Err(error) => Err(error),
        }
    }

    /// A failed read must not turn a recoverable file into writable defaults.
    pub fn restore(self) -> (Option<Self>, Preferences, Option<String>) {
        match self.load() {
            Ok(preferences) => (Some(self), preferences, None),
            Err(error) => {
                let filename = self
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("the settings file");
                (
                    None,
                    Preferences::default(),
                    Some(format!(
                        "Could not load settings: {error}. Saving is disabled to preserve the file. Repair or move {filename}, then restart."
                    )),
                )
            }
        }
    }

    pub fn save(&self, preferences: &Preferences) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Replace only after the full document is written, preserving the last good file on failure.
        let temporary = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(preferences)?)?;
        fs::rename(temporary, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn store() -> Store {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Store {
            path: std::env::temp_dir().join(format!(
                "gh-ticker-test-{}-{}.json",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )),
        }
    }

    #[test]
    fn mock_and_normal_profiles_have_distinct_files() {
        let live = Store::for_app().unwrap();
        let mocks = Store::for_mock().unwrap();
        assert_ne!(live.path, mocks.path);
        assert_eq!(mocks.path.file_name().unwrap(), "mock-preferences.json");
    }

    #[test]
    fn missing_file_uses_expanded_default() {
        assert_eq!(store().load().unwrap(), Preferences::default());
    }

    #[test]
    fn position_and_collapse_survive_a_restart() {
        let store = store();
        let preferences = Preferences {
            position: Some([-320.0, 84.5]),
            collapsed: true,
            ..Default::default()
        };
        store.save(&preferences).unwrap();
        assert_eq!(store.load().unwrap(), preferences);
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn saving_replaces_existing_preferences() {
        let store = store();
        store.save(&Preferences::default()).unwrap();
        let updated = Preferences {
            collapsed: true,
            position: Some([12.0, 34.0]),
            ..Default::default()
        };
        store.save(&updated).unwrap();
        assert_eq!(store.load().unwrap(), updated);
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn failed_write_preserves_last_good_preferences() {
        let store = store();
        store.save(&Preferences::default()).unwrap();
        let temporary = store
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir(&temporary).unwrap();
        assert!(
            store
                .save(&Preferences {
                    collapsed: true,
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(store.load().unwrap(), Preferences::default());
        fs::remove_dir(temporary).unwrap();
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn legacy_subscription_migration_round_trips_without_deleting_settings_or_history() {
        use crate::{event_archive::EventArchive, sources::github::Repository};

        let store = store();
        let history_path = store.path.with_extension("sqlite3");
        let raw = serde_json::json!({
            "id": "legacy-history", "type": "PushEvent",
            "actor": {"id": 101, "login": "octocat"},
            "repo": {"id": 201, "name": "sample-org/hidden"},
            "created_at": "2026-01-01T00:00:00Z", "payload": {}
        });
        {
            let mut archive = EventArchive::open(&history_path).unwrap();
            archive
                .append("github", "live", std::slice::from_ref(&raw))
                .unwrap();
            assert_eq!(archive.github_page(None, 10).unwrap().events.len(), 1);
        }
        let history_before = fs::read(&history_path).unwrap();
        let legacy = serde_json::json!({
            "position": [-320.0, 84.5], "collapsed": true,
            "live_github": false, "activity_enabled": false,
            "expanded_repositories": [201], "expanded_owners": ["sample-org"],
            "subscriptions": {
                "tab": "Types", "type_query": "Push",
                "repository_query": "", "people_query": ""
            },
            "window": {"width": 560.0, "height": 360.0},
            "github": {
                "hidden_repositories": [201],
                "owner_selections": {"sample-org": [202]},
                "hidden_types": ["PushEvent"], "hidden_actors": [101],
                "repository_types": {
                    "202": {"default_enabled": false, "exceptions": ["IssuesEvent"]}
                }
            }
        });
        fs::write(&store.path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
        let repositories = [
            Repository {
                id: 201,
                full_name: "sample-org/hidden".into(),
            },
            Repository {
                id: 202,
                full_name: "sample-org/selected".into(),
            },
            Repository {
                id: 203,
                full_name: "sample-org/excluded".into(),
            },
            Repository {
                id: 204,
                full_name: "other/included".into(),
            },
        ];
        let mut migrated = store.load().unwrap();
        for (repository, included) in repositories.iter().zip([false, true, false, true]) {
            assert!(
                migrated
                    .github
                    .repository_participating(repository.id, &repository.full_name)
            );
            assert_eq!(
                migrated
                    .github
                    .repository_allowed(repository.id, &repository.full_name),
                included
            );
            assert_eq!(
                migrated
                    .github
                    .repository_watched(repository.id, &repository.full_name),
                included
            );
        }
        assert!(migrated.github.reconcile_repositories(&repositories));
        assert!(!migrated.github.reconcile_repositories(&repositories));
        store.save(&migrated).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        for (key, value) in legacy.as_object().unwrap() {
            if key != "github" {
                assert_eq!(&saved[key], value, "legacy preference {key}");
            }
        }
        for (key, value) in legacy["github"].as_object().unwrap() {
            assert_eq!(&saved["github"][key], value, "legacy filter {key}");
        }
        assert_eq!(
            saved["github"]["repository_watch_overrides"],
            serde_json::json!({
                "201": false, "202": true, "203": false, "204": true
            })
        );
        let mut restarted = Store {
            path: store.path.clone(),
        }
        .load()
        .unwrap();
        assert_eq!(restarted, migrated);
        for (repository, included) in repositories.iter().zip([false, true, false, true]) {
            assert!(
                restarted
                    .github
                    .repository_participating(repository.id, &repository.full_name)
            );
            assert_eq!(
                restarted
                    .github
                    .repository_allowed(repository.id, &repository.full_name),
                included
            );
            assert_eq!(
                restarted
                    .github
                    .repository_watched(repository.id, &repository.full_name),
                included
            );
        }
        assert!(!restarted.github.owner_watched("SAMPLE-ORG"));
        let discovered = Repository {
            id: 205,
            full_name: "sample-org/future".into(),
        };
        assert!(restarted.github.reconcile_repositories(&[discovered]));
        assert!(
            !restarted
                .github
                .repository_watched(205, "sample-org/future")
        );
        restarted.github.reset_display();
        assert!(
            restarted
                .github
                .repository_allowed(201, "sample-org/hidden")
        );
        assert!(
            !restarted
                .github
                .repository_watched(201, "sample-org/hidden")
        );
        assert!(
            !restarted
                .github
                .repository_watched(203, "sample-org/excluded")
        );
        assert!(
            !restarted
                .github
                .repository_watched(205, "sample-org/future")
        );
        assert!(
            restarted
                .github
                .repository_watched(202, "sample-org/selected")
        );
        store.save(&restarted).unwrap();
        assert_eq!(fs::read(&history_path).unwrap(), history_before);
        {
            let mut archive = EventArchive::open(&history_path).unwrap();
            assert_eq!(
                archive.recent("github", "live", 10).unwrap(),
                vec![raw.clone()]
            );
            let page = archive.github_page(None, 10).unwrap();
            assert_eq!(page.events.len(), 1);
            assert_eq!(page.events[0].raw(), &raw);
        }
        fs::remove_file(history_path).unwrap();
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn subscription_state_disk_restart_preserves_independent_choices_and_discovery_baselines() {
        use crate::sources::github::Repository;

        let store = store();
        let mut preferences = Preferences::default();
        let filters = &mut preferences.github;
        filters.set_repository(201, false);
        filters.set_repository_watched(201, true);
        filters.set_repository_participating(201, false);
        filters.set_repository_watched(202, false);
        filters.set_owner_watched("Quiet-Org", false);
        filters.set_owner_watched("Paused-Org", true);
        filters.set_owner_participating("Paused-Org", false);
        store.save(&preferences).unwrap();

        let mut restarted = Store {
            path: store.path.clone(),
        }
        .load()
        .unwrap();
        assert_eq!(restarted, preferences);
        let filters = &mut restarted.github;
        assert!(!filters.repository_participating(201, "other/hidden"));
        assert!(!filters.repository_watched(201, "other/hidden"));
        assert!(!filters.repository_enabled(201));
        assert!(filters.repository_allowed(202, "other/shown"));
        assert!(!filters.repository_watched(202, "other/shown"));
        assert!(!filters.owner_watched("quiet-org"));
        assert!(filters.owner_watched("paused-org"));
        assert!(!filters.owner_participating("paused-org"));
        let discovered = [
            Repository {
                id: 203,
                full_name: "quiet-org/new".into(),
            },
            Repository {
                id: 204,
                full_name: "paused-org/new".into(),
            },
        ];
        assert!(filters.reconcile_repositories(&discovered));
        assert!(filters.repository_allowed(203, "quiet-org/new"));
        assert!(!filters.repository_watched(203, "quiet-org/new"));
        assert!(!filters.repository_participating(204, "paused-org/new"));
        store.save(&restarted).unwrap();

        let mut restarted = Store {
            path: store.path.clone(),
        }
        .load()
        .unwrap();
        let serialized = serde_json::to_value(&restarted.github).unwrap();
        assert_eq!(
            serialized["disabled_repositories"],
            serde_json::json!([201, 204])
        );
        assert_eq!(serialized["repository_watch_overrides"]["204"], true);
        let filters = &mut restarted.github;
        filters.set_owner_participating("paused-org", true);
        assert!(!filters.repository_participating(204, "paused-org/new"));
        filters.set_repository_participating(204, true);
        assert!(filters.repository_watched(204, "paused-org/new"));
        filters.set_repository_participating(201, true);
        assert!(filters.repository_watched(201, "other/hidden"));
        assert!(!filters.repository_allowed(201, "other/hidden"));
        filters.set_repository_participating(202, false);
        filters.set_repository_participating(202, true);
        assert!(!filters.repository_watched(202, "other/shown"));
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn failed_subscription_state_write_preserves_previous_file_byte_for_byte() {
        let store = store();
        let mut preferences = Preferences::default();
        preferences.github.set_repository(201, false);
        preferences.github.set_repository_watched(201, true);
        preferences.github.set_repository_participating(201, false);
        preferences.github.set_owner_watched("sample-org", false);
        store.save(&preferences).unwrap();
        let before = fs::read(&store.path).unwrap();
        let temporary = store
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir(&temporary).unwrap();
        let mut updated = preferences.clone();
        updated.github.set_repository_watched(201, false);
        updated.github.set_repository_participating(201, true);
        updated.github.set_owner_watched("sample-org", true);
        assert!(store.save(&updated).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
        assert_eq!(store.load().unwrap(), preferences);
        fs::remove_dir(temporary).unwrap();
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn malformed_file_is_reported_not_silently_overwritten() {
        let store = store();
        fs::write(&store.path, "not json").unwrap();
        assert!(store.load().is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), "not json");
        fs::remove_file(store.path).unwrap();
    }

    #[test]
    fn older_preferences_can_omit_new_fields() {
        let preferences: Preferences = serde_json::from_str(r#"{"collapsed":true}"#).unwrap();
        assert!(preferences.collapsed);
        assert_eq!(preferences.position, None);
        assert_eq!(preferences.github, Filters::default());
        assert!(preferences.live_github);
        assert!(preferences.activity_enabled);
        assert_eq!(preferences.poll_interval, PollInterval::default());
        assert_eq!(preferences.sounds, SoundPreferences::default());
        assert_eq!(preferences.sounds.file_for("PushEvent"), None);
    }

    #[test]
    fn failed_restore_disables_saving_and_preserves_the_original_file() {
        let store = store();
        let path = store.path.clone();
        fs::write(&path, "recoverable but invalid json").unwrap();
        let (writable_store, preferences, warning) = store.restore();
        assert!(writable_store.is_none());
        assert_eq!(preferences, Preferences::default());
        assert!(warning.is_some());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "recoverable but invalid json"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_settings_migrate_without_losing_subscriptions_filters_or_geometry() {
        let mut expected = Preferences {
            position: Some([-320.0, 84.5]),
            window: WindowPreferences {
                width: 560.0,
                height: Some(360.0),
            },
            settings_window: WindowPreferences {
                width: 640.0,
                height: None,
            },
            ..Default::default()
        };
        expected.github.set_repository(201, false);
        expected.github.set_kind("PushEvent".into(), false);
        expected.github.set_actor(101, false);
        expected.expanded_repositories.insert(201);
        expected.expanded_owners.insert("sample-org".into());
        expected
            .subscriptions
            .set_query(SubscriptionTab::Repositories, "widget".into());
        expected
            .subscriptions
            .set_query(SubscriptionTab::Types, "Push".into());
        expected
            .subscriptions
            .set_query(SubscriptionTab::People, "octocat".into());

        for (legacy_tab, tab) in [
            ("App", SubscriptionTab::Repositories),
            ("Repositories", SubscriptionTab::Repositories),
            ("Types", SubscriptionTab::Types),
            ("People", SubscriptionTab::People),
        ] {
            expected.subscriptions.tab = tab;
            let mut legacy = serde_json::to_value(&expected).unwrap();
            let mut settings = legacy
                .as_object_mut()
                .unwrap()
                .remove("subscriptions")
                .unwrap();
            settings["tab"] = serde_json::json!(legacy_tab);
            settings["open"] = serde_json::json!(true);
            legacy["settings"] = settings;

            let migrated: Preferences = serde_json::from_value(legacy).unwrap();
            assert_eq!(migrated, expected);
            let serialized = serde_json::to_value(&migrated).unwrap();
            assert!(serialized.get("settings").is_none());
            assert!(serialized["subscriptions"].get("open").is_none());
            assert!(serialized.get("currentpage").is_none());
            assert_eq!(
                serialized["subscriptions"],
                serde_json::to_value(&expected.subscriptions).unwrap()
            );
        }
    }

    #[test]
    fn startup_reset_preserves_saved_settings_subscriptions_and_geometry() {
        let store = store();
        let mut preferences = Preferences {
            collapsed: true,
            position: Some([-320.0, 84.5]),
            live_github: false,
            poll_interval: PollInterval::try_from(120).unwrap(),
            ..Default::default()
        };
        preferences.activity_enabled = false;
        preferences.github.set_all_repository_kinds(201, false);
        preferences
            .github
            .set_repository_kind(201, "PushEvent".into(), true);
        preferences.expanded_repositories.insert(201);
        preferences.expanded_owners.insert("sample-org".into());
        preferences.github.set_owner("sample-org", false);
        preferences
            .github
            .set_owner_repository("sample-org", 201, true);
        preferences.window = WindowPreferences {
            width: 560.0,
            height: Some(360.0),
        };
        preferences.settings_window = WindowPreferences {
            width: 640.0,
            height: None,
        };
        preferences.subscriptions.tab = SubscriptionTab::Types;
        preferences
            .subscriptions
            .set_query(SubscriptionTab::Repositories, "widget".into());
        preferences
            .subscriptions
            .set_query(SubscriptionTab::Types, "Push".into());
        preferences.view.query = "session".into();
        preferences.view.grouping = Grouping::Repositories;
        preferences.view.drill.repository = Some(201);
        preferences.github.set_repository(201, false);
        preferences.github.set_kind("PushEvent".into(), false);
        preferences.github.set_actor(101, false);
        store.save(&preferences).unwrap();
        let mut restored = store.load().unwrap();
        assert_eq!(restored, preferences);
        restored.reset_main_view();
        preferences.collapsed = false;
        preferences.view = ViewPreferences::default();
        assert_eq!(restored, preferences);
        fs::remove_file(store.path).unwrap();
    }
}

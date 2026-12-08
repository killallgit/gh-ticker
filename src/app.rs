use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use gh_ticker::sound::{self, SoundMode, SoundTarget};
use gh_ticker::window_layout::{self, ContentPart, LayoutMeasurements, Surface};
use gh_ticker::{
    event_archive::EventArchive,
    preferences::{Preferences, Store, ViewPreferences},
    sources::github::{
        Entry, EventOrigin, Feed, MockDataset,
        activity::{ActivityRecord, MixedHistoryCursor},
        client::{Error, GithubClient, Response},
        credentials,
        drilldown::{Drilldown, GroupKey, Grouping},
        graphql,
        live::{Clock, Completion, LiveState, PollInterval, Request},
        resources::{ResourceReceipt, ResourceSnapshot},
    },
};
use iced::{Point, Size, Subscription, Task, Theme, window};
use std::path::PathBuf;

use crate::tray::{Action, Tray};

#[path = "app/arrival.rs"]
mod arrival;
#[path = "app/components.rs"]
mod components;
#[path = "app/debug.rs"]
mod debug;
#[path = "app/discovery_notice.rs"]
mod discovery_notice;
#[cfg(debug_assertions)]
#[path = "app/gallery.rs"]
mod gallery;
#[path = "app/inline_notice.rs"]
mod inline_notice;

#[cfg(debug_assertions)]
pub fn run_gallery() -> iced::Result {
    gallery::run()
}
#[path = "app/event_icon.rs"]
mod event_icon;
#[path = "app/settings_search.rs"]
mod settings_search;
#[path = "app/stable_column.rs"]
mod stable_column;
#[path = "app/subscription_control.rs"]
mod subscription_control;
#[path = "app/view.rs"]
mod view;

pub use gh_ticker::window_layout::BAR_HEIGHT;
use gh_ticker::window_layout::COLLAPSED_HEIGHT;

#[derive(Clone, Copy)]
struct ResizeDrag {
    origin: Point,
    size: Size,
}

const HISTORY_PAGE_SIZE: usize = 100;
const FEED_SCROLL_ID: &str = "activity-feed";

struct History {
    feed: Feed,
    before: Option<MixedHistoryCursor>,
    next: Option<MixedHistoryCursor>,
    previous: Vec<Option<MixedHistoryCursor>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Activity,
    Subscriptions,
    Settings,
}

struct PendingResource {
    snapshot: ResourceSnapshot,
    epoch: u64,
    canceled: bool,
}

struct PendingGraphqlMember {
    received_at: Clock,
    epoch: u64,
    request: Request,
    result: Result<Vec<gh_ticker::sources::github::ResourceRecord>, graphql::MemberError>,
}

struct PendingReply {
    received_at: Clock,
    epoch: u64,
    request: Request,
    result: Result<Response, Error>,
}

pub struct App {
    data: Feed,
    query: String,
    show_all_events: bool,
    grouping: Grouping,
    drill: Drilldown,
    preferences: Preferences,
    store: Option<Store>,
    window: Option<window::Id>,
    debug_window: Option<window::Id>,
    debug_log: VecDeque<String>,
    request_counts: debug::RequestCounts,
    refresh_due: Option<Instant>,
    sound_warning: Option<String>,
    sound_picking: bool,
    sound_playing: bool,
    sound_queue: VecDeque<PathBuf>,
    sound_epoch: u64,
    sound_task: Option<iced::task::Handle>,
    #[cfg(test)]
    fake_audio: bool,
    page: Page,
    subscription_tab: SubscriptionTab,
    subscription_query: String,
    settings_query: String,
    settings_match_count: Option<usize>,
    show_disabled: bool,
    filter_actions_open: bool,
    filter_watch_positions: std::collections::BTreeMap<String, bool>,
    arrivals: std::collections::BTreeMap<String, Instant>,
    collapsed_notice: Option<(String, Instant)>,
    tray: Option<Tray>,
    #[cfg(test)]
    tray_action: Option<Action>,
    warning: Option<String>,
    save_warning: Option<String>,
    save_due: Option<Instant>,
    github: LiveState,
    github_client: Arc<OnceLock<GithubClient>>,
    catalog_ready: bool,
    discovery_notices: discovery_notice::DiscoveryNotices,
    github_epoch: u64,
    github_task: Option<iced::task::Handle>,
    event_archive: Option<Arc<Mutex<EventArchive>>>,
    archive_warning: Option<String>,
    history: Option<History>,
    history_warning: Option<String>,
    archive_required: bool,
    unarchived: VecDeque<(String, Vec<serde_json::Value>)>,
    archive_retry_due: Option<Instant>,
    resource_receipts: VecDeque<ResourceReceipt>,
    graphql_receipts: VecDeque<graphql::Receipt>,
    pending_graphql: VecDeque<PendingGraphqlMember>,
    pending_replies: VecDeque<PendingReply>,
    pending_resources: VecDeque<PendingResource>,
    supplementary_events: bool,
    layout: LayoutMeasurements,
    actual_size: Size,
    requested_sizes: Vec<(Size, Instant)>,
    fit_due: Option<Instant>,
    monitor_size: Option<Size>,
    monitor_due: Option<Instant>,
    grip_pointer: Option<Point>,
    resize_drag: Option<ResizeDrag>,
}

pub use gh_ticker::preferences::SubscriptionTab;

/// The bool selects the visible scope label, not a separate selection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    Show(bool),
    Hide(bool),
    Unwatch(bool),
    Enable(bool),
    Disable(bool),
    ShowDisabled(bool),
}

impl std::fmt::Display for FilterAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (verb, matches) = match *self {
            Self::Show(matches) => ("Show", matches),
            Self::Hide(matches) => ("Hide", matches),
            Self::Unwatch(matches) => ("Unwatch", matches),
            Self::Enable(matches) => ("Enable", matches),
            Self::Disable(matches) => ("Disable", matches),
            Self::ShowDisabled(show) => {
                return f.write_str(if show {
                    "Show disabled"
                } else {
                    "Hide disabled"
                });
            }
        };
        write!(f, "{verb} {}", if matches { "matches" } else { "all" })
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Filter(String),
    ToggleOlderEvents,
    SettingsQuery(String),
    SettingsSearchMeasured(settings_search::Measurement),
    // Retained archive navigation protocol for the iceboxed history UX and harness.
    #[allow(dead_code)]
    OlderEvents,
    #[allow(dead_code)]
    NewerEvents,
    Measured(Surface, ContentPart, Size),
    Monitor(Option<Size>),
    #[cfg(test)]
    FitContent,
    GripPointer(Point),
    ResizeBegin,
    ResizePointer(Point),
    ResizeEnd,
    #[cfg(test)]
    GroupBy(Grouping),
    DrillInto(GroupKey),
    ClearDrill(Grouping),
    ResetDrill,
    ResetView,
    ActivityEnabled(bool),
    LiveGithub(bool),
    PollInterval(PollInterval),
    RefreshGithub,
    GraphqlReply {
        epoch: u64,
        dispatch: graphql::Dispatch,
        result: Result<Response, Error>,
    },
    GithubReply {
        epoch: u64,
        request: Request,
        result: Result<Response, Error>,
    },
    ToggleCollapsed,
    Settings,
    Subscriptions,
    Debug,
    CloseDebug,
    ClearDebug,
    SoundEnabled(bool),
    SoundMode(SoundMode),
    SoundPath(SoundTarget, String),
    PickSound(SoundTarget),
    SoundPicked(SoundTarget, Result<Option<PathBuf>, String>),
    PreviewSound(SoundTarget),
    SoundFinished(u64, Result<(), String>),
    OpenTab(SubscriptionTab),
    SubscriptionQuery(String),
    AnimationFrame,
    Repository(u64, bool),
    Owner(String, bool),
    RepositoryWatch(u64, bool),
    DismissDiscovery(u64),
    WatchDiscovery(u64),
    OwnerWatch(String, bool),
    // Targeted messages are retained for the development gallery and regression tests;
    // production participation changes go through the catalog-scoped Actions menu.
    #[allow(dead_code)]
    RepositoryParticipation(u64, bool),
    #[allow(dead_code)]
    OwnerParticipation(String, bool),
    ShowDisabled(bool),
    ExpandOwner(String),
    ExpandRepository(u64),
    RepositoryKind(u64, String, bool),
    RepositoryKinds(u64, bool),
    EventType(String, bool),
    Actor(u64, bool),
    BulkSelection(bool),
    FilterAction(FilterAction),
    ToggleFilterActions,
    ResetFilters,
    Back,
    Drag,
    ResetPosition,
    Quit,
    Window(window::Id, window::Event),
    Tick,
}

impl App {
    pub fn new(
        mut preferences: Preferences,
        store: Option<Store>,
        warning: Option<String>,
    ) -> Self {
        preferences.reset_main_view();
        let (data, warning) = if preferences.live_github {
            (Feed::default(), warning)
        } else {
            match MockDataset::load() {
                Ok(data) => (data, warning),
                Err(error) => (
                    Feed::default(),
                    Some(format!("Could not load bundled samples: {error}")),
                ),
            }
        };
        preferences
            .github
            .reconcile_repositories(&data.repositories);
        Self {
            data,
            show_disabled: false,
            query: preferences.view.query.clone(),
            grouping: preferences.view.grouping,
            drill: preferences.view.drill.clone(),
            store,
            window: None,
            debug_window: None,
            debug_log: VecDeque::new(),
            request_counts: debug::RequestCounts::default(),
            refresh_due: None,
            sound_warning: None,
            sound_picking: false,
            sound_playing: false,
            sound_queue: VecDeque::new(),
            sound_epoch: 0,
            sound_task: None,
            #[cfg(test)]
            fake_audio: false,
            page: Page::Activity,
            subscription_tab: preferences.subscriptions.tab,
            subscription_query: preferences
                .subscriptions
                .query(preferences.subscriptions.tab)
                .to_owned(),
            show_all_events: false,
            settings_query: String::new(),
            settings_match_count: None,
            filter_actions_open: false,
            filter_watch_positions: Default::default(),
            arrivals: Default::default(),
            collapsed_notice: None,
            tray: None,
            #[cfg(test)]
            tray_action: None,
            warning,
            save_warning: None,
            save_due: None,
            github: LiveState::for_app(Clock::now()),
            catalog_ready: false,
            discovery_notices: Default::default(),
            github_epoch: 0,
            github_client: Arc::new(OnceLock::new()),
            github_task: None,
            event_archive: None,
            archive_warning: None,
            history: None,
            history_warning: None,
            archive_required: false,
            unarchived: VecDeque::new(),
            archive_retry_due: None,
            resource_receipts: VecDeque::new(),
            graphql_receipts: VecDeque::new(),
            pending_graphql: VecDeque::new(),
            pending_replies: VecDeque::new(),
            pending_resources: VecDeque::new(),
            supplementary_events: true,
            layout: LayoutMeasurements::default(),
            actual_size: Self::initial_size(&preferences),
            requested_sizes: Vec::new(),
            fit_due: None,
            monitor_size: None,
            monitor_due: None,
            grip_pointer: None,
            resize_drag: None,
            preferences,
        }
    }

    pub fn boot(
        preferences: Preferences,
        store: Option<Store>,
        warning: Option<String>,
        event_archive: Option<Arc<Mutex<EventArchive>>>,
    ) -> (Self, Task<Message>) {
        Self::boot_with_github_client(preferences, store, warning, event_archive, None)
    }

    /// Inject before the first task is created, so fixtures cannot fall through
    /// to environment credentials or the OS store, including after cancellation.
    pub fn boot_with_github_client(
        preferences: Preferences,
        store: Option<Store>,
        warning: Option<String>,
        event_archive: Option<Arc<Mutex<EventArchive>>>,
        client: Option<GithubClient>,
    ) -> (Self, Task<Message>) {
        let mut app = Self::new(preferences, store, warning);
        if let Some(client) = client {
            app.github_client.set(client).expect("fresh client cache");
        }
        app.event_archive = event_archive;
        app.archive_required = true;
        app.restore_events();
        app.archive_mocks();
        let task = app.poll_github();
        (app, task)
    }

    pub fn open_ticker(&mut self, settings: window::Settings) -> Task<Message> {
        // Keep Debug (and any development windows) independent of native tabs.
        #[cfg(target_os = "macos")]
        if let Some(main_thread) = objc2::MainThreadMarker::new() {
            objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, main_thread);
        }
        let (id, task) = window::open(settings);
        self.window = Some(id);
        task.discard()
    }

    pub fn ticker_window_id(&self) -> Option<window::Id> {
        self.window
    }
    // Transitional harness API. Never alias the primary window as Controls.
    #[allow(dead_code)]
    pub fn controls_window_id(&self) -> Option<window::Id> {
        None // Compatibility only: production configuration is inline, never another window.
    }
    pub fn debug_window_id(&self) -> Option<window::Id> {
        self.debug_window
    }

    fn debug_window_settings() -> window::Settings {
        window::Settings {
            size: Size::new(760.0, 460.0),
            min_size: Some(Size::new(520.0, 300.0)),
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            ..Default::default()
        }
    }

    pub fn debug_geometry(&self) -> String {
        let target = self.target_size();
        format!(
            "Ticker actual: {:.0}×{:.0}; target: {:.0}×{:.0}; saved height: {:?}; presented: {}",
            self.actual_size.width,
            self.actual_size.height,
            target.width,
            target.height,
            self.preferences.window.height,
            self.visible_events().len()
        )
    }

    pub fn title(&self, id: window::Id) -> String {
        if self.debug_window == Some(id) {
            "GH Ticker — Debug"
        } else if self.preferences.collapsed {
            let label = self.collapsed_event_label();
            return if label.is_empty() {
                "GH Ticker".into()
            } else {
                format!("GH Ticker — {label}")
            };
        } else {
            "GH Ticker"
        }
        .into()
    }

    /// The active inline page, for development harness routing (not a window ID).
    pub fn controls_page(&self) -> Option<&'static str> {
        match self.page {
            Page::Activity => None,
            Page::Subscriptions => Some("Filters"),
            Page::Settings => Some("Settings"),
        }
    }

    fn refresh_settings_search(&mut self) -> Task<Message> {
        if self.page == Page::Settings
            && !self.preferences.collapsed
            && !self.settings_query.trim().is_empty()
        {
            self.settings_match_count = None;
            // Re-measure the updated tree without moving keyboard focus.
            settings_search::scroll_first(&self.settings_query)
        } else {
            Task::none()
        }
    }

    // Regroup after editing, never move an expanded parent's repository controls
    // out from under the pointer when its last watched child is switched off.
    fn pin_filter_owner(&mut self, id: u64) {
        if self.page != Page::Subscriptions {
            return;
        }
        let Some(repo) = self.data.repositories.iter().find(|repo| repo.id == id) else {
            return;
        };
        let owner = repo.owner().to_ascii_lowercase();
        if !self.preferences.expanded_owners.contains(&owner) {
            return;
        }
        let watched = self.data.repositories.iter().any(|repo| {
            repo.owner().eq_ignore_ascii_case(&owner)
                && self
                    .preferences
                    .github
                    .repository_watched(repo.id, &repo.full_name)
        });
        self.filter_watch_positions.entry(owner).or_insert(watched);
    }

    fn select_page(&mut self, page: Page) -> Task<Message> {
        self.filter_watch_positions.clear();
        self.filter_actions_open = false;
        self.page = page;
        self.preferences.collapsed = false;
        self.persist();
        let search = if page == Page::Settings {
            settings_search::scroll_first(&self.settings_query)
        } else {
            Task::none()
        };
        Task::batch([self.resize(), self.focus(), search])
    }

    fn log_debug(&mut self, message: String) {
        self.debug_log.push_front(format!(
            "{}  {message}",
            chrono::Local::now().format("%H:%M:%S")
        ));
        self.debug_log.truncate(100);
    }

    fn stop_sounds(&mut self) {
        if let Some(task) = self.sound_task.take() {
            task.abort();
        }
        self.sound_epoch = self.sound_epoch.wrapping_add(1);
        self.sound_playing = false;
        self.sound_queue.clear();
    }

    fn next_sound(&mut self) -> Task<Message> {
        if self.sound_playing {
            return Task::none();
        }
        let Some(path) = self.sound_queue.pop_front() else {
            return Task::none();
        };
        self.sound_playing = true;
        self.sound_epoch = self.sound_epoch.wrapping_add(1);
        let epoch = self.sound_epoch;
        #[cfg(test)]
        let fake_audio = self.fake_audio;
        let (task, handle) = Task::perform(
            async move {
                #[cfg(test)]
                if fake_audio {
                    tokio::task::yield_now().await;
                    return Ok(());
                }
                sound::play(&path).await.map_err(|error| error.to_string())
            },
            move |result| Message::SoundFinished(epoch, result),
        )
        .abortable();
        self.sound_task = Some(handle.abort_on_drop());
        task
    }

    fn assign_sound(&mut self, target: SoundTarget, path: Option<PathBuf>) {
        self.stop_sounds();
        self.sound_warning = None;
        match target {
            SoundTarget::All => self.preferences.sounds.global = path,
            SoundTarget::Kind(kind) => {
                if let Some(path) = path {
                    self.preferences.sounds.per_type.insert(kind, path);
                } else {
                    self.preferences.sounds.per_type.remove(&kind);
                }
            }
        }
        self.save_due = Some(Instant::now() + Duration::from_millis(350));
    }

    fn enqueue_event_sounds(&mut self, ids: &std::collections::BTreeSet<String>) -> Task<Message> {
        let paths: std::collections::BTreeSet<_> = self
            .data
            .visible(&self.preferences.github, "")
            .into_iter()
            .filter(|entry| ids.contains(entry.event.id()))
            .filter_map(|entry| {
                self.preferences
                    .sounds
                    .file_for(entry.event.kind())
                    .map(PathBuf::from)
            })
            .collect();
        for path in paths {
            if self.sound_queue.len() < 8 && !self.sound_queue.contains(&path) {
                self.sound_queue.push_back(path);
            }
        }
        self.next_sound()
    }

    fn archive_events(&mut self, origin: &str, events: &[serde_json::Value]) {
        if self.event_archive.is_none() || events.is_empty() {
            return;
        }
        self.unarchived
            .push_back((origin.to_owned(), events.to_vec()));
        self.flush_archive();
    }

    fn flush_archive(&mut self) {
        if self
            .archive_retry_due
            .is_some_and(|due| Instant::now() < due)
        {
            return;
        }
        let Some(archive) = &self.event_archive else {
            return;
        };
        while let Some(receipt) = self.graphql_receipts.front() {
            let result = archive
                .lock()
                .map_err(|_| std::io::Error::other("event archive lock poisoned"))
                .and_then(|mut archive| archive.append_graphql_receipt(receipt));
            if let Err(error) = result {
                self.archive_warning = Some(format!(
                    "Could not save GraphQL receipt; collection paused, retrying: {error}"
                ));
                self.archive_retry_due = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
            self.graphql_receipts.pop_front();
        }
        while let Some(receipt) = self.resource_receipts.front() {
            let result = archive
                .lock()
                .map_err(|_| std::io::Error::other("event archive lock poisoned"))
                .and_then(|mut archive| archive.append_resource_receipt(receipt));
            if let Err(error) = result {
                self.archive_warning = Some(format!(
                    "Could not save resource receipt; collection paused, retrying: {error}"
                ));
                self.archive_retry_due = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
            self.resource_receipts.pop_front();
        }
        while let Some((origin, events)) = self.unarchived.front() {
            let result = archive
                .lock()
                .map_err(|_| std::io::Error::other("event archive lock poisoned"))
                .and_then(|mut archive| archive.append("github", origin, events));
            if let Err(error) = result {
                self.archive_warning = Some(format!(
                    "Could not save received events; collection paused, retrying: {error}"
                ));
                self.archive_retry_due = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
            self.unarchived.pop_front();
        }
        self.archive_retry_due = None;
        self.archive_warning = None;
    }

    fn flush_pending_replies(&mut self) -> Task<Message> {
        if !self.resource_receipts.is_empty()
            || !self.graphql_receipts.is_empty()
            || !self.unarchived.is_empty()
        {
            return Task::none();
        }
        let mut tasks = Vec::new();
        while let Some(reply) = self.pending_replies.pop_front() {
            tasks.push(self.finish_github_reply(reply));
        }
        while !self.github.resource_commit_pending() && self.pending_resources.is_empty() {
            let Some(reply) = self.pending_graphql.pop_front() else {
                break;
            };
            if reply.epoch != self.github_epoch
                || !self.preferences.live_github
                || !self.preferences.activity_enabled
            {
                continue;
            }
            let completion = self.github.finish_graphql_member(
                reply.request,
                reply.result,
                Clock::now(),
                reply.received_at,
            );
            if let Completion::ResourceSnapshot(snapshot) = completion {
                self.pending_resources.push_back(PendingResource {
                    snapshot,
                    epoch: reply.epoch,
                    canceled: false,
                });
                tasks.push(self.flush_resource_snapshots());
                self.refresh_first_page();
            }
        }
        Task::batch(tasks)
    }

    fn flush_resource_snapshots(&mut self) -> Task<Message> {
        if !self.resource_receipts.is_empty()
            || !self.graphql_receipts.is_empty()
            || !self.unarchived.is_empty()
            || self
                .archive_retry_due
                .is_some_and(|due| Instant::now() < due)
        {
            return Task::none();
        }
        let mut ids = std::collections::BTreeSet::new();
        while let Some(pending) = self.pending_resources.front() {
            let Some(archive) = &self.event_archive else {
                break;
            };
            let result = archive
                .lock()
                .map_err(|_| std::io::Error::other("event archive lock poisoned"))
                .and_then(|mut archive| archive.commit_resource_snapshot(&pending.snapshot));
            let commit = match result {
                Ok(commit) => commit,
                Err(error) => {
                    self.archive_warning = Some(format!(
                        "Could not commit resource snapshot; collection paused, retrying: {error}"
                    ));
                    self.archive_retry_due = Some(Instant::now() + Duration::from_secs(5));
                    break;
                }
            };
            let pending = self.pending_resources.pop_front().expect("front snapshot");
            let scope = &pending.snapshot.scope;
            let current = !pending.canceled
                && pending.epoch == self.github_epoch
                && self.preferences.activity_enabled
                && self.preferences.live_github
                && self
                    .github
                    .account
                    .as_ref()
                    .is_some_and(|a| a.id == scope.account_id)
                && self
                    .preferences
                    .github
                    .repository_watched(scope.repository_id, &scope.repository_name);
            // Committing canceled scope history is safe; never feed it into the active UI.
            if current {
                if !pending.snapshot.baseline && !commit.replayed {
                    ids.extend(commit.observations.iter().map(|o| o.id.clone()));
                }
                self.data.ingest_records(
                    commit
                        .observations
                        .into_iter()
                        .map(ActivityRecord::Resource)
                        .collect(),
                    EventOrigin::Observed,
                );
            }
            // A canceled scheduler token is deliberately a no-op. No cache can advance
            // until BOTH the receipt and the snapshot transaction are durable.
            self.github
                .ack_resource(&pending.snapshot.token, Clock::now());
            self.archive_retry_due = None;
            self.archive_warning = None;
        }
        if !ids.is_empty() {
            self.refresh_first_page();
            self.animate_resource_arrivals_at(&ids, Instant::now());
            return self.enqueue_event_sounds(&ids);
        }
        Task::none()
    }

    fn restore_events(&mut self) {
        self.collapsed_notice = None;
        self.arrivals.clear();
        self.history = None;
        self.history_warning = None;
        self.refresh_first_page();
    }

    fn load_history(
        &mut self,
        before: Option<MixedHistoryCursor>,
        previous: Vec<Option<MixedHistoryCursor>>,
    ) -> bool {
        if !self.preferences.live_github {
            return false;
        }
        let Some(archive) = &self.event_archive else {
            return false;
        };
        let result = archive
            .lock()
            .map_err(|_| std::io::Error::other("event archive lock poisoned"))
            .and_then(|mut archive| {
                archive.activity_page(
                    self.github.account.as_ref().map(|account| account.id),
                    before.as_ref(),
                    HISTORY_PAGE_SIZE,
                )
            });
        match result {
            Ok(page) => {
                let mut feed = Feed::default();
                for record in page.records {
                    let origin = match &record {
                        ActivityRecord::Event(_) => EventOrigin::Live,
                        ActivityRecord::Resource(_) => EventOrigin::Observed,
                    };
                    self.data.ingest_records(vec![record.clone()], origin);
                    feed.ingest_records(vec![record], origin);
                }
                self.history = Some(History {
                    feed,
                    before,
                    next: page.next,
                    previous,
                });
                self.history_warning = None;
                self.prune_arrivals(Instant::now());
                true
            }
            Err(error) => {
                self.history_warning = Some(format!("Could not load event history: {error}"));
                false
            }
        }
    }

    fn refresh_first_page(&mut self) {
        if self.preferences.live_github
            && self.unarchived.is_empty()
            && self
                .history
                .as_ref()
                .is_none_or(|history| history.before.is_none())
        {
            self.load_history(None, Vec::new());
        }
    }

    fn display_feed(&self) -> &Feed {
        self.history
            .as_ref()
            .map_or(&self.data, |history| &history.feed)
    }

    fn archive_mocks(&mut self) {
        if self.preferences.activity_enabled
            && !self.preferences.live_github
            && self.event_archive.is_some()
        {
            let batches: Vec<_> = self
                .data
                .events
                .iter()
                .map(|entry| {
                    (
                        entry.origin.label().to_lowercase(),
                        entry.event.raw().clone(),
                    )
                })
                .collect();
            for (origin, event) in batches {
                self.archive_events(&origin, &[event]);
            }
        }
    }

    fn cancel_github(&mut self) {
        self.collapsed_notice = None;
        if let Some(handle) = self.github_task.take() {
            handle.abort();
        }
        self.github_epoch = self.github_epoch.wrapping_add(1);
        self.github.rebase_all_resource_streams();
    }

    fn poll_github(&mut self) -> Task<Message> {
        self.poll_github_at(Clock::now())
    }

    fn poll_github_at(&mut self, now: Clock) -> Task<Message> {
        if !self.preferences.activity_enabled
            || !self.preferences.live_github
            || self.github_task.is_some()
            || self.refresh_due.is_some()
            || (self.archive_required && self.event_archive.is_none())
            || !self.unarchived.is_empty()
            || !self.resource_receipts.is_empty()
            || !self.graphql_receipts.is_empty()
            || !self.pending_graphql.is_empty()
            || !self.pending_replies.is_empty()
            || !self.pending_resources.is_empty()
        {
            return Task::none();
        }
        let Some(request) = self.github.next_collection_request(
            &self.preferences.github,
            self.preferences.poll_interval,
            now,
        ) else {
            return Task::none();
        };
        let dispatch = self
            .github
            .batch_branches(&request, self.preferences.poll_interval, now);
        self.request_counts.record(&request, now.monotonic);
        if let Some(batch) = &dispatch {
            self.log_debug(format!(
                "POST /graphql · {} branch inventories (one HTTP dispatch)",
                batch.members.len()
            ));
        } else {
            self.log_debug(format!(
                "GET {} · {}",
                request.endpoint,
                if request.etag.is_some() {
                    "conditional (ETag)"
                } else {
                    "uncached"
                }
            ));
        }
        let epoch = self.github_epoch;
        let client = self.github_client.clone();
        let (task, handle) = Task::perform(
            async move {
                let loaded = tokio::task::spawn_blocking(move || {
                    if let Some(loaded) = client.get() {
                        return Ok(loaded.clone());
                    }
                    let loaded = credentials::load_client()?;
                    let _ = client.set(loaded.clone());
                    Ok(loaded)
                })
                .await
                .unwrap_or(Err(Error::CredentialStore));
                if let Some(dispatch) = dispatch {
                    let result = match loaded {
                        Ok(client) => client.graphql(&dispatch.query).await,
                        Err(error) => Err(error),
                    };
                    return Message::GraphqlReply {
                        epoch,
                        dispatch,
                        result,
                    };
                }
                let result = match loaded {
                    Ok(client) => client.get(&request.endpoint, request.etag.as_deref()).await,
                    Err(error) => Err(error),
                };
                Message::GithubReply {
                    epoch,
                    request,
                    result,
                }
            },
            |message| message,
        )
        .abortable();
        self.github_task = Some(handle.abort_on_drop());
        task
    }

    fn visible_events(&self) -> Vec<&Entry> {
        self.visible_events_at(Instant::now())
    }

    fn within_last_day(timestamp: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
        chrono::DateTime::parse_from_rfc3339(timestamp)
            .map_or(true, |at| at >= now - chrono::Duration::hours(24))
    }

    fn visible_events_at(&self, now: Instant) -> Vec<&Entry> {
        let wall = chrono::Utc::now();
        self.filtered_events_from(self.display_feed())
            .into_iter()
            .filter(|item| {
                self.show_all_events || Self::within_last_day(item.event.sort_at(), wall)
            })
            .filter(|item| {
                self.arrivals
                    .get(item.event.id())
                    .is_none_or(|start| *start <= now)
            })
            .collect()
    }

    // Display eligibility without the expanded feed's staggered reveal clock.
    fn filtered_events_from<'a>(&self, feed: &'a Feed) -> Vec<&'a Entry> {
        if !self.preferences.activity_enabled {
            return Vec::new();
        }
        feed.visible_in_catalog(
            &self.preferences.github,
            &self.query,
            &self.data.repositories,
        )
        .into_iter()
        .filter(|item| {
            !self.catalog_ready
                || self
                    .data
                    .repositories
                    .iter()
                    .any(|repo| repo.id == item.event.repository_id())
        })
        .filter(|item| self.drill.matches_activity(&item.event))
        .collect()
    }

    // Persistent visibility only: search, drill and grouping never select the queue.
    fn arrival_candidates(&self) -> Vec<&Entry> {
        self.display_feed()
            .visible_in_catalog(&self.preferences.github, "", &self.data.repositories)
            .into_iter()
            .filter(|item| {
                !self.catalog_ready
                    || self
                        .data
                        .repositories
                        .iter()
                        .any(|repo| repo.id == item.event.repository_id())
            })
            .collect()
    }

    fn prune_arrivals(&mut self, now: Instant) {
        if self
            .collapsed_notice
            .as_ref()
            .is_some_and(|(_, expires)| now >= *expires)
        {
            self.collapsed_notice = None;
        }
        let ids: std::collections::BTreeSet<_> = self
            .arrival_candidates()
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        self.arrivals.retain(|id, start| {
            // Keep the last release until the next cadence slot, even after its reveal ends.
            ids.contains(id)
                && now.saturating_duration_since(*start) < arrival::DURATION.max(arrival::CADENCE)
        });
    }

    #[cfg(test)]
    fn animate_arrivals(&mut self, previous: &std::collections::BTreeSet<String>) {
        self.animate_arrivals_at(previous, Instant::now());
    }

    #[cfg(test)]
    fn animate_arrivals_at(&mut self, previous: &std::collections::BTreeSet<String>, now: Instant) {
        let ids = self
            .arrival_candidates()
            .into_iter()
            .filter(|entry| !previous.contains(entry.event.id()))
            .map(|entry| entry.event.id().to_owned())
            .collect();
        self.animate_resource_arrivals_at(&ids, now);
    }

    fn animate_resource_arrivals_at(
        &mut self,
        ids: &std::collections::BTreeSet<String>,
        now: Instant,
    ) {
        self.prune_arrivals(now);
        // Only exact accepted new IDs can populate the collapsed bar. History,
        // baseline snapshots and the expanded feed's reveal schedule cannot.
        if self.preferences.live_github && self.preferences.activity_enabled {
            let newest = self
                .filtered_events_from(&self.data)
                .into_iter()
                .find(|entry| ids.contains(entry.event.id()))
                .map(|entry| entry.event.id().to_owned());
            if let Some(id) = newest {
                self.collapsed_notice = Some((id, now + Duration::from_secs(10)));
            }
        }
        // Started rows stay fixed; merge pending responses in reverse feed order,
        // including the feed's stable source-time/ID tie-break.
        let first_pending = self
            .arrivals
            .values()
            .filter(|start| **start > now)
            .min()
            .copied();
        let last_active = self
            .arrivals
            .values()
            .filter(|start| **start <= now)
            .max()
            .copied();
        let pending: Vec<_> = self
            .arrival_candidates()
            .into_iter()
            .rev()
            .filter(|entry| match self.arrivals.get(entry.event.id()) {
                Some(start) => *start > now,
                None => ids.contains(entry.event.id()),
            })
            .map(|entry| entry.event.id().to_owned())
            .collect();
        let mut start = first_pending.unwrap_or(now).max(now);
        if let Some(active) = last_active {
            start = start.max(active + arrival::CADENCE);
        }
        for id in pending {
            self.arrivals.insert(id, start);
            start += arrival::CADENCE;
        }
    }

    fn receive_graphql_reply(
        &mut self,
        epoch: u64,
        dispatch: graphql::Dispatch,
        result: Result<Response, Error>,
        received_at: Clock,
    ) -> Task<Message> {
        self.github
            .account_graphql_response(&dispatch, result.as_ref().ok(), received_at);
        if epoch == self.github_epoch {
            self.github_task = None;
        }
        match &result {
            Ok(response) => {
                let cost = serde_json::from_slice::<serde_json::Value>(&response.body)
                    .ok()
                    .and_then(|v| {
                        v.pointer("/data/rateLimit/cost")
                            .and_then(serde_json::Value::as_u64)
                    });
                self.log_debug(format!(
                    "HTTP {} /graphql · {} logical branch samples · cost {} · remaining {}",
                    response.status,
                    dispatch.members.len(),
                    cost.map_or("unknown".into(), |n| n.to_string()),
                    response
                        .header("x-ratelimit-remaining")
                        .unwrap_or("unknown")
                ));
                self.graphql_receipts.push_back(
                    dispatch.receipt(
                        response,
                        chrono::DateTime::<chrono::Utc>::from(received_at.wall)
                            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    ),
                );
            }
            Err(error) => self.log_debug(format!("Failed /graphql · {error}")),
        }
        let results = result
            .as_ref()
            .map(|response| graphql::parse(&dispatch, response))
            .unwrap_or_else(|_| {
                vec![Err(graphql::MemberError::Unavailable); dispatch.members.len()]
            });
        self.pending_graphql
            .extend(
                dispatch
                    .members
                    .into_iter()
                    .zip(results)
                    .map(|(request, result)| PendingGraphqlMember {
                        received_at,
                        epoch,
                        request,
                        result,
                    }),
            );
        self.flush_archive();
        self.flush_pending_replies()
    }

    fn receive_github_reply(
        &mut self,
        epoch: u64,
        request: Request,
        result: Result<Response, Error>,
        received_at: Clock,
    ) -> Task<Message> {
        self.log_debug(match &result {
            Ok(response) => format!(
                "HTTP {} {} · remaining {} · retry-after {}",
                response.status,
                request.endpoint,
                response
                    .headers
                    .get("x-ratelimit-remaining")
                    .map_or("unknown", String::as_str),
                response
                    .headers
                    .get("retry-after")
                    .map_or("none", String::as_str)
            ),
            Err(error) => format!("Failed {} · {error}", request.endpoint),
        });
        if let (Some((scope, kind)), Ok(response)) = (request.resource_context(), &result) {
            self.resource_receipts.push_back(ResourceReceipt {
                request_key: request.request_key(),
                scope,
                kind,
                endpoint: request.endpoint.clone(),
                status: response.status,
                observed_at: chrono::DateTime::<chrono::Utc>::from(received_at.wall)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                etag: response.headers.get("etag").cloned(),
                body: response.body.clone(),
            });
        }
        if request.is_event_feed()
            && let Ok(response) = &result
            && response.status == 200
        {
            match serde_json::from_slice::<Vec<serde_json::Value>>(&response.body) {
                Ok(events) => {
                    // Capture receipt policy now, not when a paused queue is retried.
                    let origin = if self.supplementary_events {
                        "supplementary-live"
                    } else {
                        "live"
                    };
                    self.archive_events(origin, &events);
                }
                Err(_) => {
                    self.archive_warning =
                        Some("Could not decode received events for the archive".to_owned())
                }
            }
        }
        self.pending_replies.push_back(PendingReply {
            received_at,
            epoch,
            request,
            result,
        });
        self.flush_archive();
        self.flush_pending_replies()
    }

    fn finish_github_reply(&mut self, reply: PendingReply) -> Task<Message> {
        let PendingReply {
            received_at,
            epoch,
            request,
            result,
        } = reply;
        if epoch != self.github_epoch
            || !self.preferences.live_github
            || !self.preferences.activity_enabled
        {
            // The payload is no longer eligible, but its transport still consumed
            // shared quota. Do not clear a newer request's task while accounting it.
            self.github
                .account_discarded_response(&request, result.as_ref().ok(), Clock::now());
            return Task::none();
        }
        self.github_task = None;
        let completed_before = self.github.catalog_ready();
        let account_before = self.github.account.as_ref().map(|account| account.id);
        let kinds_before = (self.preferences.sounds.mode == SoundMode::PerEventType)
            .then(|| self.data.event_types());
        // Supplementary Events are transport/archive evidence, never new UI rows.
        let mut history_only_feed = Feed::default();
        let feed = if request.is_event_feed() && self.supplementary_events {
            &mut history_only_feed
        } else {
            &mut self.data
        };
        let completion =
            self.github
                .finish_batch_received_at(request, result, feed, Clock::now(), received_at);
        let accepted = !matches!(completion, Completion::Ignored);
        if accepted && account_before != self.github.account.as_ref().map(|account| account.id) {
            self.discovery_notices.reset();
            let account = self.github.account.as_ref().map(|a| a.id);
            self.data.events.retain(|entry| match &entry.event {
                ActivityRecord::Event(_) => true,
                ActivityRecord::Resource(r) => Some(r.scope.account_id) == account,
            });
            self.history = None;
            self.arrivals.clear();
            self.collapsed_notice = None;
            self.stop_sounds();
            for pending in &mut self.pending_resources {
                pending.canceled |= Some(pending.snapshot.scope.account_id) != account;
            }
        }
        self.catalog_ready |= self.github.catalog_ready();
        if self.github.catalog_ready()
            && self
                .preferences
                .github
                .reconcile_repositories(&self.data.repositories)
        {
            self.persist();
        }
        if accepted && !completed_before && self.github.catalog_ready() {
            self.discovery_notices
                .observe(&self.data.repositories, &self.preferences.github);
        }
        self.github.reconcile_collection(&self.preferences.github);
        if let Completion::ResourceSnapshot(snapshot) = completion {
            self.pending_resources.push_back(PendingResource {
                snapshot,
                epoch,
                canceled: false,
            });
        }
        let effects = self.flush_resource_snapshots();
        if accepted {
            self.refresh_first_page();
        }
        let search = if accepted
            && kinds_before.is_some_and(|before| {
                self.data
                    .event_types()
                    .iter()
                    .any(|kind| !before.contains(kind))
            }) {
            self.refresh_settings_search()
        } else {
            Task::none()
        };
        Task::batch([effects, search])
    }

    fn collection_wait_status(&self, now: Clock) -> Option<String> {
        if !self.preferences.activity_enabled || !self.preferences.live_github {
            return None;
        }
        self.github.waiting_status(
            &self.preferences.github,
            self.preferences.poll_interval,
            now,
        )
    }

    fn collapsed_event_label(&self) -> String {
        self.collapsed_event_label_at(Instant::now())
    }

    fn collapsed_event_label_at(&self, now: Instant) -> String {
        if !self.preferences.live_github {
            return String::new();
        }
        let Some((id, expires)) = &self.collapsed_notice else {
            return String::new();
        };
        if now >= *expires {
            return String::new();
        }
        self.filtered_events_from(&self.data)
            .into_iter()
            .find(|entry| entry.event.id() == id)
            .map(|entry| entry.event.title())
            .unwrap_or_default()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::events().map(|(id, event)| Message::Window(id, event)),
            iced::time::every(Duration::from_millis(150)).map(|_| Message::Tick),
            if !self.arrivals.is_empty() && !self.preferences.collapsed {
                iced::time::every(Duration::from_millis(16)).map(|_| Message::AnimationFrame)
            } else {
                Subscription::none()
            },
            if self.filter_actions_open {
                iced::event::listen_with(|event, _, _| match event {
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) => Some(Message::ToggleFilterActions),
                    _ => None,
                })
            } else {
                Subscription::none()
            },
            if self.resize_drag.is_some() {
                iced::event::listen_with(|event, _, _| match event {
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                        Some(Message::ResizePointer(position))
                    }
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                        iced::mouse::Button::Left,
                    )) => Some(Message::ResizeEnd),
                    _ => None,
                })
            } else {
                Subscription::none()
            },
        ])
    }

    fn surface_for(page: Page, tab: SubscriptionTab) -> Surface {
        match page {
            Page::Activity => Surface::Stream,
            Page::Settings => Surface::Settings,
            Page::Subscriptions => match tab {
                SubscriptionTab::Repositories => Surface::Repositories,
                SubscriptionTab::Types => Surface::Types,
                SubscriptionTab::People => Surface::People,
            },
        }
    }

    fn surface(&self) -> Surface {
        Self::surface_for(self.page, self.subscription_tab)
    }

    pub fn initial_size(preferences: &Preferences) -> Size {
        let [width, height] = LayoutMeasurements::default().size(
            Surface::Stream,
            &preferences.window,
            preferences.collapsed,
            None,
        );
        Size::new(width, height)
    }

    fn target_size(&self) -> Size {
        let monitor = self.monitor_size.map(|size| [size.width, size.height]);
        let mut size = if self.page == Page::Activity {
            self.layout.size(
                Surface::Stream,
                &self.preferences.window,
                self.preferences.collapsed,
                self.monitor_size.map(|size| size.height),
            )
        } else {
            window_layout::configuration_size(&self.preferences.settings_window, monitor)
        };
        if self.preferences.collapsed {
            size[1] = COLLAPSED_HEIGHT;
        }
        let [width, height] = window_layout::clamp_to_monitor(size, monitor);
        Size::new(width, height)
    }

    #[cfg(test)]
    fn height(&self) -> f32 {
        self.target_size().height
    }

    fn resize_window(&mut self) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        let target = self.target_size();
        self.requested_sizes
            .retain(|(_, since)| since.elapsed() < Duration::from_secs(1));
        if !self.requested_sizes.is_empty()
            || (target.width - self.actual_size.width).abs() > 1.0
            || (target.height - self.actual_size.height).abs() > 1.0
        {
            self.requested_sizes.push((target, Instant::now()));
            self.fit_due = Some(Instant::now() + Duration::from_millis(150));
        }
        window::resize(id, target)
    }

    fn minimum_size(&self) -> Size {
        let [width, height] = window_layout::clamp_to_monitor(
            [
                if self.page == Page::Activity {
                    window_layout::MIN_WIDTH
                } else {
                    640.0
                },
                if self.preferences.collapsed {
                    COLLAPSED_HEIGHT
                } else if self.page == Page::Activity {
                    160.0
                } else {
                    400.0
                },
            ],
            self.monitor_size.map(|size| [size.width, size.height]),
        );
        Size::new(width, height)
    }

    fn resize(&mut self) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        let collapsed = self.preferences.collapsed;
        let Size {
            width: min_width,
            height: min_height,
        } = self.minimum_size();
        window::set_max_size(
            id,
            Some(Size::new(
                window_layout::MAX_WIDTH,
                window_layout::MAX_HEIGHT,
            )),
        )
        .chain(window::set_min_size(
            id,
            Some(Size::new(min_width, min_height)),
        ))
        .chain(window::set_max_size(
            id,
            Some(Size::new(
                window_layout::MAX_WIDTH,
                if collapsed {
                    min_height
                } else {
                    window_layout::MAX_HEIGHT
                },
            )),
        ))
        .chain(self.resize_window())
    }

    fn remember_user_size(&mut self, size: Size) {
        // Collapsed geometry must never overwrite either expanded frame.
        if self.preferences.collapsed {
            return;
        }
        let frame = if self.page == Page::Activity {
            &mut self.preferences.window
        } else {
            &mut self.preferences.settings_window
        };
        frame.width = size.width;
        frame.height = Some(size.height);
        self.save_due = Some(Instant::now() + Duration::from_millis(350));
    }

    fn auto_fit(&mut self) -> Task<Message> {
        let now = Instant::now();
        self.prune_arrivals(now);
        if self
            .requested_sizes
            .last()
            .is_some_and(|(_, since)| since.elapsed() >= Duration::from_secs(1))
        {
            self.requested_sizes.clear();
            let target = self.target_size();
            // A coalesced/no-op resize may have no acknowledgement. Matching
            // geometry is not a manual size and must keep automatic height.
            if (target.width - self.actual_size.width).abs() > 1.0
                || (target.height - self.actual_size.height).abs() > 1.0
            {
                // Accept actual compositor constraints instead of fighting its size.
                self.remember_user_size(self.actual_size);
            }
            return Task::none();
        }
        if !self.requested_sizes.is_empty() {
            self.fit_due = Some(Instant::now() + Duration::from_millis(150));
            return Task::none();
        }
        let target = self.target_size();
        // Reveals may grow on every clock tick; only postpone shrinking their viewport.
        if self.page == Page::Activity
            && target.height < self.actual_size.height - 1.0
            && self.visible_events_at(now).iter().any(|entry| {
                self.arrivals
                    .get(entry.event.id())
                    .is_some_and(|start| now.saturating_duration_since(*start) < arrival::DURATION)
            })
        {
            self.fit_due = Some(now + Duration::from_millis(50));
            return Task::none();
        }
        if (target.width - self.actual_size.width).abs() > 1.0
            || (target.height - self.actual_size.height).abs() > 1.0
        {
            return self.resize();
        }
        Task::none()
    }

    fn capture_view(&mut self) {
        self.preferences.subscriptions.tab = self.subscription_tab;
        self.preferences
            .subscriptions
            .set_query(self.subscription_tab, self.subscription_query.clone());
        self.preferences.view = ViewPreferences {
            query: self.query.clone(),
            grouping: self.grouping,
            drill: self.drill.clone(),
        };
    }

    fn persist(&mut self) {
        self.capture_view();
        self.save_due = None;
        self.save_warning = None;
        if let Some(store) = &self.store
            && let Err(error) = store.save(&self.preferences)
        {
            self.save_due = Some(Instant::now() + Duration::from_secs(5));
            self.save_warning = Some(format!("Could not save settings (will retry): {error}"));
            eprintln!("{}", self.save_warning.as_deref().unwrap_or_default());
        }
    }

    fn action(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Show => self.select_page(Page::Activity),
            Action::Settings => self.update(Message::Settings),
            Action::Debug => self.update(Message::Debug),
            Action::ResetPosition => self.update(Message::ResetPosition),
            Action::Quit => self.update(Message::Quit),
        }
    }

    fn focus(&self) -> Task<Message> {
        self.ticker_window_id()
            .map_or_else(Task::none, window::gain_focus)
    }

    fn collection_preferences_changed(&mut self) {
        // Drain the in-flight task instead of aborting a received raw reply. The
        // scheduler latches ineligibility even if watch is restored before it arrives.
        self.github.reconcile_collection(&self.preferences.github);
        for pending in &mut self.pending_resources {
            let scope = &pending.snapshot.scope;
            pending.canceled |= !self
                .preferences
                .github
                .repository_watched(scope.repository_id, &scope.repository_name);
        }
        self.persist();
    }

    /// Full catalog scope, independent of disabled-row visibility and expansion.
    fn matching_repositories(
        &self,
    ) -> impl Iterator<Item = &gh_ticker::sources::github::Repository> {
        let query = self.subscription_query.trim().to_lowercase();
        self.data
            .repositories
            .iter()
            .filter(move |repo| repo.full_name.to_lowercase().contains(&query))
    }

    fn filter_action(&mut self, action: FilterAction) {
        match action {
            FilterAction::Show(_) => self.bulk_selection(true),
            FilterAction::Hide(_) => self.bulk_selection(false),
            FilterAction::ShowDisabled(show) => self.show_disabled = show,
            FilterAction::Enable(_) | FilterAction::Disable(_) | FilterAction::Unwatch(_) => {
                if self.subscription_tab != SubscriptionTab::Repositories {
                    return;
                }
                let query = self.subscription_query.trim().to_lowercase();
                let targets: Vec<_> = self
                    .matching_repositories()
                    .map(|repo| (repo.id, repo.owner().to_owned()))
                    .collect();
                // Parent gates change only when the owner name itself matches.
                // A repo-specific query never silently enables its parent/siblings.
                for (id, owner) in targets {
                    match action {
                        FilterAction::Enable(_) | FilterAction::Disable(_) => {
                            let enabled = matches!(action, FilterAction::Enable(_));
                            self.preferences
                                .github
                                .set_repository_participating(id, enabled);
                            if owner.to_lowercase().contains(&query) {
                                self.preferences
                                    .github
                                    .set_owner_participating(&owner, enabled);
                            }
                        }
                        FilterAction::Unwatch(_) => {
                            self.preferences.github.set_repository_watched(id, false);
                        }
                        _ => unreachable!(),
                    }
                }
                self.collection_preferences_changed();
            }
        }
    }

    fn bulk_selection(&mut self, enabled: bool) {
        let query = self.subscription_query.trim().to_lowercase();
        match self.subscription_tab {
            SubscriptionTab::Repositories => {
                for repo in &self.data.repositories {
                    if repo.full_name.to_lowercase().contains(&query)
                        && self
                            .preferences
                            .github
                            .repository_participating(repo.id, &repo.full_name)
                    {
                        self.preferences.github.set_owner_repository(
                            repo.owner(),
                            repo.id,
                            enabled,
                        );
                    }
                }
            }
            SubscriptionTab::Types => {
                for kind in self.data.event_types() {
                    if kind.to_lowercase().contains(&query) {
                        self.preferences.github.set_kind(kind, enabled);
                    }
                }
            }
            SubscriptionTab::People => {
                for actor in self.data.actors() {
                    if actor.login.to_lowercase().contains(&query) {
                        self.preferences.github.set_actor(actor.id, enabled);
                    }
                }
            }
        }
        self.collection_preferences_changed();
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AnimationFrame => {
                self.prune_arrivals(Instant::now());
            }
            Message::Measured(surface, part, size) => {
                if self.layout.record(surface, part, size.height) && surface == Surface::Stream {
                    // Repeated animation measurements must not keep moving the
                    // fitting deadline away; grow while rows are being revealed.
                    self.fit_due
                        .get_or_insert(Instant::now() + Duration::from_millis(50));
                }
            }
            Message::Monitor(size) => {
                self.monitor_size = size;
                return self.resize();
            }
            Message::SettingsQuery(query) => {
                self.settings_query = query;
                self.settings_match_count = None;
                return Task::batch([
                    settings_search::scroll_first(&self.settings_query),
                    iced::widget::operation::focus("context-search"),
                ]);
            }
            Message::SettingsSearchMeasured(measured) => {
                if measured.query != self.settings_query
                    || self.settings_query.trim().is_empty()
                    || self.page != Page::Settings
                    || self.preferences.collapsed
                {
                    return Task::none();
                }
                self.settings_match_count = Some(measured.count);
                if let Some(y) = measured.offset {
                    return iced::widget::operation::scroll_to(
                        settings_search::SCROLL,
                        iced::widget::operation::AbsoluteOffset {
                            x: None,
                            y: Some(y),
                        },
                    );
                }
            }
            #[cfg(test)]
            Message::FitContent => {
                self.preferences.window.height = None;
                self.persist();
                return self.resize();
            }
            Message::GripPointer(point) => {
                self.grip_pointer = Some(point);
            }
            Message::ResizeBegin => {
                if let Some(origin) = self.grip_pointer {
                    self.requested_sizes.clear();
                    self.remember_user_size(self.actual_size);
                    self.resize_drag = Some(ResizeDrag {
                        origin,
                        size: self.actual_size,
                    });
                }
            }
            Message::ResizePointer(point) => {
                if let Some(drag) = self.resize_drag {
                    let min = self.minimum_size();
                    let size = Size::new(
                        (drag.size.width + point.x - drag.origin.x)
                            .clamp(min.width, window_layout::MAX_WIDTH),
                        (drag.size.height + point.y - drag.origin.y)
                            .clamp(min.height, window_layout::MAX_HEIGHT),
                    );
                    self.remember_user_size(size);
                    return self.resize_window();
                }
            }
            Message::ResizeEnd => {
                if self.resize_drag.take().is_some() {
                    self.persist();
                }
            }
            Message::OlderEvents => {
                if let Some(history) = &self.history
                    && let Some(next) = history.next.clone()
                {
                    let mut previous = history.previous.clone();
                    previous.push(history.before.clone());
                    if self.load_history(Some(next), previous) {
                        self.arrivals.clear();
                        return iced::widget::operation::scroll_to(
                            FEED_SCROLL_ID,
                            iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                        );
                    }
                }
            }
            Message::NewerEvents => {
                if let Some(history) = &self.history
                    && let Some((before, previous)) = history.previous.split_last()
                    && self.load_history(before.clone(), previous.to_vec())
                {
                    self.arrivals.clear();
                    return iced::widget::operation::scroll_to(
                        FEED_SCROLL_ID,
                        iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                }
            }
            Message::ToggleOlderEvents => {
                self.show_all_events = !self.show_all_events;
            }
            Message::Filter(query) => {
                self.query = query;
                self.capture_view();
                self.save_due = Some(Instant::now() + Duration::from_millis(350));
            }
            #[cfg(test)]
            Message::GroupBy(grouping) => {
                self.grouping = grouping;
                self.persist();
            }
            Message::DrillInto(key) => {
                self.drill.select(key);
                self.grouping = Grouping::All;
                self.persist();
            }
            Message::ClearDrill(grouping) => {
                match grouping {
                    Grouping::Repositories => self.drill.repository = None,
                    Grouping::EventTypes => self.drill.kind = None,
                    Grouping::People => self.drill.actor = None,
                    Grouping::All => self.drill = Drilldown::default(),
                }
                self.persist();
            }
            Message::ResetView => {
                self.query.clear();
                self.drill = Drilldown::default();
                self.grouping = Grouping::All;
                self.persist();
            }
            Message::ResetDrill => {
                self.drill = Drilldown::default();
                self.grouping = Grouping::All;
                self.persist();
            }
            Message::ActivityEnabled(enabled) => {
                if !enabled {
                    self.stop_sounds();
                }
                self.cancel_github();
                self.github.pause();
                self.preferences.activity_enabled = enabled;
                if enabled {
                    self.archive_mocks();
                }
                self.persist();
                return self.poll_github();
            }
            Message::LiveGithub(enabled) => {
                self.stop_sounds();
                self.cancel_github();
                self.preferences.live_github = enabled;
                self.github.clear_cache_and_refresh();
                self.catalog_ready = false;
                self.discovery_notices.reset();
                self.data = if enabled {
                    Feed::default()
                } else {
                    match MockDataset::load() {
                        Ok(data) => data,
                        Err(error) => {
                            self.warning = Some(format!("Could not load bundled samples: {error}"));
                            Feed::default()
                        }
                    }
                };
                self.preferences
                    .github
                    .reconcile_repositories(&self.data.repositories);
                self.restore_events();
                self.archive_mocks();
                self.persist();
                return Task::batch([self.poll_github(), self.refresh_settings_search()]);
            }
            Message::PollInterval(interval) => {
                self.preferences.poll_interval = interval;
                self.persist();
            }
            Message::RefreshGithub => {
                if self.preferences.live_github {
                    self.refresh_due = Some(Instant::now() + Duration::from_millis(500));
                }
            }
            Message::GithubReply {
                epoch,
                request,
                result,
            } => {
                return self.receive_github_reply(epoch, request, result, Clock::now());
            }
            Message::GraphqlReply {
                epoch,
                dispatch,
                result,
            } => {
                return self.receive_graphql_reply(epoch, dispatch, result, Clock::now());
            }
            Message::SoundEnabled(enabled) => {
                self.preferences.sounds.enabled = enabled;
                if !enabled {
                    self.stop_sounds();
                }
                self.persist();
            }
            Message::SoundMode(mode) => {
                self.stop_sounds();
                self.preferences.sounds.mode = mode;
                self.persist();
                return self.refresh_settings_search();
            }
            Message::SoundPath(target, path) => {
                self.assign_sound(
                    target,
                    (!path.trim().is_empty()).then(|| PathBuf::from(path)),
                );
            }
            Message::PickSound(target) => {
                if !self.sound_picking {
                    self.sound_picking = true;
                    return Task::perform(
                        async {
                            sound::choose_file()
                                .await
                                .map_err(|error| error.to_string())
                        },
                        move |result| Message::SoundPicked(target.clone(), result),
                    );
                }
            }
            Message::SoundPicked(target, result) => {
                self.sound_picking = false;
                match result {
                    Ok(Some(path)) => self.assign_sound(target, Some(path)),
                    Ok(None) => {}
                    Err(error) => self.sound_warning = Some(error),
                }
            }
            Message::PreviewSound(target) => {
                if !self.sound_playing {
                    let path = match target {
                        SoundTarget::All => self.preferences.sounds.global.clone(),
                        SoundTarget::Kind(kind) => {
                            self.preferences.sounds.per_type.get(&kind).cloned()
                        }
                    };
                    if let Some(path) = path {
                        self.sound_queue.push_front(path);
                        return self.next_sound();
                    }
                }
            }
            Message::SoundFinished(epoch, result) => {
                if epoch == self.sound_epoch {
                    self.sound_task = None;
                    self.sound_playing = false;
                    self.sound_warning = result.err();
                    return self.next_sound();
                }
            }
            Message::SubscriptionQuery(query) => {
                self.subscription_query = query;
                self.capture_view();
                self.save_due = Some(Instant::now() + Duration::from_millis(350));
            }
            Message::Repository(id, enabled) => {
                if let Some(repo) = self.data.repositories.iter().find(|repo| repo.id == id) {
                    self.preferences
                        .github
                        .set_owner_repository(repo.owner(), id, enabled);
                } else {
                    self.preferences.github.set_repository(id, enabled);
                }
                self.collection_preferences_changed();
            }
            Message::Owner(owner, shown) => {
                if self.preferences.github.owner_participating(&owner) {
                    // Preserve disabled children's display selections as well as watch state.
                    for repo in &self.data.repositories {
                        if repo.owner().eq_ignore_ascii_case(&owner)
                            && self
                                .preferences
                                .github
                                .repository_participating(repo.id, &repo.full_name)
                        {
                            self.preferences
                                .github
                                .set_owner_repository(&owner, repo.id, shown);
                        }
                    }
                }
                self.collection_preferences_changed();
            }
            Message::DismissDiscovery(id) => {
                self.discovery_notices.dismiss(id);
            }
            Message::WatchDiscovery(id) => {
                // Resolve again on activation: catalog, parent participation and
                // watch state may have changed since the notice was rendered.
                if self.data.repositories.iter().any(|repo| {
                    repo.id == id && discovery_notice::can_watch(repo, &self.preferences.github)
                }) {
                    return self.update(Message::RepositoryWatch(id, true));
                }
            }
            Message::RepositoryWatch(id, watched) => {
                self.pin_filter_owner(id);
                if self.data.repositories.iter().any(|repo| {
                    repo.id == id
                        && self
                            .preferences
                            .github
                            .repository_participating(id, &repo.full_name)
                }) {
                    self.preferences.github.set_repository_watched(id, watched);
                }
                self.collection_preferences_changed();
            }
            Message::OwnerWatch(owner, watched) => {
                if let Some(repo) = self
                    .data
                    .repositories
                    .iter()
                    .find(|repo| repo.owner().eq_ignore_ascii_case(&owner))
                {
                    self.pin_filter_owner(repo.id);
                }
                if self.preferences.github.owner_participating(&owner) {
                    self.preferences.github.set_owner_watched(&owner, watched);
                    for repo in &self.data.repositories {
                        if repo.owner().eq_ignore_ascii_case(&owner)
                            && (!watched
                                || self
                                    .preferences
                                    .github
                                    .repository_allowed(repo.id, &repo.full_name))
                        {
                            self.preferences
                                .github
                                .set_repository_watched(repo.id, watched);
                        }
                    }
                }
                self.collection_preferences_changed();
            }
            Message::RepositoryParticipation(id, enabled) => {
                self.preferences
                    .github
                    .set_repository_participating(id, enabled);
                self.collection_preferences_changed();
            }
            Message::OwnerParticipation(owner, enabled) => {
                self.preferences
                    .github
                    .set_owner_participating(&owner, enabled);
                self.collection_preferences_changed();
            }
            Message::ShowDisabled(show) => self.show_disabled = show,
            Message::ExpandOwner(owner) => {
                let key = owner.to_ascii_lowercase();
                self.filter_watch_positions.remove(&key);
                if !self.preferences.expanded_owners.remove(&key) {
                    self.preferences.expanded_owners.insert(key);
                }
                self.persist();
            }
            Message::ExpandRepository(id) => {
                if !self.preferences.expanded_repositories.remove(&id) {
                    self.preferences.expanded_repositories.insert(id);
                }
                self.persist();
            }
            Message::RepositoryKind(id, kind, enabled) => {
                self.preferences
                    .github
                    .set_repository_kind(id, kind, enabled);
                self.persist();
            }
            Message::RepositoryKinds(id, enabled) => {
                self.preferences
                    .github
                    .set_all_repository_kinds(id, enabled);
                self.persist();
            }
            Message::EventType(kind, enabled) => {
                self.preferences.github.set_kind(kind, enabled);
                self.persist();
            }
            Message::Actor(id, enabled) => {
                self.preferences.github.set_actor(id, enabled);
                self.persist();
            }
            Message::BulkSelection(enabled) => self.bulk_selection(enabled),
            Message::ToggleFilterActions => {
                if self.page == Page::Subscriptions && !self.preferences.collapsed {
                    self.filter_actions_open = !self.filter_actions_open;
                }
            }
            Message::FilterAction(action) => {
                self.filter_actions_open = false;
                match action {
                    FilterAction::Show(_) => return self.update(Message::BulkSelection(true)),
                    FilterAction::Hide(_) => return self.update(Message::BulkSelection(false)),
                    FilterAction::ShowDisabled(show) => {
                        return self.update(Message::ShowDisabled(show));
                    }
                    _ => self.filter_action(action),
                }
            }
            Message::ResetFilters => {
                self.preferences.github.reset_display();
                self.collection_preferences_changed();
            }
            Message::ToggleCollapsed => {
                self.filter_actions_open = false;
                self.preferences.collapsed = !self.preferences.collapsed;
                self.persist();
                let search = if !self.preferences.collapsed && self.page == Page::Settings {
                    settings_search::scroll_first(&self.settings_query)
                } else {
                    Task::none()
                };
                return Task::batch([self.resize(), search]);
            }
            Message::Settings => return self.select_page(Page::Settings),
            Message::Subscriptions => return self.select_page(Page::Subscriptions),
            Message::Debug => {
                if let Some(id) = self.debug_window_id() {
                    return window::gain_focus(id);
                }
                let (id, task) = window::open(Self::debug_window_settings());
                self.debug_window = Some(id);
                return task.discard().chain(window::gain_focus(id));
            }
            Message::CloseDebug => {
                return self
                    .debug_window
                    .take()
                    .map_or_else(Task::none, window::close);
            }
            Message::ClearDebug => self.debug_log.clear(),
            Message::OpenTab(tab) => {
                self.capture_view();
                self.subscription_tab = tab;
                self.subscription_query = self.preferences.subscriptions.query(tab).to_owned();
                self.persist();
                return self.select_page(Page::Subscriptions);
            }
            Message::Back => return self.select_page(Page::Activity),
            Message::Drag => return self.window.map_or_else(Task::none, window::drag),
            Message::ResetPosition => {
                self.preferences.position = Some([80.0, 80.0]);
                self.persist();
                return self
                    .window
                    .map_or_else(Task::none, |id| window::move_to(id, Point::new(80.0, 80.0)));
            }
            Message::Quit => {
                self.stop_sounds();
                self.cancel_github();
                self.persist();
                return iced::exit();
            }
            Message::Window(id, event) => {
                if self.debug_window == Some(id) {
                    match event {
                        window::Event::CloseRequested => return self.update(Message::CloseDebug),
                        window::Event::Closed => self.debug_window = None,
                        _ => {}
                    }
                    return Task::none();
                }
                if self.window.is_some_and(|main| main != id) {
                    return Task::none();
                }
                match event {
                    window::Event::Opened { size, .. } => {
                        self.window = Some(id);
                        self.actual_size = size;
                        let frame = &mut self.preferences.window;
                        frame.width = size.width;
                        if frame.height.is_some() && !self.preferences.collapsed {
                            frame.height = Some(size.height);
                        }
                        // App updates run on the UI thread after the native event loop starts.
                        match Tray::new() {
                            Ok(tray) => self.tray = Some(tray),
                            Err(error) => {
                                eprintln!("Tray unavailable: {error}");
                                self.warning = Some(format!("Tray unavailable: {error}"));
                            }
                        }
                        return window::monitor_size(id).map(Message::Monitor);
                    }
                    window::Event::Resized(size) => {
                        let changed = size != self.actual_size;
                        self.actual_size = size;
                        if let Some(index) =
                            self.requested_sizes.iter().rposition(|(requested, _)| {
                                (requested.width - size.width).abs() <= 1.0
                                    && (requested.height - size.height).abs() <= 1.0
                            })
                        {
                            self.requested_sizes.drain(..=index);
                        } else if self.requested_sizes.is_empty() && changed {
                            self.remember_user_size(size);
                        }
                        self.fit_due = Some(Instant::now() + Duration::from_millis(50));
                    }
                    window::Event::Unfocused => {
                        if self.resize_drag.take().is_some() {
                            self.persist();
                        }
                    }
                    window::Event::Moved(position) => {
                        self.preferences.position = Some([position.x, position.y]);
                        self.save_due = Some(Instant::now() + Duration::from_millis(450));
                        self.monitor_due = Some(Instant::now() + Duration::from_millis(350));
                    }
                    window::Event::CloseRequested => return self.update(Message::Quit),
                    _ => {}
                }
            }
            Message::Tick => {
                if self.refresh_due.is_some_and(|due| Instant::now() >= due) {
                    self.refresh_due = None;
                    self.cancel_github();
                    self.github.refresh();
                    self.log_debug("Manual discovery refresh (debounced)".into());
                }
                self.prune_arrivals(Instant::now());
                if !self.unarchived.is_empty()
                    || !self.resource_receipts.is_empty()
                    || !self.graphql_receipts.is_empty()
                {
                    self.flush_archive();
                    if self.unarchived.is_empty()
                        && self.resource_receipts.is_empty()
                        && self.graphql_receipts.is_empty()
                    {
                        self.refresh_first_page();
                    }
                }
                let replies = self.flush_pending_replies();
                let resources = self.flush_resource_snapshots();
                if self.save_due.is_some_and(|due| Instant::now() >= due) {
                    self.persist();
                }
                let action = self.tray.as_ref().and_then(Tray::poll);
                #[cfg(test)]
                let action = self.tray_action.take().or(action);
                if let Some(action) = action {
                    return Task::batch([replies, resources, self.action(action)]);
                }
                let fit = if self.fit_due.is_some_and(|due| Instant::now() >= due) {
                    self.fit_due = None;
                    self.auto_fit()
                } else {
                    Task::none()
                };
                let monitor = if self.monitor_due.is_some_and(|due| Instant::now() >= due) {
                    self.monitor_due = None;
                    self.window.map_or_else(Task::none, |id| {
                        window::monitor_size(id).map(Message::Monitor)
                    })
                } else {
                    Task::none()
                };
                return Task::batch([fit, replies, resources, self.poll_github(), monitor]);
            }
        }
        Task::none()
    }
}

pub fn theme(_: &App) -> Theme {
    components::theme()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_ticker::window_layout::HEIGHT;

    fn app() -> App {
        let mut app = App::new(
            Preferences {
                live_github: false,
                ..Default::default()
            },
            None,
            None,
        );
        // Timeless bundled fixtures: unrelated tests opt into the full feed.
        app.show_all_events = true;
        app
    }

    fn test_archive(name: &str) -> (std::path::PathBuf, Arc<Mutex<EventArchive>>) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "gh-ticker-{name}-{}-{nonce}.sqlite3",
            std::process::id()
        ));
        let archive = Arc::new(Mutex::new(EventArchive::open(&path).unwrap()));
        (path, archive)
    }

    fn resource_app(name: &str) -> (App, PathBuf) {
        resource_app_with_repos(
            name,
            serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
        )
    }

    fn resource_app_with_repos(name: &str, repositories: serde_json::Value) -> (App, PathBuf) {
        let (path, archive) = test_archive(name);
        let mut preferences = Preferences::default();
        preferences.sounds.enabled = true;
        preferences.sounds.global = Some("resource.wav".into());
        let mut app = App::new(preferences, None, None);
        app.show_all_events = true;
        app.event_archive = Some(archive);
        for (index, body) in [
            serde_json::json!({"id":101,"login":"sample-alex"}),
            repositories,
        ]
        .into_iter()
        .enumerate()
        {
            let request = native_request(&mut app, index as u64 * 2);
            let _ = native_reply(&mut app, request, 200, serde_json::to_vec(&body).unwrap());
        }
        (app, path)
    }

    mod graphql_tests {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/app/tests/graphql_tests.rs"
        ));
    }

    #[cfg(debug_assertions)]
    mod http_fixture_tests {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/app/tests/http_fixture_tests.rs"
        ));
    }

    fn native_body(kind: gh_ticker::sources::github::resources::ResourceKind) -> Vec<u8> {
        use gh_ticker::sources::github::resources::ResourceKind::*;
        match kind {
            Branches => {
                include_bytes!("../fixtures/sources/github/resources/branches.json").to_vec()
            }
            PullRequests => {
                include_bytes!("../fixtures/sources/github/resources/pull-requests.json").to_vec()
            }
            Issues => include_bytes!("../fixtures/sources/github/resources/issues.json").to_vec(),
            IssueComments => {
                include_bytes!("../fixtures/sources/github/resources/issue-comments.json").to_vec()
            }
            ReviewComments => {
                include_bytes!("../fixtures/sources/github/resources/review-comments.json").to_vec()
            }
            WorkflowRuns => {
                include_bytes!("../fixtures/sources/github/resources/workflow-runs.json").to_vec()
            }
            Releases => {
                include_bytes!("../fixtures/sources/github/resources/releases.json").to_vec()
            }
        }
    }

    fn native_request(app: &mut App, second: u64) -> Request {
        let base = Clock::now();
        app.github
            .next_request(
                &app.preferences.github,
                app.preferences.poll_interval,
                Clock {
                    monotonic: base.monotonic + Duration::from_secs(second),
                    wall: base.wall + Duration::from_secs(second),
                },
            )
            .expect("production request")
    }

    fn native_reply(app: &mut App, request: Request, status: u16, body: Vec<u8>) -> Task<Message> {
        app.update(Message::GithubReply {
            epoch: app.github_epoch,
            request,
            result: Ok(Response {
                status,
                headers: [("etag".into(), "native-etag".into())].into(),
                body,
            }),
        })
    }

    fn next_branch(app: &mut App, second: &mut u64) -> Request {
        use gh_ticker::sources::github::resources::ResourceKind;
        for _ in 0..20 {
            *second += 2;
            let request = native_request(app, *second);
            let Some((_, kind)) = request.resource_context() else {
                let _ = native_reply(app, request, 200, b"[]".to_vec());
                continue;
            };
            if kind == ResourceKind::Branches {
                return request;
            }
            let _ = native_reply(app, request, 200, native_body(kind));
        }
        panic!("branches starved");
    }

    fn next_release(app: &mut App, second: &mut u64) -> Request {
        use gh_ticker::sources::github::resources::ResourceKind;
        for _ in 0..20 {
            *second += 2;
            let request = native_request(app, *second);
            if let Some((_, kind)) = request.resource_context() {
                if kind == ResourceKind::Releases {
                    return request;
                }
                let _ = native_reply(app, request, 200, native_body(kind));
            } else {
                let _ = native_reply(app, request, 200, b"[]".to_vec());
            }
        }
        panic!("releases starved");
    }

    fn changed_branches() -> Vec<u8> {
        use gh_ticker::sources::github::resources::ResourceKind;
        let mut rows: serde_json::Value =
            serde_json::from_slice(&native_body(ResourceKind::Branches)).unwrap();
        rows[0]["commit"]["sha"] = serde_json::json!("cccccccccccccccccccccccccccccccccccccccc");
        serde_json::to_vec(&rows).unwrap()
    }

    fn archive_count(path: &std::path::Path, table: &str) -> i64 {
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn production_resource_boot_baseline_change_exact_effects_and_304_are_durable() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("production-resource");
        let mut second = 4;
        let first = next_branch(&mut app, &mut second);
        assert!(first.etag.is_none());
        let _ = native_reply(&mut app, first, 200, native_body(ResourceKind::Branches));
        assert!(app.pending_resources.is_empty());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 1);
        assert!(
            app.collapsed_notice.is_none(),
            "boot baseline must not populate the collapsed bar"
        );
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        second = 65;
        let changed = next_branch(&mut app, &mut second);
        assert_eq!(changed.etag.as_deref(), Some("native-etag"));
        // A newly loaded unrelated history row must never join the resource effect queue.
        app.event_archive
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .append("github", "live", &history_events(1))
            .unwrap();
        let effects = native_reply(&mut app, changed, 200, changed_branches());
        assert_eq!(effects.units(), 1);
        assert_eq!(app.arrivals.len(), 1);
        let observed = app
            .data
            .events
            .iter()
            .find(|e| matches!(e.event, ActivityRecord::Resource(_)))
            .unwrap();
        assert_eq!(observed.origin, EventOrigin::Observed);
        let id = observed.event.id().to_owned();
        let stored: String = rusqlite::Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT observation_json FROM resource_observation_history",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(id, stored["id"].as_str().unwrap());
        assert_eq!(app.arrivals.keys().collect::<Vec<_>>(), vec![&id]);
        let notice = app.collapsed_notice.clone();
        assert_eq!(notice.as_ref().unwrap().0, id);
        assert_eq!(app.collapsed_event_label(), observed.event.title());
        assert!(app.sound_playing);
        assert!(
            app.visible_events()
                .iter()
                .any(|e| matches!(e.event, ActivityRecord::Event(_)))
        );
        let before = archive_count(&path, "resource_observation_history");
        app.stop_sounds();
        app.arrivals.clear();
        for _ in 0..2 {
            second += 65;
            let request = next_branch(&mut app, &mut second);
            let _ = native_reply(&mut app, request, 304, Vec::new());
            assert_eq!(archive_count(&path, "resource_observation_history"), before);
            assert_eq!(
                app.collapsed_notice, notice,
                "304 must not restart the notice timer"
            );
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
        }
        // In the same production session, an old Events API payload remains
        // raw evidence only: it cannot create another arrival or sound.
        let request = native_request(&mut app, 905);
        assert!(request.is_event_feed());
        let old_events = history_events(3);
        let quiet = native_reply(
            &mut app,
            request,
            200,
            serde_json::to_vec(&old_events).unwrap(),
        );
        assert_eq!(quiet.units(), 0);
        assert_eq!(
            app.collapsed_notice, notice,
            "supplementary old Events cannot restart notice"
        );
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        assert_eq!(archive_count(&path, "resource_observation_history"), before);
        assert_eq!(
            app.event_archive
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .recent("github", "supplementary-live", 10)
                .unwrap()
                .len(),
            old_events.len()
        );
        assert_eq!(
            app.data
                .events
                .iter()
                .filter(|e| e.event.id() == id)
                .count(),
            1
        );
        drop((quiet, effects, app));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn actual_manual_refresh_quietly_advances_state_then_normal_polling_resumes() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("manual-refresh-quiet-proof");
        let mut second = 4;
        let initial = next_branch(&mut app, &mut second);
        let _ = native_reply(&mut app, initial, 200, native_body(ResourceKind::Branches));
        let branch_body = |sha: char| {
            let mut rows: serde_json::Value =
                serde_json::from_slice(&native_body(ResourceKind::Branches)).unwrap();
            rows[0]["commit"]["sha"] = serde_json::json!(sha.to_string().repeat(40));
            serde_json::to_vec(&rows).unwrap()
        };
        // Refresh currently establishes a quiet baseline by product policy, even
        // for a healthy stream. Repeated Refresh can therefore absorb changes.
        for sha in ['c', 'd'] {
            let epoch = app.github_epoch;
            let _ = app.update(Message::RefreshGithub);
            app.refresh_due = Some(Instant::now());
            let _ = app.update(Message::Tick);
            assert_eq!(app.github_epoch, epoch + 1);
            for body in [
                serde_json::json!({"id":101,"login":"sample-alex"}),
                serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            ] {
                second += 2;
                let discovery = native_request(&mut app, second);
                assert!(!discovery.is_collection());
                let _ = native_reply(&mut app, discovery, 200, serde_json::to_vec(&body).unwrap());
            }
            second += 65;
            let request = next_branch(&mut app, &mut second);
            let _ = native_reply(&mut app, request, 200, branch_body(sha));
            assert_eq!(archive_count(&path, "resource_observation_history"), 0);
            assert!(app.arrivals.is_empty());
            assert!(app.collapsed_notice.is_none());
            assert!(!app.sound_playing);
            let db = rusqlite::Connection::open(&path).unwrap();
            let kind = serde_json::to_string(&ResourceKind::Branches).unwrap();
            let baseline: bool = db.query_row(
                "SELECT baseline FROM resource_committed_snapshots WHERE kind=?1 ORDER BY rowid DESC LIMIT 1",
                [&kind], |row| row.get(0),
            ).unwrap();
            assert!(baseline);
            let updated: i64 = db
                .query_row(
                    "SELECT count(*) FROM resource_state WHERE kind=?1 AND record_json LIKE ?2",
                    rusqlite::params![kind, format!("%{}%", sha.to_string().repeat(40))],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(updated, 1, "quiet changes still advance durable state");
        }
        second += 65;
        let unchanged = next_branch(&mut app, &mut second);
        let _ = native_reply(&mut app, unchanged, 200, branch_body('d'));
        assert_eq!(archive_count(&path, "resource_observation_history"), 0);
        second += 65;
        let changed = next_branch(&mut app, &mut second);
        let effects = native_reply(&mut app, changed, 200, branch_body('e'));
        assert_eq!(archive_count(&path, "resource_observation_history"), 1);
        assert_eq!(app.arrivals.len(), 1);
        assert!(app.collapsed_notice.is_some());
        assert!(app.sound_playing);
        drop((effects, app)); // Returned tasks never execute transport or audio.
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn production_release_publication_drafts_receipts_and_exact_effects() {
        use serde_json::json;
        let (mut app, path) = resource_app("release-publication");
        let reader = rusqlite::Connection::open(&path).unwrap();
        let old = "2020-01-01T00:00:00Z";
        let release = |id, draft, published| {
            json!({"id":id,"tag_name":format!("v{id}"),
            "draft":draft,"prerelease":false,"created_at":old,"published_at":published,"author":null})
        };
        let mut rows = vec![
            release(1, false, json!(old)),
            release(2, true, json!(null)),
            release(3, false, json!(null)),
        ];
        let mut second = 4;
        let mut expected_count = 0;
        for phase in 0..8 {
            second += 65;
            if phase == 6 {
                app.cancel_github(); // Explicit rebaseline must remain quiet.
            }
            if phase == 7 {
                let archive = app.event_archive.clone();
                app = App::new(app.preferences.clone(), None, None);
                app.event_archive = archive;
                for body in [
                    json!({"id":101,"login":"sample-alex"}),
                    json!([{"id":201,"full_name":"sample-org/widget-api"}]),
                ] {
                    let request = native_request(&mut app, second);
                    second += 2;
                    let _ =
                        native_reply(&mut app, request, 200, serde_json::to_vec(&body).unwrap());
                }
            }
            let request = next_release(&mut app, &mut second);
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
            match phase {
                1 => {
                    rows.push(release(4, false, json!(now)));
                    rows.push(release(5, false, json!(old)));
                }
                2 => rows[1]["body"] = json!("draft edit remains meaningful"),
                3 => {
                    rows[1]["draft"] = json!(false);
                    rows[1]["published_at"] = json!(now);
                }
                4 => rows[2]["published_at"] = json!(now),
                6 | 7 => rows.push(release(phase + 10, false, json!(now))),
                _ => {}
            }
            let key = request.request_key();
            let bytes =
                format!(" \n{}\n ", serde_json::to_string_pretty(&rows).unwrap()).into_bytes();
            let effects = native_reply(&mut app, request, 200, bytes.clone());
            let saved: Vec<u8> = reader
                .query_row(
                    "SELECT body FROM resource_receipts WHERE request_key=?1",
                    [&key],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(saved, bytes);
            let eligible = (1..=4).contains(&phase);
            if eligible {
                expected_count += 1;
                let id = format!("resource:{expected_count}");
                assert_eq!(effects.units(), 1, "phase {phase}");
                assert_eq!(app.arrivals.keys().collect::<Vec<_>>(), vec![&id]);
                assert!(app.sound_playing);
                assert_eq!(
                    app.data
                        .events
                        .iter()
                        .filter(|e| e.event.id() == id)
                        .count(),
                    1
                );
                let stored: String = reader
                    .query_row(
                        "SELECT observation_json FROM resource_observation_history WHERE id=?1",
                        [expected_count],
                        |r| r.get(0),
                    )
                    .unwrap();
                let observation: gh_ticker::sources::github::resources::ResourceObservation =
                    serde_json::from_str(&stored).unwrap();
                assert_eq!(observation.id, id);
                assert_eq!(
                    observation.raw,
                    rows[match phase {
                        1 => 3,
                        2 | 3 => 1,
                        _ => 2,
                    }]
                );
                assert_eq!(observation.raw["created_at"], old);
                assert!(observation.raw["author"].is_null());
                assert!(observation.source_updated_at.is_none());
                assert_ne!(observation.observed_at, old);
                assert_eq!(
                    observation.key,
                    match phase {
                        1 => "4",
                        2 | 3 => "2",
                        _ => "3",
                    }
                );
            } else {
                assert_eq!(effects.units(), 0, "phase {phase}");
                assert!(app.arrivals.is_empty());
                assert!(!app.sound_playing);
            }
            assert_eq!(
                archive_count(&path, "resource_observation_history"),
                expected_count
            );
            app.stop_sounds();
            app.arrivals.clear();
        }
        drop((app, reader));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resource_clock_rollback_quietly_rebaselines_and_collection_recovers() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("clock-rollback");
        let reader = rusqlite::Connection::open(&path).unwrap();
        let base = Clock::now();
        let mut second = 4;
        let mut receipts = Vec::new();
        // Drive the real scheduler with independent monotonic and wall clocks;
        // only wall time rolls back. App still owns receipt persistence and ack.
        for (cycle, wall_second, body, quiet) in [
            (0, 100, native_body(ResourceKind::Branches), true),
            (1, 110, changed_branches(), false),
            (2, 50, native_body(ResourceKind::Branches), true),
            (3, 60, changed_branches(), true),
            (4, 120, changed_branches(), true),
            (5, 130, native_body(ResourceKind::Branches), false),
        ] {
            second += 65;
            let request = next_branch(&mut app, &mut second);
            let (scope, kind) = request.resource_context().unwrap();
            let now = Clock {
                monotonic: base.monotonic + Duration::from_secs(second),
                wall: base.wall + Duration::from_secs(wall_second),
            };
            let observed_at = chrono::DateTime::<chrono::Utc>::from(now.wall)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let key = request.request_key();
            app.resource_receipts.push_back(ResourceReceipt {
                request_key: key.clone(),
                scope: scope.clone(),
                kind,
                endpoint: request.endpoint.clone(),
                status: 200,
                etag: Some("native-etag".into()),
                observed_at: observed_at.clone(),
                body: body.clone(),
            });
            app.flush_archive();
            assert!(app.resource_receipts.is_empty());
            let completion = app.github.finish_batch(
                request,
                Ok(Response {
                    status: 200,
                    headers: [("etag".into(), "native-etag".into())].into(),
                    body: body.clone(),
                }),
                &mut app.data,
                now,
            );
            let Completion::ResourceSnapshot(snapshot) = completion else {
                panic!("complete production snapshot");
            };
            assert_eq!(snapshot.observed_at, observed_at);
            app.pending_resources.push_back(PendingResource {
                snapshot,
                epoch: app.github_epoch,
                canceled: false,
            });
            let effects = app.flush_resource_snapshots();
            assert!(app.pending_resources.is_empty(), "cycle {cycle}");
            assert!(app.archive_retry_due.is_none());
            assert!(app.archive_warning.is_none());
            assert_eq!(effects.units(), usize::from(!quiet));
            assert_eq!(app.arrivals.is_empty(), quiet);
            assert_eq!(app.sound_playing, !quiet);
            app.stop_sounds();
            app.arrivals.clear();
            let baseline: bool = reader
                .query_row(
                    "SELECT baseline FROM resource_committed_snapshots WHERE token=?1",
                    [&key],
                    |r| r.get(0),
                )
                .unwrap();
            // Catching up with unchanged state is silent, but no longer a baseline.
            assert_eq!(baseline, cycle == 0 || cycle == 2 || cycle == 3);
            let checkpoint: String = reader.query_row(
                "SELECT last_complete_at FROM resource_stream_checkpoint WHERE kind='\"Branches\"'",
                [], |r| r.get(0),
            ).unwrap();
            let expected_second = if cycle == 2 || cycle == 3 {
                110
            } else {
                wall_second
            };
            assert_eq!(
                chrono::DateTime::parse_from_rfc3339(&checkpoint)
                    .unwrap()
                    .timestamp_millis(),
                chrono::DateTime::<chrono::Utc>::from(
                    base.wall + Duration::from_secs(expected_second)
                )
                .timestamp_millis()
            );
            receipts.push((key, body));
        }
        assert_eq!(archive_count(&path, "resource_observation_history"), 2);
        for (key, bytes) in receipts {
            let saved: Vec<u8> = reader
                .query_row(
                    "SELECT body FROM resource_receipts WHERE request_key=?1",
                    [&key],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(saved, bytes);
        }
        let observations: Vec<String> = reader
            .prepare("SELECT observation_json FROM resource_observation_history ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for (json, second) in observations.iter().zip([110, 130]) {
            let observation: gh_ticker::sources::github::resources::ResourceObservation =
                serde_json::from_str(json).unwrap();
            assert_eq!(
                observation.observed_at,
                chrono::DateTime::<chrono::Utc>::from(base.wall + Duration::from_secs(second))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            );
            assert!(observation.source_updated_at.is_none());
        }
        drop((app, reader));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn delayed_resource_receipt_keeps_arrival_checkpoint_and_next_birth_visible() {
        use gh_ticker::sources::github::resources::ResourceKind;
        fn next_issue(app: &mut App, second: &mut u64) -> Request {
            for _ in 0..20 {
                *second += 2;
                let request = native_request(app, *second);
                if let Some((_, kind)) = request.resource_context() {
                    if kind == ResourceKind::Issues {
                        return request;
                    }
                    let _ = native_reply(app, request, 200, native_body(kind));
                } else {
                    let _ = native_reply(app, request, 200, b"[]".to_vec());
                }
            }
            panic!("issues starved");
        }
        let (mut app, path) = resource_app("receipt-arrival-checkpoint");
        let writer = rusqlite::Connection::open(&path).unwrap();
        let mut second = 4;
        let baseline = next_issue(&mut app, &mut second);
        let baseline_key = baseline.request_key();
        let committed_before = archive_count(&path, "resource_committed_snapshots");
        let now = Clock::now();
        // The response arrived five minutes before durable storage recovered.
        let arrival = Clock {
            monotonic: now.monotonic - Duration::from_secs(300),
            wall: now.wall - Duration::from_secs(300),
        };
        let arrival_text = chrono::DateTime::<chrono::Utc>::from(arrival.wall)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        writer.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON resource_receipts BEGIN SELECT RAISE(FAIL,'receipt unavailable'); END;").unwrap();
        let _ = app.receive_github_reply(
            app.github_epoch,
            baseline,
            Ok(Response {
                status: 200,
                headers: [("etag".into(), "baseline-etag".into())].into(),
                body: b"[]".to_vec(),
            }),
            arrival,
        );
        assert_eq!(app.pending_replies.len(), 1);
        assert_eq!(app.resource_receipts.len(), 1);
        assert!(app.archive_warning.is_some());
        assert_eq!(app.poll_github().units(), 0);
        assert_eq!(
            archive_count(&path, "resource_committed_snapshots"),
            committed_before
        );
        writer.execute_batch("DROP TRIGGER fail_receipt").unwrap();
        // Recovery alone must not bypass genuine storage retry backoff.
        let _ = app.update(Message::Tick);
        assert_eq!(app.resource_receipts.len(), 1);
        app.archive_retry_due = None;
        let _ = app.update(Message::Tick);
        assert!(app.pending_replies.is_empty());
        assert!(app.resource_receipts.is_empty());
        assert!(app.pending_resources.is_empty());

        let checkpoint: String = writer.query_row(
            "SELECT last_complete_at FROM resource_stream_checkpoint WHERE kind=(SELECT kind FROM resource_receipts WHERE request_key=?1)",
            [&baseline_key], |row| row.get(0)).unwrap();
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(&checkpoint).unwrap(),
            chrono::DateTime::parse_from_rfc3339(&arrival_text).unwrap()
        );

        second += 65;
        let next = next_issue(&mut app, &mut second);
        assert_eq!(next.etag.as_deref(), Some("baseline-etag"));
        let next_key = next.request_key();
        let born = chrono::DateTime::<chrono::Utc>::from(arrival.wall + Duration::from_secs(180))
            .to_rfc3339();
        let bytes = serde_json::to_vec(&serde_json::json!([{
            "id": 9001, "number": 1, "title": "Synthetic issue born during storage outage",
            "state": "open", "created_at": born, "updated_at": born
        }]))
        .unwrap();
        let _ = native_reply(&mut app, next, 200, bytes.clone());
        assert_eq!(
            archive_count(&path, "resource_observation_history"),
            1,
            "a birth after the sampled response must not become quiet backfill"
        );
        assert_eq!(app.arrivals.len(), 1);
        assert_eq!(
            app.data
                .events
                .iter()
                .filter(|entry| matches!(&entry.event,
            ActivityRecord::Resource(observation) if observation.scope.repository_id == 201))
                .count(),
            1
        );
        let _ = app.update(Message::Tick);
        assert_eq!(archive_count(&path, "resource_observation_history"), 1);
        for (key, expected) in [(baseline_key, b"[]".to_vec()), (next_key.clone(), bytes)] {
            let (count, raw): (i64, Vec<u8>) = writer
                .query_row(
                    "SELECT count(*), body FROM resource_receipts WHERE request_key=?1",
                    [&key],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(count, 1);
            assert_eq!(raw, expected);
        }
        let baseline_time: String = writer
            .query_row(
                "SELECT observed_at FROM resource_receipts WHERE etag='baseline-etag'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(baseline_time, arrival_text);
        let observation_json: String = writer
            .query_row(
                "SELECT observation_json FROM resource_observation_history",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let observation: serde_json::Value = serde_json::from_str(&observation_json).unwrap();
        let next_time: String = writer
            .query_row(
                "SELECT observed_at FROM resource_receipts WHERE request_key=?1",
                [&next_key],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(observation["observed_at"], next_time);
        drop((app, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn long_raw_receipt_outage_quietly_rebaselines_then_resumes_live_changes() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("long-raw-receipt-outage");
        let writer = rusqlite::Connection::open(&path).unwrap();
        let mut second = 4;
        let request = next_branch(&mut app, &mut second);
        let key = request.request_key();
        let now = Clock::now();
        let received_at = Clock {
            monotonic: now.monotonic - Duration::from_secs(901),
            wall: now.wall - Duration::from_secs(901),
        };
        let observed_at = chrono::DateTime::<chrono::Utc>::from(received_at.wall)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let bytes = native_body(ResourceKind::Branches);
        writer.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON resource_receipts BEGIN SELECT RAISE(FAIL,'receipt unavailable'); END;").unwrap();
        let _ = app.receive_github_reply(
            app.github_epoch,
            request,
            Ok(Response {
                status: 200,
                headers: [("etag".into(), "old-sample".into())].into(),
                body: bytes.clone(),
            }),
            received_at,
        );
        assert_eq!(app.pending_replies.len(), 1);
        assert_eq!(app.resource_receipts.len(), 1);
        assert!(app.pending_resources.is_empty());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
        assert_eq!(app.poll_github().units(), 0);
        writer.execute_batch("DROP TRIGGER fail_receipt").unwrap();
        let _ = app.update(Message::Tick);
        assert_eq!(app.pending_replies.len(), 1, "retry backoff still applies");
        app.archive_retry_due = None;
        let effects = app.update(Message::Tick);
        assert_eq!(effects.units(), 0);
        assert!(app.pending_replies.is_empty());
        assert!(app.resource_receipts.is_empty());
        assert!(app.pending_resources.is_empty());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 1);
        let (saved, receipt_time): (Vec<u8>, String) = writer
            .query_row(
                "SELECT body, observed_at FROM resource_receipts WHERE request_key=?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(saved, bytes);
        assert_eq!(receipt_time, observed_at);
        let sample_time: String = writer
            .query_row(
                "SELECT last_complete_at FROM resource_stream_checkpoint WHERE kind='\"Branches\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            chrono::DateTime::parse_from_rfc3339(&sample_time).unwrap(),
            chrono::DateTime::parse_from_rfc3339(&observed_at).unwrap()
        );

        // Scheduling advances by ordinary intervals, not a >900s jump that could
        // independently rebase the stream and conceal a lost sample-age check.
        for (body, quiet) in [(changed_branches(), true), (bytes, false)] {
            second += 65;
            let request = next_branch(&mut app, &mut second);
            let token = request.request_key();
            let effects = native_reply(&mut app, request, 200, body);
            assert_eq!(effects.units(), usize::from(!quiet));
            assert_eq!(app.arrivals.is_empty(), quiet);
            assert_eq!(app.sound_playing, !quiet);
            let baseline: bool = writer
                .query_row(
                    "SELECT baseline FROM resource_committed_snapshots WHERE token=?1",
                    [&token],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(baseline, quiet);
            assert_eq!(
                archive_count(&path, "resource_observation_history"),
                i64::from(!quiet)
            );
            app.stop_sounds();
            app.arrivals.clear();
        }
        drop((app, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resource_receipt_failure_retains_exact_bytes_and_blocks_acceptance_until_tick_retry() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("receipt-retry");
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON resource_receipts BEGIN SELECT RAISE(FAIL,'receipt unavailable'); END;").unwrap();
        let mut second = 4;
        let request = next_branch(&mut app, &mut second);
        let key = request.request_key();
        let bytes = native_body(ResourceKind::Branches);
        let _ = native_reply(&mut app, request, 200, bytes.clone());
        assert_eq!(app.resource_receipts.len(), 1);
        assert_eq!(app.pending_replies.len(), 1);
        assert!(app.pending_resources.is_empty());
        assert_eq!(app.poll_github().units(), 0);
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
        assert!(app.archive_warning.is_some());
        // Backoff is real: an ordinary early tick cannot discard or retry the payload.
        let _ = app.update(Message::Tick);
        assert_eq!(app.resource_receipts.len(), 1);
        writer.execute_batch("DROP TRIGGER fail_receipt").unwrap();
        app.archive_retry_due = None;
        let _ = app.update(Message::Tick);
        assert!(app.resource_receipts.is_empty());
        assert!(app.pending_replies.is_empty());
        assert!(app.pending_resources.is_empty());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 1);
        let json: String = writer
            .query_row(
                "SELECT receipt_json FROM resource_receipts WHERE request_key=?1",
                [&key],
                |r| r.get(0),
            )
            .unwrap();
        let receipt: ResourceReceipt = serde_json::from_str(&json).unwrap();
        assert_eq!(receipt.body, bytes);
        assert_eq!(receipt.status, 200);
        assert_eq!(receipt.scope.account_id, 101);
        assert_eq!(receipt.etag.as_deref(), Some("native-etag"));
        assert!(!app.sound_playing);
        drop((app, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resource_duplicate_inventory_preserves_receipts_without_poisoning_app_queue() {
        use gh_ticker::sources::github::resources::ResourceKind;
        for cross_page in [false, true] {
            let (mut app, path) = resource_app("duplicate-resource");
            let mut second = 4;
            let request = next_branch(&mut app, &mut second);
            let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
            let mut rows: serde_json::Value = serde_json::from_slice(&changed_branches()).unwrap();
            rows.as_array_mut().unwrap().truncate(1);
            let page = serde_json::to_vec(&rows).unwrap();
            let mut receipts = Vec::new();
            second = 65;
            let request = next_branch(&mut app, &mut second);
            let committed = archive_count(&path, "resource_committed_snapshots");
            if cross_page {
                receipts.push((request.request_key(), page.clone()));
                let _ = app.update(Message::GithubReply {
                    epoch: app.github_epoch,
                    request,
                    result: Ok(Response {
                        status: 200,
                        headers: [
                            ("etag".into(), "invalid-page-one".into()),
                            ("link".into(), "<ignored>; rel=\"next\"".into()),
                        ]
                        .into(),
                        body: page.clone(),
                    }),
                });
                assert!(app.pending_resources.is_empty());
                second += 2;
                let request = native_request(&mut app, second);
                assert!(request.endpoint.ends_with("page=2"));
                receipts.push((request.request_key(), page.clone()));
                let _ = native_reply(&mut app, request, 200, page);
            } else {
                let row = rows[0].clone();
                rows.as_array_mut().unwrap().push(row);
                let body = serde_json::to_vec(&rows).unwrap();
                receipts.push((request.request_key(), body.clone()));
                let _ = native_reply(&mut app, request, 200, body);
            }
            assert!(app.github.problem().unwrap().contains("duplicate"));
            assert!(app.pending_resources.is_empty());
            assert!(app.resource_receipts.is_empty());
            assert!(app.pending_replies.is_empty());
            assert!(app.archive_warning.is_none());
            assert_eq!(
                archive_count(&path, "resource_committed_snapshots"),
                committed
            );
            assert_eq!(archive_count(&path, "resource_observation_history"), 0);
            let reader = rusqlite::Connection::open(&path).unwrap();
            for (key, bytes) in receipts {
                let saved: Vec<u8> = reader
                    .query_row(
                        "SELECT body FROM resource_receipts WHERE request_key=?1",
                        [&key],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(saved, bytes);
            }
            // Healthy streams and then the failed stream can run after backoff.
            second = 130;
            let retry = (0..20)
                .find_map(|_| {
                    second += 2;
                    let request = native_request(&mut app, second);
                    let Some((_, kind)) = request.resource_context() else {
                        let _ = native_reply(&mut app, request, 200, b"[]".to_vec());
                        return None;
                    };
                    if kind == ResourceKind::Branches {
                        return Some(request);
                    }
                    // Replies use real App time, while requests use a virtual
                    // future clock. Pace healthy streams so they do not become
                    // perpetually due ahead of the failed stream in this test.
                    let _ = app.update(Message::GithubReply {
                        epoch: app.github_epoch,
                        request,
                        result: Ok(Response {
                            status: 200,
                            headers: [("x-poll-interval".into(), "3600".into())].into(),
                            body: native_body(kind),
                        }),
                    });
                    None
                })
                .expect("failed stream retries after healthy streams progress");
            assert!(archive_count(&path, "resource_committed_snapshots") > committed);
            assert!(retry.endpoint.ends_with("page=1"));
            assert_eq!(retry.etag.as_deref(), Some("native-etag"));
            let _ = native_reply(&mut app, retry, 200, changed_branches());
            assert!(app.pending_resources.is_empty());
            assert_eq!(archive_count(&path, "resource_observation_history"), 0);
            assert!(app.data.events.is_empty());
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            drop((app, reader));
            std::fs::remove_file(path).unwrap();
        }
    }

    #[tokio::test]
    async fn tick_tray_preserves_retry_sound_completions_and_cancellation() {
        use gh_ticker::sources::github::resources::ResourceKind;
        use iced::futures::StreamExt;

        // Per-app fakes: no native tray, audio helper, environment mutation, or network.
        for receipt_failure in [true, false] {
            for case in 0..5 {
                let (mut app, path) = resource_app("tick-tray-sound");
                app.fake_audio = true;
                let mut second = 4;
                let request = next_branch(&mut app, &mut second);
                let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
                second += 65;
                let request = next_branch(&mut app, &mut second);
                let writer = rusqlite::Connection::open(&path).unwrap();
                let table = if receipt_failure {
                    "resource_receipts"
                } else {
                    "resource_committed_snapshots"
                };
                writer.execute_batch(&format!("CREATE TRIGGER fail_retry BEFORE INSERT ON {table} BEGIN SELECT RAISE(FAIL,'storage unavailable'); END;")).unwrap();
                let _ = native_reply(&mut app, request, 200, changed_branches());
                assert!(!app.sound_playing);
                assert_eq!(app.pending_replies.len(), usize::from(receipt_failure));
                assert_eq!(app.pending_resources.len(), usize::from(!receipt_failure));
                writer.execute_batch("DROP TRIGGER fail_retry").unwrap();
                app.archive_retry_due = None;
                app.tray_action = Some(match case {
                    1 => Action::Settings,
                    2 => Action::ResetPosition,
                    3 => Action::Quit,
                    _ => Action::Show,
                });
                let epoch = app.sound_epoch.wrapping_add(1);
                let tick = app.update(Message::Tick);
                assert!(app.pending_replies.is_empty());
                assert!(app.pending_resources.is_empty());
                assert_eq!(archive_count(&path, "resource_observation_history"), 1);
                assert_eq!(app.arrivals.len(), 1);
                if case == 4 {
                    let _ = app.update(Message::ActivityEnabled(false));
                }
                let canceled = case >= 3;
                assert_eq!(app.sound_playing, !canceled);
                if !canceled {
                    // The completion must also unblock the next queued sound.
                    app.sound_queue.push_back("second.wav".into());
                }
                let mut tasks = VecDeque::from([tick]);
                let mut completions = 0;
                while let Some(task) = tasks.pop_front() {
                    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                        continue;
                    };
                    while let Some(action) =
                        tokio::time::timeout(Duration::from_secs(2), stream.next())
                            .await
                            .expect("headless task stalled")
                    {
                        if let iced_runtime::Action::Output(message) = action {
                            if let Message::SoundFinished(_, result) = &message {
                                assert!(result.is_ok());
                                completions += 1;
                            }
                            tasks.push_back(app.update(message));
                        }
                    }
                }
                assert_eq!(
                    completions,
                    if canceled { 0 } else { 2 },
                    "receipt failure={receipt_failure}, tray case={case}"
                );
                assert!(!app.sound_playing);
                assert!(app.sound_task.is_none());
                assert!(app.sound_queue.is_empty());
                assert!(app.sound_warning.is_none());
                if canceled {
                    assert_ne!(app.sound_epoch, epoch);
                    let _ = app.update(Message::SoundFinished(epoch, Err("stale".into())));
                    assert!(!app.sound_playing);
                    assert!(app.sound_warning.is_none());
                }
                drop((app, writer));
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn resource_snapshot_failure_defers_feed_effects_and_cache_ack_until_commit_retry() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("snapshot-retry");
        let mut second = 4;
        let request = next_branch(&mut app, &mut second);
        let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
        second = 65;
        let request = next_branch(&mut app, &mut second);
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("CREATE TRIGGER fail_snapshot BEFORE INSERT ON resource_committed_snapshots BEGIN SELECT RAISE(FAIL,'snapshot unavailable'); END;").unwrap();
        let _ = native_reply(&mut app, request, 200, changed_branches());
        assert!(app.resource_receipts.is_empty());
        assert_eq!(app.pending_resources.len(), 1);
        assert_eq!(archive_count(&path, "resource_observation_history"), 0);
        assert!(app.data.events.is_empty());
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        assert_eq!(app.poll_github().units(), 0);
        let saved_snapshot = app.pending_resources[0].snapshot.clone();
        let _ = app.update(Message::Tick);
        assert_eq!(
            app.pending_resources[0].snapshot.token,
            saved_snapshot.token
        );
        writer.execute_batch("DROP TRIGGER fail_snapshot").unwrap();
        app.archive_retry_due = None;
        let _ = app.update(Message::Tick);
        assert!(app.pending_resources.is_empty());
        assert_eq!(archive_count(&path, "resource_observation_history"), 1);
        assert_eq!(app.arrivals.len(), 1);
        assert!(app.sound_playing);
        // Replaying an already committed transaction must never repeat the effects.
        let receipt_count = archive_count(&path, "resource_receipts");
        let _ = app.update(Message::Tick);
        assert_eq!(archive_count(&path, "resource_receipts"), receipt_count);
        assert_eq!(app.arrivals.len(), 1);
        app.stop_sounds();
        app.arrivals.clear();
        app.pending_resources.push_back(PendingResource {
            snapshot: saved_snapshot,
            epoch: app.github_epoch,
            canceled: false,
        });
        assert_eq!(app.flush_resource_snapshots().units(), 0);
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        assert_eq!(archive_count(&path, "resource_observation_history"), 1);
        drop((app, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resource_malformed_error_and_stale_raw_receipts_survive_without_effects() {
        for (status, body) in [
            (200, b" {not json}\n".to_vec()),
            (503, b"upstream failed\n".to_vec()),
            (200, changed_branches()),
        ] {
            let (mut app, path) = resource_app("raw-resource");
            let mut second = 4;
            let request = next_branch(&mut app, &mut second);
            let epoch = app.github_epoch;
            if status == 200 && body == changed_branches() {
                let _ = app.update(Message::ActivityEnabled(false));
                let _ = app.update(Message::ActivityEnabled(true));
            }
            let _ = app.update(Message::GithubReply {
                epoch,
                request,
                result: Ok(Response {
                    status,
                    headers: Default::default(),
                    body: body.clone(),
                }),
            });
            let writer = rusqlite::Connection::open(&path).unwrap();
            let saved: Vec<u8> = writer
                .query_row("SELECT body FROM resource_receipts", [], |r| r.get(0))
                .unwrap();
            assert_eq!(saved, body);
            assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            assert!(app.data.events.is_empty());
            drop((app, writer));
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn discarded_resource_replies_keep_transport_deadlines_across_resume_and_refresh() {
        for gate in 0..4 {
            for budget in 0..3 {
                let (mut app, path) = resource_app("discarded-resource-budget");
                let mut second = 4;
                let request = next_branch(&mut app, &mut second);
                let epoch = app.github_epoch;
                match gate {
                    0 => {
                        let _ = app.update(Message::ActivityEnabled(false));
                    }
                    1 => {
                        let _ = app.update(Message::LiveGithub(false));
                    }
                    // Also exercise a same-epoch reply while master/source is off.
                    2 => app.preferences.activity_enabled = false,
                    _ => app.preferences.live_github = false,
                }
                let now = Clock::now();
                let (status, headers) = match budget {
                    0 => (200, [("retry-after".into(), "600".into())].into()),
                    1 => (429, [("retry-after".into(), "600".into())].into()),
                    _ => (
                        200,
                        [
                            ("x-ratelimit-remaining".into(), "0".into()),
                            (
                                "x-ratelimit-reset".into(),
                                (now.wall
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap()
                                    .as_secs()
                                    + 600)
                                    .to_string(),
                            ),
                        ]
                        .into(),
                    ),
                };
                let bytes = changed_branches();
                let before: Vec<_> = app
                    .data
                    .events
                    .iter()
                    .map(|e| e.event.id().to_owned())
                    .collect();
                let effects = app.update(Message::GithubReply {
                    epoch,
                    request,
                    result: Ok(Response {
                        status,
                        headers,
                        body: bytes.clone(),
                    }),
                });
                assert_eq!(effects.units(), 0);
                assert_eq!(
                    app.data
                        .events
                        .iter()
                        .map(|e| e.event.id().to_owned())
                        .collect::<Vec<_>>(),
                    before
                );
                assert!(app.arrivals.is_empty());
                assert!(!app.sound_playing);
                assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
                let saved: Vec<u8> = rusqlite::Connection::open(&path)
                    .unwrap()
                    .query_row("SELECT body FROM resource_receipts", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(saved, bytes);
                let resumed = if gate % 2 == 0 {
                    app.update(Message::ActivityEnabled(true))
                } else {
                    app.update(Message::LiveGithub(true))
                };
                assert_eq!(resumed.units(), 0);
                assert!(app.github_task.is_none());
                let _ = app.update(Message::RefreshGithub);
                app.refresh_due = Some(Instant::now());
                let _ = app.update(Message::Tick);
                assert!(app.github_task.is_none());
                assert_eq!(app.poll_github().units(), 0);
                assert!(
                    app.github
                        .next_request(
                            &app.preferences.github,
                            app.preferences.poll_interval,
                            Clock {
                                monotonic: now.monotonic + Duration::from_secs(590),
                                wall: now.wall + Duration::from_secs(590)
                            },
                        )
                        .is_none(),
                    "gate {gate}, budget {budget}"
                );
                assert!(
                    app.github
                        .next_request(
                            &app.preferences.github,
                            app.preferences.poll_interval,
                            Clock {
                                monotonic: now.monotonic + Duration::from_secs(602),
                                wall: now.wall + Duration::from_secs(602)
                            },
                        )
                        .is_some(),
                    "deadline should expire: gate {gate}, budget {budget}"
                );
                drop((effects, resumed, app));
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn discarded_old_epoch_reply_preserves_newer_task_and_pending_request() {
        let (mut app, path) = resource_app("discarded-newer-task");
        let mut second = 4;
        let old = next_branch(&mut app, &mut second);
        let epoch = app.github_epoch;
        let _ = app.update(Message::ActivityEnabled(false));
        let _ = app.update(Message::ActivityEnabled(true));
        let newer = native_request(&mut app, 20);
        // Keep the worker unpolled: model its live handle without network IO.
        let (newer_task, handle) =
            Task::perform(std::future::pending::<()>(), |_| Message::Tick).abortable();
        app.github_task = Some(handle);
        let pending_before = app.github.debug_summary(Clock::now());
        let _ = app.update(Message::GithubReply {
            epoch,
            request: old,
            result: Ok(Response {
                status: 429,
                headers: [("retry-after".into(), "600".into())].into(),
                body: b"late quota response\n".to_vec(),
            }),
        });
        assert!(app.github_task.is_some());
        // Budget diagnostics change; the active transport identity must not.
        let inflight = |summary: &str| {
            summary
                .lines()
                .find(|line| line.starts_with("inflight:"))
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            inflight(&app.github.debug_summary(Clock::now())),
            inflight(&pending_before)
        );
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        assert_eq!(archive_count(&path, "resource_receipts"), 1);
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
        let (_, kind) = newer.resource_context().unwrap();
        let _ = native_reply(&mut app, newer, 200, native_body(kind));
        assert!(app.github_task.is_none());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 1);
        drop((newer_task, app));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pending_resource_commit_after_unwatch_pause_or_source_change_is_quiet_and_retained() {
        use gh_ticker::sources::github::resources::ResourceKind;
        for gate in 0..4 {
            let (mut app, path) = resource_app("canceled-resource-commit");
            let mut second = 4;
            let request = next_branch(&mut app, &mut second);
            let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
            second = 65;
            let request = next_branch(&mut app, &mut second);
            let writer = rusqlite::Connection::open(&path).unwrap();
            writer.execute_batch("CREATE TRIGGER fail_snapshot BEFORE INSERT ON resource_committed_snapshots BEGIN SELECT RAISE(FAIL,'snapshot unavailable'); END;").unwrap();
            let _ = native_reply(&mut app, request, 200, changed_branches());
            assert_eq!(app.pending_resources.len(), 1);
            for enabled in [false, true] {
                let _ = app.update(match gate {
                    0 => Message::RepositoryWatch(201, enabled),
                    1 => Message::OwnerParticipation("sample-org".into(), enabled),
                    2 => Message::ActivityEnabled(enabled),
                    _ => Message::LiveGithub(enabled),
                });
            }
            assert_eq!(app.pending_resources.len(), 1);
            writer.execute_batch("DROP TRIGGER fail_snapshot").unwrap();
            app.archive_retry_due = None;
            let _ = app.update(Message::Tick);
            assert!(app.pending_resources.is_empty());
            assert_eq!(archive_count(&path, "resource_observation_history"), 1);
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            assert!(
                !app.data
                    .events
                    .iter()
                    .any(|e| matches!(e.event, ActivityRecord::Resource(_)))
            );
            drop((app, writer));
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn production_supplementary_events_are_raw_only_even_after_restart_and_legacy_rows_remain() {
        let (mut app, path) = resource_app("supplementary-resource");
        let raw = history_events(1);
        app.event_archive
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .append("github", "live", &raw)
            .unwrap();
        app.refresh_first_page();
        assert_eq!(app.data.events.len(), 1);
        let request = native_request(&mut app, 905);
        assert!(request.is_event_feed());
        let mut supplementary = raw[0].clone();
        supplementary["id"] = serde_json::json!("supplementary-only");
        let _ = native_reply(
            &mut app,
            request,
            200,
            serde_json::to_vec(&vec![supplementary.clone()]).unwrap(),
        );
        assert_eq!(app.data.events.len(), 1);
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        assert_eq!(
            app.event_archive
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .recent("github", "supplementary-live", 10)
                .unwrap(),
            vec![supplementary]
        );
        drop(app);
        let archive = Arc::new(Mutex::new(EventArchive::open(&path).unwrap()));
        let (restored, _) = App::boot(Preferences::default(), None, None, Some(archive));
        assert_eq!(restored.data.events.len(), 1);
        assert_eq!(restored.data.events[0].origin, EventOrigin::Live);
        assert_eq!(restored.data.events[0].event.raw(), &raw[0]);
        drop(restored);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn production_unwatch_rewatch_latches_raw_resource_reply_before_acceptance() {
        use gh_ticker::sources::github::resources::ResourceKind;
        for gate in 0..4 {
            let (mut app, path) = resource_app("resource-inflight-gate");
            let mut second = 4;
            let request = next_branch(&mut app, &mut second);
            for enabled in [false, true] {
                let _ = app.update(match gate {
                    0 => Message::RepositoryWatch(201, enabled),
                    1 => Message::OwnerWatch("sample-org".into(), enabled),
                    2 => Message::RepositoryParticipation(201, enabled),
                    _ => Message::OwnerParticipation("sample-org".into(), enabled),
                });
            }
            let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
            assert_eq!(archive_count(&path, "resource_receipts"), 1);
            assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
            assert!(app.data.events.is_empty());
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            drop(app);
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn source_switch_during_receipt_failure_retains_old_scope_bytes_until_quiet_retry() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut app, path) = resource_app("resource-stale-receipt-retry");
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON resource_receipts BEGIN SELECT RAISE(FAIL,'receipt unavailable'); END;").unwrap();
        let mut second = 4;
        let request = next_branch(&mut app, &mut second);
        let bytes = native_body(ResourceKind::Branches);
        let _ = native_reply(&mut app, request, 200, bytes.clone());
        let _ = app.update(Message::LiveGithub(false));
        let _ = app.update(Message::LiveGithub(true));
        assert_eq!(app.resource_receipts.len(), 1);
        assert_eq!(app.pending_replies.len(), 1);
        assert_eq!(app.poll_github().units(), 0);
        writer.execute_batch("DROP TRIGGER fail_receipt").unwrap();
        app.archive_retry_due = None;
        let _ = app.update(Message::Tick);
        assert!(app.resource_receipts.is_empty());
        assert!(app.pending_replies.is_empty());
        assert_eq!(archive_count(&path, "resource_committed_snapshots"), 0);
        let json: String = writer
            .query_row("SELECT receipt_json FROM resource_receipts", [], |r| {
                r.get(0)
            })
            .unwrap();
        let receipt: ResourceReceipt = serde_json::from_str(&json).unwrap();
        assert_eq!(receipt.body, bytes);
        assert_eq!(receipt.scope.account_id, 101);
        assert_eq!(receipt.scope.repository_name, "sample-org/widget-api");
        assert!(app.data.events.is_empty());
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        drop((app, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn actual_boot_uses_resource_plan_and_restart_rebaselines_without_effects() {
        use gh_ticker::sources::github::resources::ResourceKind;
        let (mut original, path) = resource_app("resource-restart");
        let mut second = 4;
        let request = next_branch(&mut original, &mut second);
        let _ = native_reply(
            &mut original,
            request,
            200,
            native_body(ResourceKind::Branches),
        );
        second = 65;
        let request = next_branch(&mut original, &mut second);
        let _ = native_reply(&mut original, request, 200, changed_branches());
        let original_id = original.data.events[0].event.id().to_owned();
        drop(original);
        // Actual production boot must gate dispatch if its mandatory archive is absent.
        let (mut app, task) = App::boot(Preferences::default(), None, None, None);
        assert_eq!(task.units(), 0);
        assert_eq!(app.poll_github().units(), 0);
        app.event_archive = Some(Arc::new(Mutex::new(EventArchive::open(&path).unwrap())));
        app.restore_events();
        assert!(
            app.data.events.is_empty(),
            "no account means legacy-only history"
        );
        let account = native_request(&mut app, 0);
        let _ = native_reply(
            &mut app,
            account,
            200,
            br#"{"id":101,"login":"sample-alex"}"#.to_vec(),
        );
        assert_eq!(app.data.events.len(), 1);
        assert_eq!(app.data.events[0].event.id(), original_id);
        let catalog = native_request(&mut app, 2);
        let _ = native_reply(
            &mut app,
            catalog,
            200,
            br#"[{"id":201,"full_name":"sample-org/widget-api"}]"#.to_vec(),
        );
        second = 4;
        let request = next_branch(&mut app, &mut second);
        assert!(
            request.resource_context().is_some(),
            "actual App::boot must use for_app"
        );
        assert!(
            request.etag.is_none(),
            "restart cannot reuse an in-memory conditional cache"
        );
        let _ = native_reply(&mut app, request, 200, native_body(ResourceKind::Branches));
        assert_eq!(archive_count(&path, "resource_observation_history"), 1);
        assert_eq!(app.data.events.len(), 1);
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mixed_history_is_account_scoped_and_mock_mode_never_loads_resource_rows() {
        use gh_ticker::sources::github::resources::{self, ResourceKind, ResourceScope};
        let (mut app, path) = resource_app("resource-account");
        // Two accounts share the same numeric repository ID and native keys.
        for account_id in [101, 202] {
            let mut snapshot = ResourceSnapshot {
                token: format!("account-{account_id}-baseline"),
                scope: ResourceScope::new("github.com", account_id, 201, "sample-org/widget-api")
                    .unwrap(),
                kind: ResourceKind::Branches,
                observed_at: "2026-01-01T00:00:00Z".into(),
                records: resources::parse(
                    ResourceKind::Branches,
                    &native_body(ResourceKind::Branches),
                )
                .unwrap(),
                baseline: true,
            };
            let archive = app.event_archive.as_ref().unwrap();
            archive
                .lock()
                .unwrap()
                .commit_resource_snapshot(&snapshot)
                .unwrap();
            snapshot.token = format!("account-{account_id}-changed");
            snapshot.baseline = false;
            snapshot.observed_at = "2026-01-01T00:01:00Z".into();
            snapshot.records =
                resources::parse(ResourceKind::Branches, &changed_branches()).unwrap();
            archive
                .lock()
                .unwrap()
                .commit_resource_snapshot(&snapshot)
                .unwrap();
        }
        app.refresh_first_page();
        let resource_accounts = |feed: &Feed| {
            feed.events
                .iter()
                .filter_map(|e| match &e.event {
                    ActivityRecord::Resource(r) => Some(r.scope.account_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(resource_accounts(&app.data), [101]);
        assert_eq!(resource_accounts(app.display_feed()), [101]);
        app.github.refresh();
        let request = native_request(&mut app, 10);
        let _ = native_reply(
            &mut app,
            request,
            200,
            br#"{"id":202,"login":"other"}"#.to_vec(),
        );
        assert_eq!(resource_accounts(&app.data), [202]);
        assert_eq!(resource_accounts(app.display_feed()), [202]);
        // Explicit reload and navigation also carry the active account, never None/all.
        assert!(app.load_history(None, Vec::new()));
        assert_eq!(resource_accounts(app.display_feed()), [202]);
        let _ = app.update(Message::LiveGithub(false));
        assert!(resource_accounts(&app.data).is_empty());
        assert!(resource_accounts(app.display_feed()).is_empty());
        assert!(app.arrivals.is_empty());
        assert!(!app.sound_playing);
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn contextual_queries_restore_independently_without_changing_control_values() {
        let mut app = app();
        let _ = app.update(Message::Filter("session".into()));
        let _ = app.update(Message::Subscriptions);
        let _ = app.update(Message::SubscriptionQuery("iced".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::Types));
        let _ = app.update(Message::SubscriptionQuery("Push".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::People));
        let _ = app.update(Message::SubscriptionQuery("sample".into()));
        let _ = app.update(Message::Settings);
        app.preferences.sounds.enabled = true;
        app.preferences.sounds.global = Some("custom.aiff".into());
        app.preferences.sounds.mode = SoundMode::PerEventType;
        app.preferences
            .sounds
            .per_type
            .insert("PushEvent".into(), "push.wav".into());
        app.preferences.poll_interval = *PollInterval::OPTIONS.last().unwrap();
        let controls = app.preferences.clone();
        let events = app.data.events.len();
        let epoch = app.github_epoch;
        for query in ["sound", "no such setting", "", "  MINIMUM interval "] {
            let _ = app.update(Message::SettingsQuery(query.into()));
            assert_eq!(app.preferences, controls);
            assert_eq!(app.data.events.len(), events);
            assert_eq!(app.github_epoch, epoch);
        }
        let _ = app.update(Message::Back);
        assert_eq!(app.query, "session");
        let _ = app.update(Message::Subscriptions);
        assert_eq!(app.subscription_query, "sample");
        let _ = app.update(Message::OpenTab(SubscriptionTab::Repositories));
        assert_eq!(app.subscription_query, "iced");
        let _ = app.update(Message::OpenTab(SubscriptionTab::Types));
        assert_eq!(app.subscription_query, "Push");
        let _ = app.update(Message::Settings);
        assert_eq!(app.settings_query, "  MINIMUM interval ");
        let restarted = App::new(app.preferences.clone(), None, None);
        assert_eq!(restarted.page, Page::Activity);
        assert!(restarted.query.is_empty());
        assert!(restarted.settings_query.is_empty());
        assert_eq!(restarted.subscription_query, "Push");
        assert_eq!(restarted.preferences.github, controls.github);
        assert_eq!(restarted.preferences.sounds, controls.sounds);
    }

    #[test]
    fn inline_navigation_does_not_cancel_collection_or_sound_playback() {
        let mut app = app();
        app.preferences.live_github = true;
        app.preferences.sounds.enabled = true;
        app.sound_playing = true;
        app.sound_epoch = 42;
        app.sound_queue.push_back("queued.wav".into());
        let epoch = app.github_epoch;
        let data = app.data.events.len();
        let preferences = app.preferences.clone();
        for message in [
            Message::Subscriptions,
            Message::Settings,
            Message::ToggleCollapsed,
            Message::ToggleCollapsed,
            Message::Back,
        ] {
            let _ = app.update(message);
            assert_eq!(app.github_epoch, epoch);
            assert_eq!(app.sound_epoch, 42);
            assert!(app.sound_playing);
            assert_eq!(
                app.sound_queue,
                VecDeque::from([PathBuf::from("queued.wav")])
            );
            assert_eq!(app.data.events.len(), data);
            assert_eq!(app.preferences.github, preferences.github);
            assert_eq!(app.preferences.sounds, preferences.sounds);
            assert_eq!(
                app.preferences.activity_enabled,
                preferences.activity_enabled
            );
            assert_eq!(app.preferences.live_github, preferences.live_github);
            assert_eq!(app.preferences.poll_interval, preferences.poll_interval);
        }
    }

    #[test]
    fn stale_settings_measurements_cannot_scroll_another_query_or_page() {
        let mut app = app();
        let _ = app.update(Message::Settings);
        let _ = app.update(Message::SettingsQuery("sound".into()));
        let measured = settings_search::Measurement {
            query: "old".into(),
            count: 2,
            offset: Some(300.0),
        };
        let _ = app.update(Message::SettingsSearchMeasured(measured));
        assert_eq!(app.settings_match_count, None);
        let _ = app.update(Message::SettingsSearchMeasured(
            settings_search::Measurement {
                query: "sound".into(),
                count: 3,
                offset: Some(300.0),
            },
        ));
        assert_eq!(app.settings_match_count, Some(3));
        let _ = app.update(Message::SettingsQuery("not found".into()));
        let _ = app.update(Message::SettingsSearchMeasured(
            settings_search::Measurement {
                query: "not found".into(),
                count: 0,
                offset: None,
            },
        ));
        assert_eq!(app.settings_match_count, Some(0));
        let _ = app.update(Message::SettingsQuery(String::new()));
        assert_eq!(app.settings_match_count, None);
        let _ = app.update(Message::Back);
        let _ = app.update(Message::SettingsSearchMeasured(
            settings_search::Measurement {
                query: "".into(),
                count: 100,
                offset: Some(400.0),
            },
        ));
        assert_eq!(app.settings_match_count, None);
    }

    #[test]
    fn conditional_settings_controls_invalidate_zero_matches_then_accept_remeasurement() {
        for (query, change) in [
            ("PushEvent", Message::SoundMode(SoundMode::PerEventType)),
            ("Minimum interval", Message::LiveGithub(true)),
        ] {
            let mut app = app();
            let _ = app.update(Message::Settings);
            let _ = app.update(Message::SettingsQuery(query.into()));
            let measure = |count, offset| {
                Message::SettingsSearchMeasured(settings_search::Measurement {
                    query: query.into(),
                    count,
                    offset,
                })
            };
            let _ = app.update(measure(0, None));
            assert_eq!(app.settings_match_count, Some(0));
            let before = app.preferences.clone();
            let task = app.update(change.clone());
            assert!(task.units() > 0, "must schedule remeasurement");
            assert_eq!(app.settings_match_count, None);
            assert_eq!(app.settings_query, query);
            let mut expected = before;
            match change {
                Message::SoundMode(mode) => expected.sounds.mode = mode,
                Message::LiveGithub(enabled) => expected.live_github = enabled,
                _ => unreachable!(),
            }
            assert_eq!(app.preferences, expected);
            let scroll = app.update(measure(1, Some(300.0)));
            assert_eq!(app.settings_match_count, Some(1));
            assert!(scroll.units() > 0, "must scroll to newly visible match");
        }
        let mut app = app();
        app.settings_query = "PushEvent".into();
        app.settings_match_count = Some(0);
        assert_eq!(app.refresh_settings_search().units(), 0);
        assert_eq!(app.settings_match_count, Some(0));
        app.page = Page::Settings;
        app.preferences.collapsed = true;
        assert_eq!(app.refresh_settings_search().units(), 0);
        app.preferences.collapsed = false;
        app.settings_query = "  ".into();
        assert_eq!(app.refresh_settings_search().units(), 0);
    }

    #[test]
    fn accepted_github_replies_refresh_search_only_for_new_sound_kinds() {
        for known_kind in [false, true] {
            let mut app = App::new(Preferences::default(), None, None);
            // This regression deliberately exercises the legacy Events-only protocol.
            app.github = LiveState::new(Clock::now());
            app.supplementary_events = false;
            app.page = Page::Settings;
            app.preferences.sounds.mode = SoundMode::PerEventType;
            let kind = if known_kind {
                "PushEvent"
            } else {
                "FutureEvent"
            };
            app.settings_query = kind.into();
            let response = |body| Response {
                status: 200,
                headers: Default::default(),
                body: serde_json::to_vec(&body).unwrap(),
            };
            let mut now = Clock::now();
            for body in [
                serde_json::json!({"id":101,"login":"sample-alex"}),
                serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            ] {
                let request = app
                    .github
                    .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                    .unwrap();
                assert!(
                    app.github
                        .finish(request, Ok(response(body)), &mut app.data, now)
                );
                now.monotonic += Duration::from_secs(1);
                now.wall += Duration::from_secs(1);
            }
            app.settings_match_count = Some(0);
            let before = app.preferences.clone();
            let mut raw: serde_json::Value =
                serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
                    .unwrap();
            raw["type"] = serde_json::json!(kind);
            let request = app
                .github
                .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                .unwrap();
            assert!(request.is_event_feed());
            let _ = app.update(Message::GithubReply {
                epoch: app.github_epoch,
                request,
                result: Ok(response(serde_json::json!([raw]))),
            });
            assert!(app.data.event_types().contains(&kind.to_owned()));
            assert_eq!(
                app.settings_match_count,
                if known_kind { Some(0) } else { None }
            );
            assert_eq!(app.preferences.sounds, before.sounds);
            assert_eq!(app.preferences.poll_interval, before.poll_interval);
            assert_eq!(app.settings_query, kind);
        }
    }

    #[test]
    fn filter_actions_are_ephemeral_and_close_after_selection_or_navigation() {
        let mut app = app();
        let _ = app.update(Message::Subscriptions);
        let before = app.preferences.github.clone();
        for navigation in [
            Message::Settings,
            Message::Back,
            Message::Subscriptions,
            Message::OpenTab(SubscriptionTab::Types),
            Message::ToggleCollapsed,
        ] {
            let _ = app.update(Message::Subscriptions);
            let _ = app.update(Message::ToggleFilterActions);
            assert!(app.filter_actions_open);
            let _ = app.update(navigation);
            assert!(!app.filter_actions_open);
            assert_eq!(app.preferences.github, before);
        }
        let _ = app.update(Message::Subscriptions);
        let _ = app.update(Message::ToggleFilterActions);
        let _ = app.update(Message::ToggleFilterActions);
        assert!(!app.filter_actions_open);
        let _ = app.update(Message::ToggleFilterActions);
        let _ = app.update(Message::FilterAction(FilterAction::ShowDisabled(true)));
        assert!(!app.filter_actions_open);
        assert!(app.show_disabled);
        assert_eq!(app.preferences.github, before);
    }

    #[test]
    fn tiny_monitors_bound_each_page_and_native_minimum_without_saving_clamps() {
        let mut app = app();
        let before = app.preferences.clone();
        for screen in [Size::new(250.0, 120.0), Size::new(100.0, 30.0)] {
            let _ = app.update(Message::Monitor(Some(screen)));
            for page in [Page::Activity, Page::Subscriptions, Page::Settings] {
                let _ = app.select_page(page);
                assert!(app.target_size().width <= screen.width);
                assert!(app.target_size().height <= screen.height);
                assert!(app.minimum_size().width <= screen.width);
                assert!(app.minimum_size().height <= screen.height);
                let _ = app.update(Message::ToggleCollapsed);
                assert!(app.target_size().height <= screen.height);
                assert!(app.minimum_size().height <= screen.height);
            }
        }
        assert_eq!(app.preferences.window, before.window);
        assert_eq!(app.preferences.settings_window, before.settings_window);
        let _ = app.update(Message::Monitor(Some(Size::new(1920.0, 1080.0))));
        let _ = app.update(Message::Settings);
        assert_eq!(app.target_size(), Size::new(840.0, 640.0));
        let _ = app.update(Message::Back);
        assert_eq!(app.target_size(), Size::new(420.0, HEIGHT));
    }

    #[test]
    fn collapsed_bar_only_notices_new_activity_for_ten_seconds_without_history_fallback() {
        let mut app = app();
        app.preferences.collapsed = true;
        assert!(
            app.collapsed_event_label().is_empty(),
            "loaded mocks are not arrivals"
        );
        assert_eq!(app.title(window::Id::unique()), "GH Ticker");
        app.preferences.live_github = true;
        app.data = Feed::default();
        app.data.ingest(
            (0..3)
                .map(|i| arrival_test_event(i, if i == 0 { 2 } else { 1 }))
                .collect(),
            EventOrigin::Live,
        );
        assert!(
            app.collapsed_event_label().is_empty(),
            "loaded history is not arrival evidence"
        );
        // An older selected history page must neither supply nor hide new notices.
        let mut older = Feed::default();
        older.ingest(vec![arrival_test_event(0, 2)], EventOrigin::Live);
        app.history = Some(History {
            feed: older,
            before: Some(MixedHistoryCursor {
                sort_at: "2026-01-01T00:00:00Z".into(),
                stable_key: "event:event-0".into(),
            }),
            next: None,
            previous: Vec::new(),
        });
        let now = Instant::now();
        app.animate_resource_arrivals_at(
            &["event-0".to_owned(), "event-1".to_owned()]
                .into_iter()
                .collect(),
            now,
        );
        assert_eq!(
            app.collapsed_notice.as_ref().unwrap().0,
            "event-1",
            "only exact new IDs, not newer history"
        );
        let expected = app
            .data
            .events
            .iter()
            .find(|e| e.event.id() == "event-1")
            .unwrap()
            .event
            .title();
        app.prune_arrivals(now + Duration::from_secs(2));
        assert_eq!(
            app.collapsed_event_label_at(now + Duration::from_millis(9999)),
            expected
        );
        assert!(
            app.collapsed_event_label_at(now + Duration::from_secs(10))
                .is_empty()
        );
        app.animate_resource_arrivals_at(
            &["event-2".to_owned()].into_iter().collect(),
            now + Duration::from_secs(5),
        );
        assert_eq!(app.collapsed_notice.as_ref().unwrap().0, "event-2");
        app.prune_arrivals(now + Duration::from_secs(11));
        assert!(
            !app.collapsed_event_label_at(now + Duration::from_secs(14))
                .is_empty(),
            "new arrival resets deadline independently of reveal pruning"
        );
        app.query = "no-such-event-title-or-person".into();
        assert!(
            app.collapsed_event_label_at(now + Duration::from_secs(14))
                .is_empty()
        );
        app.query.clear();
        app.preferences.github.set_repository(1, false);
        assert!(
            app.collapsed_event_label_at(now + Duration::from_secs(14))
                .is_empty(),
            "hidden notice never substitutes an older row"
        );
        app.preferences.github.set_repository(1, true);
        assert!(
            app.collapsed_event_label_at(now + Duration::from_secs(15))
                .is_empty()
        );
        app.prune_arrivals(now + Duration::from_secs(15));
        assert!(app.collapsed_notice.is_none());
        assert_eq!(app.title(window::Id::unique()), "GH Ticker");
        app.animate_resource_arrivals_at(&["event-2".to_owned()].into_iter().collect(), now);
        let _ = app.update(Message::ActivityEnabled(false));
        assert!(app.collapsed_notice.is_none());
        assert!(app.collapsed_event_label_at(now).is_empty());
    }

    #[test]
    fn sound_assignments_and_modes_survive_preferences_round_trip() {
        let mut app = app();
        app.assign_sound(SoundTarget::All, Some("global.wav".into()));
        app.assign_sound(
            SoundTarget::Kind("PushEvent".into()),
            Some("push.wav".into()),
        );
        let _ = app.update(Message::SoundEnabled(true));
        for mode in [SoundMode::AllEvents, SoundMode::PerEventType] {
            let _ = app.update(Message::SoundMode(mode));
            let preferences: Preferences =
                serde_json::from_slice(&serde_json::to_vec(&app.preferences).unwrap()).unwrap();
            assert_eq!(preferences.sounds, app.preferences.sounds);
            assert_eq!(preferences.sounds.mode, mode);
            assert!(preferences.sounds.enabled);
            assert_eq!(preferences.sounds.global, Some("global.wav".into()));
            assert_eq!(
                preferences.sounds.per_type["PushEvent"],
                PathBuf::from("push.wav")
            );
        }
        app.assign_sound(SoundTarget::Kind("PushEvent".into()), None);
        assert!(app.save_due.is_some());
        assert!(app.preferences.sounds.per_type.is_empty());
        assert_eq!(app.preferences.sounds.global, Some("global.wav".into()));
        app.assign_sound(SoundTarget::All, None);
        assert!(app.preferences.sounds.global.is_none());
    }

    #[test]
    fn sound_global_burst_coalesces_multiple_new_ids_into_one_task() {
        let mut app = app();
        app.preferences.sounds.enabled = true;
        app.assign_sound(SoundTarget::All, Some("global.wav".into()));
        let ids = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        assert_eq!(app.data.events.len(), 25);
        let task = app.enqueue_event_sounds(&ids);
        assert_eq!(task.units(), 1);
        assert!(app.sound_playing);
        assert!(app.sound_task.is_some());
        assert!(app.sound_queue.is_empty());
        let epoch = app.sound_epoch;
        assert_eq!(app.update(Message::SoundFinished(epoch, Ok(()))).units(), 0);
        assert!(!app.sound_playing);
        assert!(app.sound_task.is_none());
    }

    #[test]
    fn sound_per_type_respects_filters_unassigned_types_and_new_ids() {
        let mut app = app();
        app.preferences.sounds.enabled = true;
        app.preferences.sounds.mode = SoundMode::PerEventType;
        app.assign_sound(SoundTarget::All, Some("not-a-fallback.wav".into()));
        let kind = app.data.events[0].event.kind().to_owned();
        let ids = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        assert_eq!(app.enqueue_event_sounds(&ids).units(), 0);
        app.assign_sound(SoundTarget::Kind(kind.clone()), Some("kind.wav".into()));
        assert_eq!(app.enqueue_event_sounds(&Default::default()).units(), 0);
        let _ = app.update(Message::EventType(kind.clone(), false));
        assert_eq!(app.enqueue_event_sounds(&ids).units(), 0);
        assert!(!app.sound_playing);
        assert!(app.sound_queue.is_empty());
        let _ = app.update(Message::EventType(kind, true));
        assert_eq!(app.enqueue_event_sounds(&ids).units(), 1);
        assert!(app.sound_queue.is_empty());
    }

    #[test]
    fn sound_queue_caps_at_eight_and_deduplicates_burst_paths() {
        let mut app = app();
        app.preferences.sounds.enabled = true;
        app.preferences.sounds.mode = SoundMode::PerEventType;
        let kind = app.data.events[0].event.kind().to_owned();
        app.assign_sound(SoundTarget::Kind(kind.clone()), Some("preview.wav".into()));
        let ids = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        // Hold the first playback task without polling it while further bursts arrive.
        let preview = app.update(Message::PreviewSound(SoundTarget::Kind(kind.clone())));
        assert_eq!(preview.units(), 1);
        for index in 0..10 {
            app.preferences
                .sounds
                .per_type
                .insert(kind.clone(), format!("{index}.wav").into());
            assert_eq!(app.enqueue_event_sounds(&ids).units(), 0);
            assert_eq!(app.sound_queue.len(), (index + 1).min(8));
            let queued = app.sound_queue.clone();
            assert_eq!(app.enqueue_event_sounds(&ids).units(), 0);
            assert_eq!(app.sound_queue, queued);
        }
        assert_eq!(
            app.sound_queue,
            (0..8)
                .map(|index| PathBuf::from(format!("{index}.wav")))
                .collect::<VecDeque<_>>()
        );
    }

    #[test]
    fn sound_disabling_clears_queue_and_stale_completion_cannot_finish_preview() {
        let mut app = app();
        app.preferences.sounds.enabled = true;
        app.assign_sound(SoundTarget::All, Some("global.wav".into()));
        let ids = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        let playing = app.enqueue_event_sounds(&ids);
        let old_epoch = app.sound_epoch;
        let handle = app.sound_task.as_ref().unwrap().clone();
        assert!(!handle.is_aborted());
        let _ = app.enqueue_event_sounds(&ids);
        assert!(!app.sound_queue.is_empty());
        let _ = app.update(Message::SoundEnabled(false));
        assert!(handle.is_aborted());
        assert!(!app.sound_playing);
        assert!(app.sound_task.is_none());
        assert!(app.sound_queue.is_empty());
        assert_ne!(app.sound_epoch, old_epoch);
        assert_eq!(app.enqueue_event_sounds(&ids).units(), 0);
        let preview = app.update(Message::PreviewSound(SoundTarget::All));
        assert_eq!(preview.units(), 1);
        let preview_epoch = app.sound_epoch;
        for result in [Ok(()), Err("stale failure".into())] {
            assert_eq!(
                app.update(Message::SoundFinished(old_epoch, result))
                    .units(),
                0
            );
            assert!(app.sound_playing);
            assert!(app.sound_task.is_some());
            assert_eq!(app.sound_epoch, preview_epoch);
            assert!(app.sound_warning.is_none());
        }
        assert_eq!(
            app.update(Message::SoundFinished(preview_epoch, Ok(())))
                .units(),
            0
        );
        assert!(!app.sound_playing);
        assert!(app.sound_task.is_none());
        drop((playing, preview));
    }

    #[test]
    fn sound_startup_and_history_load_never_queue_playback() {
        let mut preferences = app().preferences;
        preferences.sounds.enabled = true;
        preferences.sounds.global = Some("global.wav".into());
        let mock = App::new(preferences.clone(), None, None);
        assert_eq!(mock.data.events.len(), 25);
        assert!(!mock.sound_playing);
        assert!(mock.sound_queue.is_empty());
        assert!(mock.sound_task.is_none());
        let (path, archive) = test_archive("silent-history");
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(101))
            .unwrap();
        preferences.live_github = true;
        let (mut restored, startup) = App::boot(preferences, None, None, Some(archive));
        assert_eq!(restored.data.events.len(), 100);
        assert!(!restored.sound_playing);
        assert!(restored.sound_queue.is_empty());
        assert!(restored.sound_task.is_none());
        let older = restored.update(Message::OlderEvents);
        assert_eq!(restored.display_feed().events.len(), 1);
        assert!(!restored.sound_playing);
        assert!(restored.sound_queue.is_empty());
        assert!(restored.sound_task.is_none());
        drop((mock, restored, startup, older));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn arrival_queue_includes_all_new_items_not_only_five() {
        let mut app = app();
        let previous = app
            .visible_events()
            .into_iter()
            .take(5)
            .map(|entry| entry.event.id().to_owned())
            .collect();
        let next_id = app.visible_events()[5].event.id().to_owned();
        app.animate_arrivals(&previous);
        assert_eq!(app.arrivals.len(), app.arrival_candidates().len() - 5);
        assert!(app.arrivals.len() > 5);
        assert!(app.arrivals.contains_key(&next_id));
    }

    fn arrival_test_event(second: usize, repo: u64) -> gh_ticker::sources::github::FeedEvent {
        let mut raw = history_events(1).pop().unwrap();
        raw["id"] = serde_json::json!(format!("event-{second}"));
        raw["created_at"] = serde_json::json!(format!("2026-01-01T00:00:{second:02}Z"));
        raw["repo"]["id"] = serde_json::json!(repo);
        gh_ticker::sources::github::FeedEvent::from_value(raw).unwrap()
    }

    #[test]
    fn six_arrivals_reveal_one_at_a_time_oldest_first_but_display_newest_first() {
        let mut app = app();
        app.data = Feed::default();
        app.data.ingest(
            (0..6).map(|i| arrival_test_event(i, 1)).collect(),
            EventOrigin::Live,
        );
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        assert_eq!(app.arrivals.len(), 6);
        for second in 0..6 {
            assert_eq!(
                app.arrivals[&format!("event-{second}")],
                now + arrival::CADENCE * second as u32
            );
            let visible = app.visible_events_at(now + arrival::CADENCE * second as u32);
            assert_eq!(visible.len(), second + 1);
            assert_eq!(visible[0].event.id(), format!("event-{second}"));
            assert_eq!(visible.last().unwrap().event.id(), "event-0");
        }
        app.prune_arrivals(now + Duration::from_millis(950));
        assert_eq!(app.arrivals.len(), 6); // Cadence metadata outlives the visual reveal.
        assert_eq!(
            app.visible_events_at(now + Duration::from_millis(999))
                .len(),
            1
        );
        app.prune_arrivals(now + Duration::from_secs(7));
        assert!(app.arrivals.is_empty());
        assert_eq!(app.visible_events_at(now + Duration::from_secs(7)).len(), 6);
    }

    #[test]
    fn singleton_arriving_after_reveal_waits_for_the_next_cadence_slot() {
        let mut app = app();
        app.data = Feed::default();
        app.data
            .ingest(vec![arrival_test_event(0, 1)], EventOrigin::Live);
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        let previous = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        let overlap = now + Duration::from_millis(950);
        app.prune_arrivals(overlap);
        app.data
            .ingest(vec![arrival_test_event(1, 2)], EventOrigin::Live);
        app.animate_arrivals_at(&previous, overlap);
        assert_eq!(app.arrivals["event-0"], now);
        assert!(app.arrivals["event-1"] >= now + Duration::from_secs(1));
        assert_eq!(app.visible_events_at(overlap).len(), 1);
        assert_eq!(app.visible_events_at(now + arrival::CADENCE).len(), 2);
    }

    #[test]
    fn overlapping_repo_batches_merge_pending_source_order_without_restarting_active() {
        let mut app = app();
        app.data = Feed::default();
        app.data.ingest(
            vec![
                arrival_test_event(2, 1),
                arrival_test_event(4, 1),
                arrival_test_event(6, 1),
            ],
            EventOrigin::Live,
        );
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        let previous = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        app.data.ingest(
            vec![
                arrival_test_event(1, 2),
                arrival_test_event(3, 2),
                arrival_test_event(5, 2),
            ],
            EventOrigin::Live,
        );
        app.query = "no matching rows".into();
        app.drill.repository = Some(999);
        app.grouping = Grouping::Repositories;
        app.animate_arrivals_at(&previous, now + Duration::from_millis(100));
        assert_eq!(app.arrivals["event-2"], now);
        for (index, second) in [1, 3, 4, 5, 6].into_iter().enumerate() {
            assert_eq!(
                app.arrivals[&format!("event-{second}")],
                now + arrival::CADENCE * (index + 1) as u32
            );
        }
        let scheduled = app.arrivals.clone();
        app.query.clear();
        app.drill = Drilldown::default();
        app.grouping = Grouping::All;
        let previous = app
            .data
            .events
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        app.animate_arrivals_at(&previous, now + Duration::from_millis(200));
        assert_eq!(app.arrivals, scheduled);
        assert_eq!(
            app.visible_events_at(now + Duration::from_millis(200))
                .len(),
            1
        );
    }

    #[test]
    fn frame_and_tick_retain_future_starts_and_fit_resumes_after_queue_drains() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.actual_size = Size::new(420.0, 800.0);
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 100.0);
        app.layout.record(Surface::Stream, ContentPart::Body, 800.0);
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        let scheduled = app.arrivals.clone();
        let _ = app.update(Message::AnimationFrame);
        let _ = app.update(Message::Tick);
        assert_eq!(app.arrivals, scheduled);
        let _ = app.auto_fit();
        assert!(app.requested_sizes.is_empty());
        let end = *scheduled.values().max().unwrap() + arrival::CADENCE;
        app.prune_arrivals(end);
        assert!(app.arrivals.is_empty());
        let _ = app.auto_fit();
        assert!(!app.requested_sizes.is_empty());
    }

    #[test]
    fn background_history_reload_preserves_arrivals_but_restore_clears_them() {
        let (path, archive) = test_archive("arrival-reload");
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(6))
            .unwrap();
        let (mut app, _) = App::boot(Preferences::default(), None, None, Some(archive.clone()));
        assert!(app.arrivals.is_empty()); // Restored history is not a live batch.
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        assert_eq!(app.arrivals.len(), 6);
        let scheduled = app.arrivals.clone();
        app.refresh_first_page();
        assert_eq!(app.arrivals, scheduled);
        app.restore_events();
        assert!(app.arrivals.is_empty());
        drop((app, archive));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn hidden_or_evicted_arrivals_do_not_hold_auto_fit() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.actual_size = Size::new(420.0, 800.0);
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 100.0);
        app.layout.record(Surface::Stream, ContentPart::Body, 800.0);
        let now = Instant::now();
        app.animate_arrivals_at(&Default::default(), now);
        assert!(app.arrivals.len() > 5);
        app.query = "no matching rows".into();
        let _ = app.auto_fit();
        assert!(!app.requested_sizes.is_empty());
        app.data.events.clear();
        app.prune_arrivals(now);
        assert!(app.arrivals.is_empty());
    }

    #[test]
    fn animation_measurements_keep_the_first_fit_deadline() {
        let mut app = app();
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Body,
            Size::new(420.0, 100.0),
        ));
        let first = app.fit_due;
        for height in [110.0, 130.0, 150.0] {
            let _ = app.update(Message::Measured(
                Surface::Stream,
                ContentPart::Body,
                Size::new(420.0, height),
            ));
            assert_eq!(app.fit_due, first);
        }
    }

    #[test]
    fn arrival_animation_defers_shrink_but_keeps_the_latest_content_measurement() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.actual_size = Size::new(420.0, 800.0);
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 100.0);
        let id = app.visible_events()[0].event.id().to_owned();
        app.arrivals.insert(id.clone(), Instant::now());
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Body,
            Size::new(420.0, 800.0),
        ));
        assert!(!app.layout.record(Surface::Stream, ContentPart::Body, 800.0));
        assert_eq!(app.target_size(), Size::new(420.0, 640.0));
        let _ = app.auto_fit();
        assert!(app.requested_sizes.is_empty());
        app.arrivals
            .insert(id, Instant::now() - Duration::from_secs(1));
        let _ = app.update(Message::AnimationFrame);
        assert!(app.arrivals.is_empty());
        let _ = app.auto_fit();
        assert!(!app.requested_sizes.is_empty());
    }

    #[test]
    fn arrival_animation_allows_growth_to_the_latest_measured_target() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.actual_size = Size::new(420.0, 480.0);
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 100.0);
        let id = app.visible_events()[0].event.id().to_owned();
        app.arrivals.insert(id, Instant::now());
        for height in [400.0, 800.0] {
            let _ = app.update(Message::Measured(
                Surface::Stream,
                ContentPart::Body,
                Size::new(420.0, height),
            ));
        }
        let target = app.target_size();
        assert_eq!(target, Size::new(420.0, 640.0));
        let _ = app.auto_fit();
        assert_eq!(app.requested_sizes.len(), 1);
        assert_eq!(app.requested_sizes[0].0, target);
        assert!(!app.arrivals.is_empty());
    }

    #[test]
    fn startup_restores_archived_live_receipts_without_replaying_navigation() {
        let (path, archive) = test_archive("restore");
        let raw = serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
            .unwrap();
        archive
            .lock()
            .unwrap()
            .append(
                "github",
                "live",
                &[raw, serde_json::json!({"unknown":true})],
            )
            .unwrap();
        let mut preferences = Preferences {
            activity_enabled: false,
            collapsed: true,
            ..Default::default()
        };
        preferences.subscriptions.tab = SubscriptionTab::People;
        preferences.view.query = "old search".into();
        let (app, _) = App::boot(preferences, None, None, Some(archive));
        assert_eq!(app.page, Page::Activity);
        assert!(app.arrivals.is_empty());
        assert!(!app.preferences.collapsed);
        assert!(app.query.is_empty());
        assert_eq!(app.data.events.len(), 1);
        assert!(app.visible_events().is_empty());
        assert!(!app.preferences.activity_enabled);
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    fn history_events(count: usize) -> Vec<serde_json::Value> {
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
                .unwrap();
        (0..count)
            .map(|id| {
                let mut event = raw.clone();
                event["id"] = serde_json::json!(format!("{id:04}"));
                event
            })
            .collect()
    }

    #[test]
    fn startup_loads_one_unique_page_despite_repeated_receipts() {
        let (path, archive) = test_archive("paged-startup");
        let mut events = history_events(205);
        events.extend(std::iter::repeat_n(events.last().unwrap().clone(), 400));
        archive
            .lock()
            .unwrap()
            .append("github", "live", &events)
            .unwrap();
        let (app, _) = App::boot(
            Preferences {
                activity_enabled: false,
                ..Default::default()
            },
            None,
            None,
            Some(archive),
        );
        assert_eq!(app.data.events.len(), 100);
        assert_eq!(app.data.events[0].event.id(), "0204");
        assert_eq!(app.data.events[99].event.id(), "0105");
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn history_pages_stay_bounded_and_live_inserts_do_not_move_older_pages() {
        let (path, archive) = test_archive("paging");
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(205))
            .unwrap();
        let (mut app, _) = App::boot(
            Preferences {
                activity_enabled: false,
                ..Default::default()
            },
            None,
            None,
            Some(archive.clone()),
        );
        app.arrivals.insert("0204".into(), Instant::now());
        let _ = app.update(Message::OlderEvents);
        assert!(app.arrivals.is_empty());
        assert_eq!(app.display_feed().events.len(), 100);
        assert_eq!(app.display_feed().events[0].event.id(), "0104");
        assert_eq!(app.history.as_ref().unwrap().previous.len(), 1);
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(210))
            .unwrap();
        app.refresh_first_page();
        assert_eq!(app.display_feed().events[0].event.id(), "0104");
        let _ = app.update(Message::OlderEvents);
        assert_eq!(app.display_feed().events.len(), 5);
        assert!(app.history.as_ref().unwrap().next.is_none());
        let _ = app.update(Message::OlderEvents);
        assert_eq!(app.display_feed().events.len(), 5);
        let _ = app.update(Message::NewerEvents);
        assert_eq!(app.display_feed().events[0].event.id(), "0104");
        let _ = app.update(Message::NewerEvents);
        assert_eq!(app.display_feed().events[0].event.id(), "0209");
        assert!(app.history.as_ref().unwrap().previous.is_empty());
        assert_eq!(app.display_feed().events.len(), 100);
        drop(app);
        drop(archive);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn archived_pages_obey_completed_catalog_even_when_it_is_empty() {
        let (path, archive) = test_archive("history-catalog");
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(101))
            .unwrap();
        let (mut app, _) = App::boot(
            Preferences {
                activity_enabled: false,
                ..Default::default()
            },
            None,
            None,
            Some(archive.clone()),
        );
        app.preferences.activity_enabled = true;
        app.show_all_events = true; // Catalog filtering is independent of the age window.
        assert_eq!(app.visible_events().len(), 100);
        app.catalog_ready = true;
        app.data.set_repositories(Vec::new());
        assert!(app.visible_events().is_empty());
        let _ = app.update(Message::OlderEvents);
        assert_eq!(app.display_feed().events.len(), 1);
        assert!(app.visible_events().is_empty());
        assert_eq!(
            archive
                .lock()
                .unwrap()
                .recent("github", "live", 200)
                .unwrap()
                .len(),
            101
        );
        drop(app);
        drop(archive);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_page_load_preserves_current_page_and_navigation() {
        let (path, archive) = test_archive("page-error");
        archive
            .lock()
            .unwrap()
            .append("github", "live", &history_events(101))
            .unwrap();
        let (mut app, _) = App::boot(
            Preferences {
                activity_enabled: false,
                ..Default::default()
            },
            None,
            None,
            Some(archive),
        );
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TRIGGER reject_history BEFORE INSERT ON github_event_history BEGIN SELECT RAISE(ABORT,'rejected'); END;").unwrap();
        app.archive_events("live", &history_events(102));
        let _ = app.update(Message::OlderEvents);
        assert!(app.history_warning.is_some());
        assert!(app.history.as_ref().unwrap().previous.is_empty());
        assert_eq!(app.display_feed().events[0].event.id(), "0100");
        connection
            .execute_batch("DROP TRIGGER reject_history;")
            .unwrap();
        let _ = app.update(Message::OlderEvents);
        assert!(app.history_warning.is_none());
        assert_eq!(app.display_feed().events.len(), 1);
        drop(app);
        drop(connection);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn archive_failure_pauses_new_requests_and_retries_pending_receipts() {
        let (path, archive) = test_archive("retry");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TRIGGER reject_receipt BEFORE INSERT ON event_receipts WHEN NEW.event_json = '2' BEGIN SELECT RAISE(ABORT,'rejected'); END;").unwrap();
        let mut app = App::new(Preferences::default(), None, None);
        app.event_archive = Some(archive);
        app.archive_events("live", &[serde_json::json!(1), serde_json::json!(2)]);
        assert_eq!(app.unarchived.len(), 1);
        assert!(app.archive_warning.is_some());
        let _ = app.poll_github();
        assert!(app.github_task.is_none());
        connection
            .execute_batch("DROP TRIGGER reject_receipt;")
            .unwrap();
        app.archive_retry_due = Some(Instant::now());
        app.flush_archive();
        assert!(app.unarchived.is_empty());
        assert!(app.archive_warning.is_none());
        assert_eq!(
            app.event_archive
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .recent("github", "live", 10)
                .unwrap(),
            vec![serde_json::json!(2), serde_json::json!(1)]
        );
        drop(app);
        drop(connection);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn measured_fit_and_manual_sizes_do_not_fight_and_survive_restart() {
        let mut app = app();
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Toolbar,
            Size::new(420.0, 50.0),
        ));
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Body,
            Size::new(420.0, 40.0),
        ));
        assert!(app.height() < 200.0);
        let id = window::Id::unique();
        let _ = app.update(Message::Window(
            id,
            window::Event::Resized(Size::new(600.0, 350.0)),
        ));
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Body,
            Size::new(600.0, 1000.0),
        ));
        assert_eq!(app.target_size(), Size::new(600.0, 350.0));
        let restored = App::new(app.preferences.clone(), None, None);
        assert_eq!(restored.target_size(), Size::new(600.0, 350.0));
        let _ = app.update(Message::FitContent);
        assert_eq!(app.target_size(), Size::new(600.0, 640.0));
        let _ = app.update(Message::ToggleCollapsed);
        assert_eq!(app.target_size(), Size::new(600.0, COLLAPSED_HEIGHT));
    }

    #[test]
    fn overlapping_programmatic_resizes_are_not_saved_as_manual_sizes() {
        let mut app = app();
        let id = window::Id::unique();
        app.window = Some(id);
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 50.0);
        app.layout.record(Surface::Stream, ContentPart::Body, 40.0);
        let first = app.target_size();
        let _ = app.resize();
        let _ = app.update(Message::Settings);
        let second = app.target_size();
        assert_eq!(second, Size::new(840.0, 640.0));
        assert_eq!(app.requested_sizes.len(), 2);
        let _ = app.update(Message::Window(id, window::Event::Resized(first)));
        assert_eq!(app.requested_sizes.len(), 1);
        let _ = app.update(Message::Window(id, window::Event::Resized(second)));
        assert!(app.requested_sizes.is_empty());
        assert!(app.preferences.window.height.is_none());
        assert!(app.preferences.settings_window.height.is_none());
    }

    #[test]
    fn expired_no_op_resize_after_settings_back_preserves_automatic_height() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.actual_size = app.target_size();
        assert!(app.preferences.window.height.is_none());
        let _ = app.update(Message::Settings);
        let _ = app.update(Message::Back);
        assert_eq!(app.actual_size, app.target_size());
        assert!(!app.requested_sizes.is_empty());
        for (_, since) in &mut app.requested_sizes {
            *since = Instant::now() - Duration::from_secs(2);
        }
        let _ = app.auto_fit(); // Native no-op/coalesced resizes need not send an acknowledgement.
        assert!(app.requested_sizes.is_empty());
        assert!(app.preferences.window.height.is_none());
        assert!(app.preferences.settings_window.height.is_none());
        assert!(app.save_due.is_none());
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 50.0);
        app.layout
            .record(Surface::Stream, ContentPart::Body, 1000.0);
        assert!(app.target_size().height > app.actual_size.height);
    }

    #[test]
    fn expired_mismatched_resize_still_accepts_compositor_constraints() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        let requested = app.target_size();
        app.actual_size = Size::new(requested.width - 25.0, requested.height - 25.0);
        app.requested_sizes
            .push((requested, Instant::now() - Duration::from_secs(2)));
        let _ = app.auto_fit();
        assert!(app.requested_sizes.is_empty());
        assert_eq!(app.preferences.window.width, app.actual_size.width);
        assert_eq!(app.preferences.window.height, Some(app.actual_size.height));
        assert!(app.save_due.is_some());
    }

    #[test]
    fn one_point_native_resize_steps_are_preserved() {
        let mut app = app();
        let id = window::Id::unique();
        for step in 1..=5 {
            let _ = app.update(Message::Window(
                id,
                window::Event::Resized(Size::new(420.0 + step as f32, 480.0 + step as f32)),
            ));
        }
        let _ = app.auto_fit();
        assert_eq!(app.target_size(), Size::new(425.0, 485.0));
    }

    #[test]
    fn moving_rechecks_monitor_and_updates_automatic_height_cap() {
        let mut app = app();
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 50.0);
        app.layout
            .record(Surface::Stream, ContentPart::Body, 1000.0);
        let _ = app.update(Message::Monitor(Some(Size::new(1920.0, 1080.0))));
        assert_eq!(app.height(), 640.0);
        let _ = app.update(Message::Window(
            window::Id::unique(),
            window::Event::Moved(Point::new(2000.0, 80.0)),
        ));
        assert!(app.monitor_due.is_some());
        let _ = app.update(Message::Monitor(Some(Size::new(800.0, 500.0))));
        assert_eq!(app.height(), 425.0);
    }

    #[test]
    fn constraint_intermediate_resize_does_not_disable_automatic_height() {
        let mut app = app();
        let id = window::Id::unique();
        app.window = Some(id);
        app.preferences.collapsed = true;
        app.actual_size = Size::new(420.0, COLLAPSED_HEIGHT);
        let _ = app.update(Message::ToggleCollapsed);
        let _ = app.update(Message::Window(
            id,
            window::Event::Resized(Size::new(420.0, 160.0)),
        ));
        assert!(!app.requested_sizes.is_empty());
        let _ = app.update(Message::Window(
            id,
            window::Event::Resized(Size::new(420.0, HEIGHT)),
        ));
        assert!(app.requested_sizes.is_empty());
        assert!(app.preferences.window.height.is_none());
    }

    #[test]
    fn footer_drag_resizes_without_native_drag_support_or_cursor_grabs() {
        let mut app = app();
        let _ = app.update(Message::GripPointer(Point::new(410.0, 470.0)));
        let _ = app.update(Message::ResizeBegin);
        let _ = app.update(Message::ResizePointer(Point::new(510.0, 520.0)));
        assert_eq!(app.target_size(), Size::new(520.0, 530.0));
        let _ = app.update(Message::ResizeEnd);
        assert!(app.resize_drag.is_none());
        let _ = app.update(Message::ResizePointer(Point::new(610.0, 620.0)));
        assert_eq!(app.target_size(), Size::new(520.0, 530.0));
    }

    #[test]
    fn collapse_restores_each_inline_page_and_its_expanded_size() {
        for page in [Page::Activity, Page::Subscriptions, Page::Settings] {
            let mut app = app();
            app.preferences.window.width = 510.0;
            app.preferences.window.height = Some(350.0);
            app.preferences.settings_window.width = 920.0;
            app.preferences.settings_window.height = Some(710.0);
            let _ = app.select_page(page);
            let expanded = app.target_size();
            let preferences = app.preferences.clone();
            let _ = app.update(Message::ToggleCollapsed);
            assert_eq!(app.page, page);
            assert!(app.preferences.collapsed);
            assert_eq!(app.height(), COLLAPSED_HEIGHT);
            app.remember_user_size(Size::new(600.0, COLLAPSED_HEIGHT));
            let _ = app.update(Message::ToggleCollapsed);
            assert_eq!(app.page, page);
            assert_eq!(app.target_size(), expanded);
            assert_eq!(app.preferences.window, preferences.window);
            assert_eq!(app.preferences.settings_window, preferences.settings_window);
        }
    }

    #[test]
    fn owner_checkbox_covers_all_repos_not_only_search_matches() {
        let mut app = app();
        let _ = app.update(Message::SubscriptionQuery("iced-rs/iced_audio".into()));
        let _ = app.update(Message::Owner("iced-rs".into(), false));
        for repo in &app.data.repositories {
            if repo.owner() == "iced-rs" {
                assert!(
                    !app.preferences
                        .github
                        .repository_allowed(repo.id, &repo.full_name)
                );
            }
        }
        assert_eq!(app.visible_events().len(), 5);
        let _ = app.update(Message::Repository(197081291, true));
        assert!(
            app.preferences
                .github
                .repository_allowed(197081291, "iced-rs/iced")
        );
        assert!(
            !app.preferences
                .github
                .repository_allowed(389979314, "iced-rs/book")
        );
        let _ = app.update(Message::Owner("iced-rs".into(), true));
        for repo in &app.data.repositories {
            if repo.owner() == "iced-rs" {
                assert!(
                    app.preferences
                        .github
                        .repository_allowed(repo.id, &repo.full_name)
                );
            }
        }
        assert_eq!(app.visible_events().len(), 25);
    }

    #[test]
    fn startup_returns_to_feed_preserving_subscription_queries_and_expansions() {
        let mut app = app();
        assert!(app.preferences.expanded_owners.is_empty());
        let _ = app.update(Message::ExpandOwner("ICED-RS".into()));
        let _ = app.update(Message::ExpandRepository(197081291));
        let _ = app.update(Message::Owner("iced-rs".into(), false));
        let _ = app.update(Message::ToggleCollapsed);
        let _ = app.update(Message::OpenTab(SubscriptionTab::Repositories));
        let _ = app.update(Message::SubscriptionQuery("iced".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::Types));
        let _ = app.update(Message::SubscriptionQuery("Push".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::People));
        let _ = app.update(Message::SubscriptionQuery("sample".into()));
        let preferences =
            serde_json::from_slice(&serde_json::to_vec(&app.preferences).unwrap()).unwrap();
        let mut restored = App::new(preferences, None, None);
        assert_eq!(restored.page, Page::Activity);
        assert!(!restored.preferences.collapsed);
        assert_eq!(restored.subscription_tab, SubscriptionTab::People);
        assert_eq!(restored.subscription_query, "sample");
        assert_eq!(restored.height(), HEIGHT);
        assert!(restored.preferences.expanded_owners.contains("iced-rs"));
        assert!(
            restored
                .preferences
                .expanded_repositories
                .contains(&197081291)
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_allowed(197081291, "iced-rs/iced")
        );
        let _ = restored.update(Message::OpenTab(SubscriptionTab::Repositories));
        assert_eq!(restored.subscription_query, "iced");
        let _ = restored.update(Message::OpenTab(SubscriptionTab::Types));
        assert_eq!(restored.subscription_query, "Push");
        let _ = restored.update(Message::Back);
        assert_eq!(restored.height(), HEIGHT);
        assert_eq!(restored.page, Page::Activity);
    }

    #[test]
    fn activity_age_window_is_inclusive_and_timezone_aware() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-06T10:00:00Z")
            .unwrap()
            .to_utc();
        assert!(App::within_last_day("2026-12-05T10:00:00Z", now));
        assert!(App::within_last_day("2026-12-05T12:00:00+02:00", now));
        assert!(!App::within_last_day("2026-12-05T09:59:59.999Z", now));
        assert!(App::within_last_day("2026-12-07T10:00:00Z", now));
        assert!(
            App::within_last_day("unknown", now),
            "unknown age is not proof of old activity"
        );
    }

    #[test]
    fn default_feed_hides_old_activity_and_toggle_only_changes_display() {
        let mut app = App::new(
            Preferences {
                live_github: false,
                ..Default::default()
            },
            None,
            None,
        );
        assert!(!app.show_all_events);
        app.data = Feed::default();
        let now = chrono::Utc::now();
        let mut rows = history_events(2);
        rows[0]["created_at"] = serde_json::json!((now - chrono::Duration::hours(1)).to_rfc3339());
        rows[1]["created_at"] = serde_json::json!((now - chrono::Duration::hours(25)).to_rfc3339());
        app.data.ingest(
            rows.into_iter()
                .map(|row| gh_ticker::sources::github::FeedEvent::from_value(row).unwrap())
                .collect(),
            EventOrigin::Live,
        );
        assert_eq!(
            app.visible_events()
                .iter()
                .map(|e| e.event.id())
                .collect::<Vec<_>>(),
            ["0000"]
        );
        let preferences = app.preferences.clone();
        let counts = (app.data.events.len(), app.github_epoch, app.arrivals.len());
        let _ = app.update(Message::ToggleOlderEvents);
        assert!(app.show_all_events);
        assert_eq!(app.visible_events().len(), 2);
        let _ = app.update(Message::Filter("no matches".into()));
        assert!(
            app.visible_events().is_empty(),
            "Show All does not bypass search"
        );
        let _ = app.update(Message::ToggleOlderEvents);
        assert_eq!(app.query, "no matches");
        let _ = app.update(Message::Filter(String::new()));
        assert_eq!(app.visible_events().len(), 1);
        assert_eq!(app.preferences, preferences);
        assert_eq!(
            (app.data.events.len(), app.github_epoch, app.arrivals.len()),
            counts
        );
        app.grouping = Grouping::Repositories;
        assert_eq!(
            app.visible_events().len(),
            1,
            "grouping uses the same time window"
        );
    }

    #[test]
    fn startup_resets_feed_navigation_but_preserves_tree_and_subscriptions() {
        let mut app = app();
        let _ = app.update(Message::RepositoryKinds(201, false));
        let _ = app.update(Message::RepositoryKind(201, "PushEvent".into(), true));
        let _ = app.update(Message::ExpandRepository(201));
        let _ = app.update(Message::Filter("FIX".into()));
        let _ = app.update(Message::DrillInto(GroupKey::Repository(201)));
        let _ = app.update(Message::GroupBy(Grouping::Repositories));
        let preferences: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&app.preferences).unwrap()).unwrap();
        let mut restored = App::new(preferences, None, None);
        assert!(restored.query.is_empty());
        assert_eq!(restored.grouping, Grouping::All);
        assert!(!restored.drill.is_active());
        assert!(restored.preferences.expanded_repositories.contains(&201));
        assert!(
            !restored.show_all_events,
            "startup defaults to the last 24 hours"
        );
        assert!(restored.visible_events().is_empty());
        let _ = restored.update(Message::ToggleOlderEvents);
        assert_eq!(restored.visible_events().len(), 21);
        let _ = restored.update(Message::Repository(201, false));
        assert_eq!(restored.visible_events().len(), 20);
        let _ = restored.update(Message::Repository(201, true));
        assert_eq!(restored.visible_events().len(), 21);
    }

    #[test]
    fn master_switch_pauses_everything_without_losing_filters_or_data() {
        let mut app = app();
        let _ = app.update(Message::Repository(197081291, false));
        let filters = app.preferences.github.clone();
        assert_eq!(app.visible_events().len(), 5);
        let _ = app.update(Message::ActivityEnabled(false));
        assert!(app.visible_events().is_empty());
        assert_eq!(app.data.events.len(), 25);
        assert!(app.github_task.is_none());
        let _ = app.update(Message::ActivityEnabled(true));
        assert_eq!(app.visible_events().len(), 5);
        assert_eq!(app.preferences.github, filters);
    }

    #[test]
    fn activity_pause_preserves_legal_suspensions() {
        let mut app = app();
        // Exercise the legacy Events suspension protocol explicitly.
        app.github = LiveState::new(Clock::now());
        app.supplementary_events = false;
        app.preferences.live_github = true;
        let base = Clock::now();
        for (index, body) in [
            serde_json::json!({"id": 101, "login": "sample-alex"}),
            serde_json::json!([{"id": 201, "full_name": "sample-org/widget-api"}]),
        ]
        .into_iter()
        .enumerate()
        {
            let now = Clock {
                monotonic: base.monotonic + Duration::from_secs(index as u64),
                wall: base.wall + Duration::from_secs(index as u64),
            };
            let request = app
                .github
                .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                .unwrap();
            app.github.finish(
                request,
                Ok(Response {
                    status: 200,
                    headers: Default::default(),
                    body: serde_json::to_vec(&body).unwrap(),
                }),
                &mut app.data,
                now,
            );
        }
        let request = app
            .github
            .next_request(
                &app.preferences.github,
                app.preferences.poll_interval,
                Clock {
                    monotonic: base.monotonic + Duration::from_secs(2),
                    wall: base.wall + Duration::from_secs(2),
                },
            )
            .unwrap();
        assert!(request.is_event_feed());
        let _ = app.update(Message::GithubReply {
            epoch: app.github_epoch,
            request,
            result: Ok(Response {
                status: 451,
                headers: Default::default(),
                body: Vec::new(),
            }),
        });
        assert!(app.github.problem().is_some());
        let problem = app.github.problem();
        assert_eq!(app.github.blocked_repositories().len(), 1);
        let _ = app.update(Message::ActivityEnabled(false));
        assert!(app.github_task.is_none());
        assert_eq!(app.github.problem(), problem);
        assert_eq!(app.github.blocked_repositories().len(), 1);
        let _ = app.update(Message::ActivityEnabled(true));
        assert_eq!(app.github.problem(), problem);
        assert_eq!(app.github.blocked_repositories().len(), 1);
        assert!(app.github_task.is_none());
        assert!(
            app.github
                .next_request(
                    &app.preferences.github,
                    app.preferences.poll_interval,
                    Clock {
                        monotonic: base.monotonic + Duration::from_secs(3600),
                        wall: base.wall + Duration::from_secs(3600),
                    },
                )
                .is_none()
        );
    }

    #[test]
    fn footer_waiting_feedback_is_read_only_and_respects_source_controls() {
        for known in [false, true] {
            let mut app = app();
            app.preferences.live_github = true;
            let base = Clock::now();
            app.github = LiveState::new(base);
            let request = app
                .github
                .next_request(&app.preferences.github, app.preferences.poll_interval, base)
                .unwrap();
            app.github.finish(
                request,
                Ok(Response {
                    status: 429,
                    headers: if known {
                        [("retry-after".into(), "90".into())].into()
                    } else {
                        Default::default()
                    },
                    body: Vec::new(),
                }),
                &mut app.data,
                base,
            );
            let later = Clock {
                monotonic: base.monotonic + Duration::from_secs(1),
                wall: base.wall + Duration::from_secs(1),
            };
            let expected = if known {
                "Resuming in 01:29"
            } else {
                "Waiting for GitHub"
            };
            for _ in 0..10 {
                assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
                let _ = app.update(Message::Tick);
                assert!(app.github_task.is_none());
            }
            app.preferences.collapsed = true;
            assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
            app.preferences.collapsed = false;
            let _ = app.update(Message::ActivityEnabled(false));
            assert!(app.collection_wait_status(later).is_none());
            let _ = app.update(Message::ActivityEnabled(true));
            assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
            let _ = app.update(Message::LiveGithub(false));
            assert!(app.collection_wait_status(later).is_none());
            let _ = app.update(Message::LiveGithub(true));
            assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
            let _ = app.update(Message::RefreshGithub);
            app.refresh_due = Some(Instant::now() - Duration::from_millis(1));
            let _ = app.update(Message::Tick);
            assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
            assert!(app.github_task.is_none());
        }
    }

    #[test]
    fn controls_tabs_do_not_block_ticker_polling_geometry_or_animations() {
        for message in [Message::Settings, Message::Subscriptions] {
            let mut app = app();
            app.preferences.live_github = true;
            app.window = Some(window::Id::unique());
            let _ = app.update(message);
            let size = app.target_size();
            assert_eq!(size, Size::new(840.0, 640.0));
            app.arrivals
                .insert("old".into(), Instant::now() - Duration::from_secs(1));
            let _ = app.update(Message::AnimationFrame);
            assert!(app.arrivals.is_empty());
            let _ = app.update(Message::Tick);
            assert!(app.github_task.is_some());
            assert_eq!(app.target_size(), size);
        }
    }

    #[test]
    fn paused_startup_and_source_switch_do_not_schedule_requests() {
        let (mut app, _task) = App::boot(
            Preferences {
                activity_enabled: false,
                ..Default::default()
            },
            None,
            None,
            None,
        );
        assert!(app.github_task.is_none());
        let _ = app.update(Message::LiveGithub(true));
        assert!(app.github_task.is_none());
        let _ = app.update(Message::Tick);
        assert!(app.github_task.is_none());
    }

    #[test]
    fn interactive_drilldown_is_independent_and_respects_settings() {
        let mut app = app();
        let original = app.preferences.clone();
        let _ = app.update(Message::DrillInto(GroupKey::Repository(201)));
        let _ = app.update(Message::DrillInto(GroupKey::Kind("PushEvent".into())));
        let _ = app.update(Message::DrillInto(GroupKey::Actor(101)));
        assert_eq!(app.visible_events().len(), 1);
        assert_eq!(app.preferences.github, original.github);
        let _ = app.update(Message::ClearDrill(Grouping::EventTypes));
        assert_eq!(app.visible_events().len(), 2);
        let _ = app.update(Message::Repository(201, false));
        assert!(app.visible_events().is_empty());
        let _ = app.update(Message::ResetDrill);
        assert_eq!(app.visible_events().len(), 20);
        assert!(!app.preferences.github.repository_enabled(201));
    }

    #[test]
    fn clearing_drilldown_preserves_the_independent_text_search() {
        let mut app = app();
        let _ = app.update(Message::Filter("session".into()));
        let _ = app.update(Message::DrillInto(GroupKey::Repository(201)));
        let _ = app.update(Message::ResetDrill);
        assert_eq!(app.query, "session");
        assert!(!app.drill.is_active());
    }

    #[test]
    fn raw_received_events_are_archived_before_deduplication_and_filters() {
        use std::{collections::BTreeMap, fs};
        let (path, archive) = test_archive("raw");
        let mut app = App::new(Preferences::default(), None, None);
        // This regression deliberately exercises the legacy Events-only protocol.
        app.github = LiveState::new(Clock::now());
        app.supplementary_events = false;
        app.event_archive = Some(archive);
        let base = Clock::now();
        let first = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, base)
            .unwrap();
        let response = |value| Response {
            status: 200,
            headers: BTreeMap::new(),
            body: serde_json::to_vec(&value).unwrap(),
        };
        app.github.finish(
            first,
            Ok(response(
                serde_json::json!({"id":101,"login":"sample-alex"}),
            )),
            &mut app.data,
            base,
        );
        let next = Clock {
            monotonic: base.monotonic + Duration::from_secs(1),
            wall: base.wall + Duration::from_secs(1),
        };
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, next)
            .unwrap();
        app.github.finish(
            request,
            Ok(response(
                serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            )),
            &mut app.data,
            next,
        );
        let next = Clock {
            monotonic: base.monotonic + Duration::from_secs(2),
            wall: base.wall + Duration::from_secs(2),
        };
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, next)
            .unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
                .unwrap();
        app.preferences.github.set_repository(201, false);
        let late_request = request.clone();
        let _ = app.update(Message::GithubReply {
            epoch: 0,
            request,
            result: Ok(response(serde_json::json!([raw.clone(), raw.clone()]))),
        });
        assert!(app.visible_events().is_empty());
        assert_eq!(app.data.events.len(), 1);
        let records = app
            .event_archive
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .recent("github", "live", 10)
            .unwrap();
        assert_eq!(records, vec![raw.clone(), raw.clone()]);
        let _ = app.update(Message::GithubReply {
            epoch: 1,
            request: late_request,
            result: Ok(response(serde_json::json!([raw.clone()]))),
        });
        assert_eq!(app.data.events.len(), 1);
        assert_eq!(
            app.event_archive
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .recent("github", "live", 10)
                .unwrap(),
            vec![raw.clone(); 3]
        );
        drop(app);
        let archive = Arc::new(Mutex::new(EventArchive::open(&path).unwrap()));
        let (restored, _) = App::boot(Preferences::default(), None, None, Some(archive));
        assert_eq!(restored.data.events.len(), 1);
        assert_eq!(restored.data.events[0].event.raw(), &raw);
        drop(restored);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn events_api_yesterday_and_fresh_changed_pages_are_immediately_visible_and_quiet() {
        for archived in [false, true] {
            let (path, archive) = test_archive("quiet-events-pages");
            let mut preferences = Preferences::default();
            preferences.sounds.enabled = true;
            preferences.sounds.global = Some("global.wav".into());
            let mut app = App::new(preferences, None, None);
            // This regression deliberately exercises the legacy Events-only protocol.
            app.github = LiveState::new(Clock::now());
            app.supplementary_events = false;
            app.show_all_events = true; // This protocol test deliberately includes older pages.
            if archived {
                app.event_archive = Some(archive.clone());
            }
            discovery_reply(
                &mut app,
                1,
                serde_json::json!({"id":101,"login":"sample-alex"}),
                false,
            );
            discovery_reply(
                &mut app,
                2,
                serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
                false,
            );
            let today = chrono::Utc::now()
                .date_naive()
                .and_hms_opt(12, 0, 0)
                .unwrap();
            let event = |id: &str, time: chrono::NaiveDateTime| {
                let mut raw = history_events(1).pop().unwrap();
                raw["id"] = serde_json::json!(id);
                raw["created_at"] =
                    serde_json::json!(time.format("%Y-%m-%dT%H:%M:%SZ").to_string());
                raw
            };
            let anchors = vec![
                event("Today", today),
                event("Z", today - chrono::Duration::days(2)),
            ];
            let yesterday = (0..6)
                .map(|i| {
                    event(
                        &format!("yesterday-{i}"),
                        today - chrono::Duration::days(1) + chrono::Duration::seconds(i),
                    )
                })
                .collect::<Vec<_>>();
            let fresh = (0..6)
                .map(|i| {
                    event(
                        &format!("fresh-{i}"),
                        chrono::Utc::now().naive_utc() + chrono::Duration::seconds(i),
                    )
                })
                .collect::<Vec<_>>();
            let mut receipts = Vec::new();
            for (page, batch) in [&anchors, &yesterday, &fresh, &fresh]
                .into_iter()
                .enumerate()
            {
                let base = Clock::now();
                let now = Clock {
                    monotonic: base.monotonic + Duration::from_secs(1000 * (page as u64 + 1)),
                    wall: base.wall + Duration::from_secs(1000 * (page as u64 + 1)),
                };
                let request = app
                    .github
                    .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                    .unwrap();
                assert!(request.is_event_feed());
                assert!(request.endpoint.ends_with("page=1"));
                let before_reply = Instant::now();
                let _ = app.update(Message::GithubReply {
                    epoch: app.github_epoch,
                    request,
                    result: Ok(participation_response(serde_json::json!(batch))),
                });
                receipts.extend(batch.iter().cloned());
                let visible = app.visible_events_at(before_reply);
                assert_eq!(visible.len(), [2, 8, 14, 14][page]);
                assert_eq!(app.data.events.len(), visible.len());
                assert!(
                    batch
                        .iter()
                        .all(|raw| visible.iter().any(|entry| { entry.event.raw() == raw }))
                );
                if page == 1 {
                    let ids = visible
                        .iter()
                        .map(|entry| entry.event.id())
                        .collect::<Vec<_>>();
                    assert_eq!(
                        ids,
                        [
                            "Today",
                            "yesterday-5",
                            "yesterday-4",
                            "yesterday-3",
                            "yesterday-2",
                            "yesterday-1",
                            "yesterday-0",
                            "Z"
                        ]
                    );
                }
                assert!(app.arrivals.is_empty());
                assert!(!app.sound_playing);
                assert!(app.sound_task.is_none());
                assert!(app.sound_queue.is_empty());
                assert!(app.sound_warning.is_none());
                assert!(app.github.problem().is_none());
                if archived {
                    let records = archive
                        .lock()
                        .unwrap()
                        .recent("github", "live", 100)
                        .unwrap();
                    assert_eq!(records.len(), receipts.len());
                    for raw in &receipts {
                        assert_eq!(
                            records.iter().filter(|record| *record == raw).count(),
                            receipts.iter().filter(|receipt| *receipt == raw).count()
                        );
                    }
                }
            }
            drop((app, archive));
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn received_batches_archive_before_validation_and_stay_quiet_even_when_new() {
        use std::collections::BTreeMap;

        for rejected in [true, false] {
            let (path, archive) = test_archive("batch-sound-gate");
            drop(archive);
            let mut preferences = Preferences::default();
            preferences.sounds.enabled = true;
            preferences.sounds.global = Some("global.wav".into());
            let raw: serde_json::Value =
                serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
                    .unwrap();
            let mut second = raw.clone();
            second["id"] = serde_json::json!("second-push");
            if rejected {
                second["repo"]["id"] = serde_json::json!(202);
                second["repo"]["name"] = serde_json::json!("sample-org/other");
            }
            let batch = vec![raw, second];
            for reopened in [false, true] {
                let archive = Arc::new(Mutex::new(EventArchive::open(&path).unwrap()));
                let mut app = App::new(preferences.clone(), None, None);
                // This regression deliberately exercises the legacy Events-only protocol.
                app.github = LiveState::new(Clock::now());
                app.supplementary_events = false;
                app.event_archive = Some(archive);
                app.restore_events();
                assert!(!app.sound_playing);
                assert!(app.sound_queue.is_empty());
                assert!(app.arrivals.is_empty());
                let base = Clock::now();
                let response = |value| Response {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: serde_json::to_vec(&value).unwrap(),
                };
                for (seconds, body) in [
                    serde_json::json!({"id":101,"login":"sample-alex"}),
                    serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
                ]
                .into_iter()
                .enumerate()
                {
                    let now = Clock {
                        monotonic: base.monotonic + Duration::from_secs(seconds as u64),
                        wall: base.wall + Duration::from_secs(seconds as u64),
                    };
                    let request = app
                        .github
                        .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                        .unwrap();
                    assert!(
                        app.github
                            .finish(request, Ok(response(body)), &mut app.data, now,)
                    );
                }
                let now = Clock {
                    monotonic: base.monotonic + Duration::from_secs(2),
                    wall: base.wall + Duration::from_secs(2),
                };
                let request = app
                    .github
                    .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                    .unwrap();
                assert!(request.is_event_feed());
                // Keep all tasks unpolled: this tests scheduling, not audio or network IO.
                let reply = app.update(Message::GithubReply {
                    epoch: 0,
                    request,
                    result: Ok(response(serde_json::json!(batch))),
                });
                let records = app
                    .event_archive
                    .as_ref()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .recent("github", "live", 10)
                    .unwrap();
                assert_eq!(records.len(), if reopened { 4 } else { 2 });
                assert!(batch.iter().all(|raw| records.contains(raw)));
                assert!(!app.sound_playing);
                assert!(app.sound_task.is_none());
                assert!(app.sound_queue.is_empty());
                assert!(app.arrivals.is_empty());
                drop((reply, app));
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn live_mode_does_not_fall_back_to_mocks_on_cli_failure() {
        let mut app = App::new(Preferences::default(), None, None);
        assert!(app.data.events.is_empty());
        let request = app
            .github
            .next_request(
                &app.preferences.github,
                app.preferences.poll_interval,
                Clock::now(),
            )
            .unwrap();
        let _ = app.update(Message::GithubReply {
            epoch: 0,
            request,
            result: Err(Error::MissingToken),
        });
        assert!(app.github.problem().is_some());
        assert!(app.data.events.is_empty());
    }

    #[test]
    fn mode_switches_clear_data_and_reject_stale_callbacks() {
        let mut app = app();
        let old = app
            .github
            .next_request(
                &app.preferences.github,
                app.preferences.poll_interval,
                Clock::now(),
            )
            .unwrap();
        let _ = app.update(Message::LiveGithub(true));
        assert!(app.data.events.is_empty());
        let _ = app.update(Message::GithubReply {
            epoch: 0,
            request: old,
            result: Err(Error::MissingToken),
        });
        assert!(app.github.problem().is_none());
        let _ = app.update(Message::LiveGithub(false));
        assert_eq!(app.data.events.len(), 25);
        assert!(app.github_task.is_none());
    }

    #[test]
    fn collapse_preserves_query_filters_and_position() {
        let mut app = app();
        app.preferences.position = Some([130.0, 240.0]);
        let _ = app.update(Message::Filter("session".into()));
        let _ = app.update(Message::Repository(201, false));
        let _ = app.update(Message::ToggleCollapsed);
        assert_eq!(app.height(), COLLAPSED_HEIGHT);
        assert_eq!(app.query, "session");
        assert!(!app.preferences.github.repository_enabled(201));
        assert_eq!(app.preferences.position, Some([130.0, 240.0]));
        let _ = app.update(Message::ToggleCollapsed);
        assert_eq!(app.height(), HEIGHT);
    }

    #[test]
    fn menu_settings_and_show_expand_and_route_to_independent_frames() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.preferences.window.width = 510.0;
        app.preferences.window.height = Some(330.0);
        let _ = app.update(Message::ToggleCollapsed);
        let _ = app.action(Action::Settings);
        assert_eq!(app.controls_page(), Some("Settings"));
        assert!(app.controls_window_id().is_none());
        assert!(!app.preferences.collapsed);
        assert_eq!(app.target_size(), Size::new(840.0, 640.0));
        let _ = app.update(Message::ToggleCollapsed);
        let _ = app.action(Action::Show);
        assert_eq!(app.page, Page::Activity);
        assert!(!app.preferences.collapsed);
        assert_eq!(app.target_size(), Size::new(510.0, 330.0));
    }

    #[test]
    fn settings_and_subscriptions_reuse_controls_preserving_ticker_state() {
        let mut app = app();
        let id = window::Id::unique();
        app.window = Some(id);
        let _ = app.update(Message::Filter("session".into()));
        let _ = app.update(Message::DrillInto(GroupKey::Repository(201)));
        let _ = app.update(Message::GroupBy(Grouping::EventTypes));
        let _ = app.update(Message::Repository(197081291, false));
        let _ = app.update(Message::OpenTab(SubscriptionTab::Repositories));
        assert_eq!(app.page, Page::Subscriptions);
        assert!(app.controls_window_id().is_none());
        let _ = app.update(Message::SubscriptionQuery("iced".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::Types));
        assert_eq!(app.window, Some(id));
        assert_eq!(app.page, Page::Subscriptions);
        let _ = app.update(Message::SubscriptionQuery("Push".into()));
        let preferences = app.preferences.clone();
        let visible: Vec<_> = app
            .visible_events()
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        assert!(!visible.is_empty());

        let ticker_geometry = Size::new(app.preferences.window.width, HEIGHT);
        for (message, page) in [
            (Message::Settings, Page::Settings),
            (Message::Back, Page::Activity),
            (Message::Subscriptions, Page::Subscriptions),
            (Message::Settings, Page::Settings),
            (Message::Subscriptions, Page::Subscriptions),
            (Message::Back, Page::Activity),
        ] {
            let _ = app.update(message);
            assert_eq!(app.page, page);
            assert!(app.controls_window_id().is_none());
            assert_eq!(app.window, Some(id));
            assert_eq!(
                app.target_size(),
                if page == Page::Activity {
                    ticker_geometry
                } else {
                    Size::new(840.0, 640.0)
                }
            );
            assert_eq!(app.query, "session");
            assert_eq!(app.grouping, Grouping::EventTypes);
            assert_eq!(app.drill, preferences.view.drill);
            assert_eq!(app.subscription_tab, SubscriptionTab::Types);
            assert_eq!(app.subscription_query, "Push");
            assert_eq!(app.preferences.subscriptions, preferences.subscriptions);
            assert_eq!(app.preferences.github, preferences.github);
            assert_eq!(
                app.visible_events()
                    .iter()
                    .map(|entry| entry.event.id().to_owned())
                    .collect::<Vec<_>>(),
                visible
            );
        }
    }

    #[test]
    fn native_debug_close_leaves_inline_page_and_ticker_alone() {
        for page in [Page::Activity, Page::Subscriptions, Page::Settings] {
            for collapsed in [false, true] {
                for event in [window::Event::CloseRequested, window::Event::Closed] {
                    let mut app = app();
                    let ticker = window::Id::unique();
                    app.window = Some(ticker);
                    let _ = app.select_page(page);
                    app.preferences.collapsed = collapsed;
                    let _ = app.update(Message::Debug);
                    let debug = app.debug_window.unwrap();
                    assert_ne!(debug, ticker);
                    let size = app.target_size();
                    let actual = app.actual_size;
                    let preferences = app.preferences.clone();
                    let requests = app.requested_sizes.clone();
                    let epoch = app.github_epoch;
                    let _ = app.update(Message::Window(debug, event.clone()));
                    assert_eq!(app.window, Some(ticker));
                    assert_eq!(app.page, page);
                    assert_eq!(app.target_size(), size);
                    assert_eq!(app.actual_size, actual);
                    assert_eq!(app.preferences, preferences);
                    assert_eq!(app.github_epoch, epoch);
                    assert_eq!(app.requested_sizes, requests);
                    assert!(app.debug_window.is_none());
                }
            }
        }
    }

    #[test]
    fn inline_manual_sizes_persist_separately_and_auxiliary_geometry_is_ignored() {
        let mut app = app();
        let ticker = window::Id::unique();
        app.window = Some(ticker);
        app.preferences.window.width = 510.0;
        app.preferences.window.height = Some(330.0);
        app.preferences.position = Some([120.0, 140.0]);
        let _ = app.update(Message::Settings);
        let _ = app.update(Message::Debug);
        let debug = app.debug_window.unwrap();
        // Acknowledge the requested config size before a genuine user resize.
        let config_size = app.target_size();
        let _ = app.update(Message::Window(ticker, window::Event::Resized(config_size)));
        let frame = app.preferences.window.clone();
        let manual = Size::new(920.0, 720.0);
        let _ = app.update(Message::Window(ticker, window::Event::Resized(manual)));
        assert_eq!(app.preferences.settings_window.width, 920.0);
        assert_eq!(app.preferences.settings_window.height, Some(720.0));
        assert_eq!(app.preferences.window, frame);
        assert!(app.save_due.is_some());
        let preferences = app.preferences.clone();
        let requests = app.requested_sizes.clone();
        for id in [debug, window::Id::unique()] {
            let _ = app.update(Message::Window(
                id,
                window::Event::Moved(Point::new(900.0, 800.0)),
            ));
            let _ = app.update(Message::Window(
                id,
                window::Event::Resized(Size::new(1000.0, 800.0)),
            ));
        }
        assert_eq!(app.preferences, preferences);
        assert_eq!(app.actual_size, manual);
        assert_eq!(app.requested_sizes, requests);
        let _ = app.update(Message::Back);
        assert_eq!(app.target_size(), Size::new(510.0, 330.0));
        let _ = app.update(Message::Subscriptions);
        assert_eq!(app.target_size(), manual);
        let restored = App::new(app.preferences.clone(), None, None);
        assert_eq!(restored.page, Page::Activity);
        assert_eq!(restored.target_size(), Size::new(510.0, 330.0));
        assert_eq!(
            restored.preferences.settings_window,
            preferences.settings_window
        );
    }

    #[test]
    fn debug_window_is_not_below_the_always_on_top_ticker() {
        let settings = App::debug_window_settings();
        assert_eq!(settings.level, window::Level::AlwaysOnTop);
        assert_eq!(settings.size, Size::new(760.0, 460.0));
        assert_eq!(settings.min_size, Some(Size::new(520.0, 300.0)));
    }

    #[test]
    fn debug_reuses_its_window_and_close_debug_leaves_controls_open() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        let _ = app.update(Message::Settings);
        let ticker = app.window;
        let size = app.target_size();
        let _ = app.update(Message::Debug);
        let debug = app.debug_window.unwrap();
        let _ = app.update(Message::Debug);
        assert_eq!(app.debug_window, Some(debug));
        let _ = app.update(Message::CloseDebug);
        assert!(app.debug_window.is_none());
        assert!(app.controls_window_id().is_none());
        assert_eq!(app.page, Page::Settings);
        assert_eq!(app.window, ticker);
        assert_eq!(app.target_size(), size);
        let _ = app.update(Message::Debug);
        assert_ne!(app.debug_window.unwrap(), debug);
    }

    #[test]
    fn menu_debug_reuses_window_without_changing_the_active_page() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        let _ = app.update(Message::Settings);
        let size = app.target_size();
        let _ = app.action(Action::Debug);
        let id = app.debug_window.expect("menu opens Debug");
        let _ = app.action(Action::Debug);
        assert_eq!(app.debug_window, Some(id));
        assert_eq!(app.page, Page::Settings);
        assert_eq!(app.target_size(), size);
    }

    #[test]
    fn debug_request_counts_only_dispatched_requests_and_clear_keeps_totals() {
        let mut app = app();
        let _ = app.poll_github(); // offline: not a dispatch
        assert!(
            app.request_counts
                .summary()
                .contains("account / discovery: 0")
        );
        app.preferences.live_github = true;
        let task = app.poll_github();
        assert!(
            app.request_counts
                .summary()
                .contains("account / discovery: 1")
        );
        assert!(app.request_counts.summary().contains("polling: 0"));
        assert!(
            app.request_counts
                .polling_activity(Instant::now())
                .0
                .contains("no dispatches")
        );
        let _ = app.poll_github(); // transport already running
        let _ = app.update(Message::ClearDebug);
        assert!(
            app.request_counts
                .summary()
                .contains("account / discovery: 1")
        );
        drop(task); // never execute a live request in this test

        let (mut app, path) = resource_app("debug-request-counts");
        let request = native_request(&mut app, 4);
        assert!(request.is_collection());
        app.request_counts.record(&request, Instant::now());
        assert!(app.request_counts.summary().contains("polling: 1"));
        assert!(
            app.request_counts
                .summary()
                .contains("account / discovery: 0")
        );
        let _ = app.update(Message::RefreshGithub);
        assert!(app.request_counts.summary().contains("polling: 1"));
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn debug_polling_indicator_only_advances_at_the_collection_dispatch_boundary() {
        let (mut app, path) = resource_app("debug-polling-indicator");
        let initial = app.request_counts.polling_activity(Instant::now());
        assert!(!initial.1);
        assert!(initial.0.contains("no dispatches"));
        let base = Clock::now();
        let dispatched_at = Clock {
            monotonic: base.monotonic + Duration::from_secs(4),
            wall: base.wall + Duration::from_secs(4),
        };
        let task = app.poll_github_at(dispatched_at);
        assert!(app.github_task.is_some());
        assert_eq!(
            app.github.inflight_endpoint(),
            Some("/graphql (branch inventories)")
        );
        let dispatched = app.request_counts.polling_activity(dispatched_at.monotonic);
        assert_eq!(
            dispatched,
            ("Latest polling dispatch #1 · 0s ago".into(), true)
        );
        let _ = app.poll_github_at(dispatched_at); // in flight, not another dispatch
        let _ = app.update(Message::ClearDebug);
        let _ = app.update(Message::Debug);
        let _ = app.update(Message::CloseDebug);
        let _ = app.update(Message::RefreshGithub); // scheduling is not dispatch
        assert_eq!(
            app.request_counts.polling_activity(dispatched_at.monotonic),
            dispatched
        );
        let later = dispatched_at.monotonic + Duration::from_secs(2);
        assert_eq!(
            app.request_counts.polling_activity(later),
            ("Latest polling dispatch #1 · 2s ago".into(), false)
        );
        let discovery = LiveState::for_app(base)
            .next_request(&app.preferences.github, app.preferences.poll_interval, base)
            .unwrap();
        assert!(!discovery.is_collection());
        app.request_counts.record(&discovery, later);
        assert_eq!(
            app.request_counts.polling_activity(later),
            ("Latest polling dispatch #1 · 2s ago".into(), false),
            "discovery must not restart the polling highlight or age"
        );
        drop(task); // Never execute the transport in this offline regression.
        drop(app);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn repeated_manual_refresh_is_debounced_until_one_due_tick() {
        let mut app = app();
        app.preferences.live_github = true;
        app.preferences.activity_enabled = false;
        let _ = app.update(Message::Settings);
        let epoch = app.github_epoch;
        let start = Instant::now();
        let _ = app.update(Message::RefreshGithub);
        let first_due = app.refresh_due.unwrap();
        assert!(first_due >= start + Duration::from_millis(500));
        assert!(first_due <= Instant::now() + Duration::from_millis(500));
        for _ in 0..3 {
            let _ = app.update(Message::RefreshGithub);
            assert!(app.refresh_due.unwrap() >= first_due);
            assert_eq!(app.github_epoch, epoch);
        }
        app.refresh_due = Some(Instant::now() + Duration::from_secs(1));
        let _ = app.update(Message::Tick);
        assert_eq!(app.github_epoch, epoch);
        app.refresh_due = Some(Instant::now() - Duration::from_millis(1));
        let _ = app.update(Message::Tick);
        assert_eq!(app.github_epoch, epoch + 1);
        assert!(app.refresh_due.is_none());
        for _ in 0..3 {
            let _ = app.update(Message::Tick);
            assert_eq!(app.github_epoch, epoch + 1);
        }
    }

    #[test]
    fn debug_logging_is_bounded_excludes_response_bodies_and_clears() {
        let mut app = app();
        let request = app
            .github
            .next_request(
                &app.preferences.github,
                app.preferences.poll_interval,
                Clock::now(),
            )
            .unwrap();
        for index in 0..105 {
            let _ = app.update(Message::GithubReply {
                epoch: app.github_epoch + 1,
                request: request.clone(),
                result: Ok(Response {
                    status: 200,
                    headers: std::collections::BTreeMap::from([(
                        "x-ratelimit-remaining".into(),
                        index.to_string(),
                    )]),
                    body: b"private-response-body".to_vec(),
                }),
            });
        }
        assert_eq!(app.debug_log.len(), 100);
        assert!(app.debug_log.front().unwrap().contains("remaining 104"));
        assert!(app.debug_log.back().unwrap().contains("remaining 5 "));
        assert!(app.debug_log.iter().all(|line| {
            line.contains(&request.endpoint) && !line.contains("private-response-body")
        }));
        let _ = app.update(Message::ClearDebug);
        assert!(app.debug_log.is_empty());
    }

    #[test]
    fn reset_recovers_an_offscreen_position() {
        let mut app = app();
        app.preferences.position = Some([-9000.0, 5000.0]);
        let _ = app.update(Message::ResetPosition);
        assert_eq!(app.preferences.position, Some([80.0, 80.0]));
    }

    #[test]
    fn settings_controls_filter_the_ticker_without_discarding_events() {
        let mut app = app();
        let _ = app.update(Message::Repository(197081291, false));
        assert_eq!(app.data.visible(&app.preferences.github, "").len(), 5);
        let _ = app.update(Message::EventType("PushEvent".into(), false));
        assert_eq!(app.data.visible(&app.preferences.github, "").len(), 4);
        let _ = app.update(Message::Actor(102, false));
        assert_eq!(app.data.visible(&app.preferences.github, "").len(), 2);
        let _ = app.update(Message::ResetFilters);
        assert_eq!(app.data.visible(&app.preferences.github, "").len(), 25);
        assert_eq!(app.data.events.len(), 25);
    }

    #[test]
    fn bulk_selection_applies_only_to_settings_search_matches() {
        let mut app = app();
        let _ = app.update(Message::SubscriptionQuery("  SAMPLE-ORG  ".into()));
        let _ = app.update(Message::BulkSelection(false));
        assert!(!app.preferences.github.repository_enabled(201));
        assert!(app.preferences.github.repository_enabled(197081291));
        assert!(app.query.is_empty());
    }

    #[test]
    fn filter_settings_and_window_state_survive_app_reconstruction() {
        let mut app = app();
        let _ = app.update(Message::Repository(201, false));
        let _ = app.update(Message::EventType("PushEvent".into(), false));
        let _ = app.update(Message::Actor(101, false));
        let preferences = app.preferences.clone();
        let restored = App::new(preferences, None, None);
        assert_eq!(restored.preferences, app.preferences);
        assert_eq!(
            restored
                .data
                .visible(&restored.preferences.github, "")
                .len(),
            20
        );
    }

    fn participation_restart(app: &App) -> App {
        let preferences: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&app.preferences).unwrap()).unwrap();
        assert_eq!(preferences, app.preferences);
        let mut restored = App::new(preferences, None, None);
        restored.show_all_events = true; // Keep dated subscription fixtures visible.
        assert_eq!(restored.preferences.github, app.preferences.github);
        restored
    }

    fn participation_response(body: serde_json::Value) -> Response {
        Response {
            status: 200,
            headers: Default::default(),
            body: serde_json::to_vec(&body).unwrap(),
        }
    }

    #[test]
    fn reset_display_never_restores_participation_or_watch() {
        let mut app = app();
        let _ = app.update(Message::Repository(201, false));
        let _ = app.update(Message::RepositoryWatch(201, false));
        let _ = app.update(Message::RepositoryParticipation(201, false));
        let _ = app.update(Message::OwnerWatch("iced-rs".into(), false));
        let _ = app.update(Message::OwnerParticipation("iced-rs".into(), false));
        let before = app
            .data
            .repositories
            .iter()
            .map(|repo| {
                (
                    repo.id,
                    app.preferences
                        .github
                        .repository_watched(repo.id, &repo.full_name),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let _ = app.update(Message::ResetFilters);
        assert!(
            !app.preferences
                .github
                .repository_participating(201, "sample-org/widget-api")
        );
        assert!(!app.preferences.github.owner_participating("iced-rs"));
        assert!(!app.preferences.github.owner_watched("iced-rs"));
        for repo in &app.data.repositories {
            assert_eq!(
                before[&repo.id],
                app.preferences
                    .github
                    .repository_watched(repo.id, &repo.full_name)
            );
        }
        let _ = app.update(Message::RepositoryParticipation(201, true));
        assert!(
            app.preferences
                .github
                .repository_allowed(201, "sample-org/widget-api")
        );
        assert!(
            !app.preferences
                .github
                .repository_watched(201, "sample-org/widget-api")
        );
        participation_restart(&app);
    }

    #[test]
    fn participation_disable_and_restart_restore_saved_display_and_watch_choices() {
        for owner_gate in [false, true] {
            for shown in [false, true] {
                for watched in [false, true] {
                    let mut app = app();
                    let _ = app.update(Message::Repository(201, shown));
                    let _ = app.update(Message::RepositoryWatch(201, watched));
                    let _ = app.update(if owner_gate {
                        Message::OwnerParticipation("SAMPLE-ORG".into(), false)
                    } else {
                        Message::RepositoryParticipation(201, false)
                    });
                    assert!(
                        !app.preferences
                            .github
                            .repository_participating(201, "sample-org/widget-api")
                    );
                    assert!(
                        !app.preferences
                            .github
                            .repository_allowed(201, "sample-org/widget-api")
                    );
                    assert!(
                        !app.preferences
                            .github
                            .repository_watched(201, "sample-org/widget-api")
                    );
                    assert_eq!(app.preferences.github.repository_enabled(201), shown);
                    assert_eq!(app.visible_events().len(), 20);
                    assert_eq!(app.data.events.len(), 25);
                    let mut restored = participation_restart(&app);
                    let _ = restored.update(if owner_gate {
                        Message::OwnerParticipation("sample-org".into(), true)
                    } else {
                        Message::RepositoryParticipation(201, true)
                    });
                    assert!(
                        restored
                            .preferences
                            .github
                            .repository_participating(201, "sample-org/widget-api")
                    );
                    assert_eq!(
                        restored
                            .preferences
                            .github
                            .repository_allowed(201, "sample-org/widget-api"),
                        shown
                    );
                    assert_eq!(
                        restored
                            .preferences
                            .github
                            .repository_watched(201, "sample-org/widget-api"),
                        watched
                    );
                    assert_eq!(restored.visible_events().len(), if shown { 25 } else { 20 });
                }
            }
        }
    }

    #[test]
    fn owner_display_show_watches_enabled_children_without_changing_disabled_selections() {
        for disabled_shown in [false, true] {
            for disabled_watched in [false, true] {
                let mut app = app();
                let _ = app.update(Message::Owner("iced-rs".into(), false));
                let _ = app.update(Message::OwnerWatch("iced-rs".into(), false));
                let _ = app.update(Message::Repository(389979314, disabled_shown));
                let _ = app.update(Message::RepositoryWatch(389979314, disabled_watched));
                let _ = app.update(Message::RepositoryParticipation(389979314, false));
                let _ = app.update(Message::Owner("ICED-RS".into(), true));
                // Display-show does not change the owner's future-watch baseline.
                assert!(!app.preferences.github.owner_watched("iced-rs"));
                for repo in &app.data.repositories {
                    if repo.owner() == "iced-rs" && repo.id != 389979314 {
                        assert!(
                            app.preferences
                                .github
                                .repository_allowed(repo.id, &repo.full_name)
                        );
                        assert!(
                            app.preferences
                                .github
                                .repository_watched(repo.id, &repo.full_name)
                        );
                    }
                }
                assert_eq!(
                    app.preferences.github.repository_enabled(389979314),
                    disabled_shown
                );
                let mut restored = participation_restart(&app);
                let _ = restored.update(Message::RepositoryParticipation(389979314, true));
                assert_eq!(
                    restored
                        .preferences
                        .github
                        .repository_allowed(389979314, "iced-rs/book"),
                    disabled_shown
                );
                assert_eq!(
                    restored
                        .preferences
                        .github
                        .repository_watched(389979314, "iced-rs/book"),
                    disabled_watched
                );
            }
        }
    }

    #[test]
    fn owner_display_hide_preserves_mixed_watch_choices_and_future_baseline() {
        for baseline in [false, true] {
            let mut app = app();
            let _ = app.update(Message::OwnerWatch("iced-rs".into(), baseline));
            let _ = app.update(Message::RepositoryWatch(197081291, true));
            let _ = app.update(Message::RepositoryWatch(389979314, false));
            let _ = app.update(Message::Owner("ICED-RS".into(), false));
            let restored = participation_restart(&app);
            assert_eq!(
                restored.preferences.github.owner_watched("iced-rs"),
                baseline
            );
            assert!(
                restored
                    .preferences
                    .github
                    .repository_watched(197081291, "iced-rs/iced")
            );
            assert!(
                !restored
                    .preferences
                    .github
                    .repository_watched(389979314, "iced-rs/book")
            );
            for repo in &restored.data.repositories {
                if repo.owner() == "iced-rs" {
                    assert!(
                        !restored
                            .preferences
                            .github
                            .repository_allowed(repo.id, &repo.full_name)
                    );
                }
            }
            assert_eq!(restored.visible_events().len(), 5);
            assert_eq!(restored.data.events.len(), 25);
        }
    }

    #[test]
    fn owner_watch_off_clears_disabled_children_and_future_discovery_baseline() {
        let mut app = app();
        let _ = app.update(Message::RepositoryParticipation(389979314, false));
        let _ = app.update(Message::OwnerWatch("ICED-RS".into(), false));
        let mut restored = participation_restart(&app);
        assert!(!restored.preferences.github.owner_watched("iced-rs"));
        let _ = restored.update(Message::RepositoryParticipation(389979314, true));
        for repo in &restored.data.repositories {
            if repo.owner() == "iced-rs" {
                assert!(
                    restored
                        .preferences
                        .github
                        .repository_allowed(repo.id, &repo.full_name)
                );
                assert!(
                    !restored
                        .preferences
                        .github
                        .repository_watched(repo.id, &repo.full_name)
                );
            }
        }
        let future = gh_ticker::sources::github::Repository {
            id: 999999,
            full_name: "iced-rs/future".into(),
        };
        assert!(
            restored
                .preferences
                .github
                .reconcile_repositories(&[future])
        );
        assert!(
            restored
                .preferences
                .github
                .repository_allowed(999999, "iced-rs/future")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_watched(999999, "iced-rs/future")
        );
        assert!(
            restored
                .preferences
                .github
                .repository_watched(201, "sample-org/widget-api")
        );
        assert_eq!(restored.visible_events().len(), 25);
    }

    #[test]
    fn owner_watch_on_only_changes_enabled_shown_children() {
        let mut app = app();
        let _ = app.update(Message::OwnerWatch("iced-rs".into(), false));
        let _ = app.update(Message::Repository(389979314, false));
        let _ = app.update(Message::RepositoryParticipation(316249229, false));
        let _ = app.update(Message::OwnerWatch("ICED-RS".into(), true));
        let mut restored = participation_restart(&app);
        assert!(restored.preferences.github.owner_watched("iced-rs"));
        assert!(
            restored
                .preferences
                .github
                .repository_watched(197081291, "iced-rs/iced")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_allowed(389979314, "iced-rs/book")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_watched(389979314, "iced-rs/book")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_participating(316249229, "iced-rs/iced_aw")
        );
        let _ = restored.update(Message::RepositoryParticipation(316249229, true));
        assert!(
            restored
                .preferences
                .github
                .repository_allowed(316249229, "iced-rs/iced_aw")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_watched(316249229, "iced-rs/iced_aw")
        );
    }

    #[test]
    fn actions_reenable_disabled_owner_and_children_without_changing_saved_choices() {
        let mut app = app();
        let _ = app.update(Message::Repository(389979314, false));
        let _ = app.update(Message::RepositoryWatch(197081291, false));
        let before = app.preferences.github.clone();
        let events = app.data.events.len();
        let _ = app.update(Message::SubscriptionQuery(" ICED-RS ".into()));
        let _ = app.update(Message::FilterAction(FilterAction::Disable(true)));
        assert!(!app.preferences.github.owner_participating("iced-rs"));
        assert!(
            app.preferences
                .github
                .repository_participating(201, "sample-org/widget-api")
        );
        let _ = app.update(Message::ShowDisabled(true));
        let disabled = app.preferences.github.clone();
        let _ = app.update(Message::FilterAction(FilterAction::ShowDisabled(false)));
        assert_eq!(app.preferences.github, disabled);

        // Exact child selection cannot override its parent's persistent gate.
        let _ = app.update(Message::SubscriptionQuery("iced-rs/book".into()));
        let _ = app.update(Message::FilterAction(FilterAction::Enable(true)));
        assert!(
            !app.preferences
                .github
                .repository_participating(389979314, "iced-rs/book")
        );
        assert!(!app.preferences.github.owner_participating("iced-rs"));
        // Owner name query provides the parent recovery path, including hidden children.
        let _ = app.update(Message::SubscriptionQuery("iced-rs".into()));
        let _ = app.update(Message::FilterAction(FilterAction::Enable(true)));
        assert_eq!(app.preferences.github, before);
        assert_eq!(app.data.events.len(), events);
        let restored = participation_restart(&app);
        assert!(
            !restored
                .preferences
                .github
                .repository_allowed(389979314, "iced-rs/book")
        );
        assert!(
            !restored
                .preferences
                .github
                .repository_watched(197081291, "iced-rs/iced")
        );
    }

    #[test]
    fn actions_use_complete_catalog_not_expansion_or_history_render_limit() {
        let mut app = app();
        let repos: Vec<_> = (0..HISTORY_PAGE_SIZE + 25)
            .map(|index| gh_ticker::sources::github::Repository {
                id: 900_000 + index as u64,
                full_name: format!("large-owner/match-{index}"),
            })
            .collect();
        app.data.repositories.extend(repos.clone());
        app.preferences
            .github
            .reconcile_repositories(&app.data.repositories);
        assert!(app.preferences.expanded_owners.is_empty());
        let _ = app.update(Message::SubscriptionQuery("large-owner/match-".into()));
        assert_eq!(app.matching_repositories().count(), repos.len());
        let _ = app.update(Message::FilterAction(FilterAction::Disable(true)));
        assert!(app.preferences.github.owner_participating("large-owner"));
        assert!(repos.iter().all(|repo| {
            !app.preferences
                .github
                .repository_participating(repo.id, &repo.full_name)
        }));
        let _ = app.update(Message::FilterAction(FilterAction::Enable(true)));
        assert!(repos.iter().all(|repo| {
            app.preferences
                .github
                .repository_participating(repo.id, &repo.full_name)
        }));
        let _ = app.update(Message::FilterAction(FilterAction::Hide(true)));
        assert!(repos.iter().all(|repo| {
            !app.preferences
                .github
                .repository_allowed(repo.id, &repo.full_name)
                && app
                    .preferences
                    .github
                    .repository_watched(repo.id, &repo.full_name)
        }));
        let _ = app.update(Message::FilterAction(FilterAction::Unwatch(true)));
        assert!(repos.iter().all(|repo| {
            !app.preferences
                .github
                .repository_watched(repo.id, &repo.full_name)
        }));
        let _ = app.update(Message::FilterAction(FilterAction::Show(true)));
        assert!(repos.iter().all(|repo| {
            app.preferences
                .github
                .repository_allowed(repo.id, &repo.full_name)
                && app
                    .preferences
                    .github
                    .repository_watched(repo.id, &repo.full_name)
        }));
        assert!(
            app.preferences
                .github
                .repository_allowed(201, "sample-org/widget-api")
        );
        assert!(
            app.preferences
                .github
                .repository_watched(201, "sample-org/widget-api")
        );
    }

    #[test]
    fn actions_empty_query_no_matches_and_unwatch_preserve_display_history_and_preferences() {
        for query in ["", "  ", "iced-rs/book", "missing-owner/no-matches"] {
            let mut app = app();
            let _ = app.update(Message::Repository(197081291, false));
            let _ = app.update(Message::RepositoryParticipation(389979314, false));
            let _ = app.update(Message::SubscriptionQuery(query.into()));
            let before = app.preferences.github.clone();
            let events: Vec<_> = app
                .data
                .events
                .iter()
                .map(|entry| entry.event.id().to_owned())
                .collect();
            let _ = app.update(Message::FilterAction(FilterAction::Unwatch(
                !query.trim().is_empty(),
            )));
            for repo in &app.data.repositories {
                assert_eq!(
                    app.preferences.github.repository_enabled(repo.id),
                    before.repository_enabled(repo.id)
                );
                assert_eq!(
                    app.preferences
                        .github
                        .repository_participating(repo.id, &repo.full_name),
                    before.repository_participating(repo.id, &repo.full_name)
                );
                if !repo.full_name.to_lowercase().contains(query.trim()) {
                    assert_eq!(
                        app.preferences
                            .github
                            .repository_watched(repo.id, &repo.full_name),
                        before.repository_watched(repo.id, &repo.full_name)
                    );
                }
            }
            assert_eq!(
                app.data
                    .events
                    .iter()
                    .map(|entry| entry.event.id().to_owned())
                    .collect::<Vec<_>>(),
                events
            );
            let mut restored = participation_restart(&app);
            // The saved watch-off preference also applies to disabled matches after recovery.
            let _ = restored.update(Message::RepositoryParticipation(389979314, true));
            if query.trim().is_empty() || query == "iced-rs/book" {
                assert!(
                    !restored
                        .preferences
                        .github
                        .repository_watched(389979314, "iced-rs/book")
                );
            }
            if query == "missing-owner/no-matches" {
                assert_eq!(app.preferences.github, before);
                for action in [
                    FilterAction::Enable(true),
                    FilterAction::Disable(true),
                    FilterAction::Show(true),
                    FilterAction::Hide(true),
                ] {
                    let _ = app.update(Message::FilterAction(action));
                    assert_eq!(app.preferences.github, before);
                }
            }
        }
        let mut app = app();
        let before = app.preferences.github.clone();
        let _ = app.update(Message::SubscriptionQuery(String::new()));
        let _ = app.update(Message::FilterAction(FilterAction::Disable(false)));
        assert!(app.data.repositories.iter().all(|repo| {
            !app.preferences
                .github
                .repository_participating(repo.id, &repo.full_name)
        }));
        let _ = app.update(Message::FilterAction(FilterAction::Enable(false)));
        assert_eq!(app.preferences.github, before);
    }

    #[test]
    fn searched_bulk_display_hide_preserves_watch_disabled_and_nonmatching_selections() {
        for query in ["  ICED-RS  ", ""] {
            for show_disabled in [false, true] {
                let mut app = app();
                let _ = app.update(Message::RepositoryWatch(197081291, false));
                let _ = app.update(Message::RepositoryParticipation(389979314, false));
                let _ = app.update(Message::OwnerParticipation("sample-org".into(), false));
                let _ = app.update(Message::ShowDisabled(show_disabled));
                let before = app.preferences.github.clone();
                let _ = app.update(Message::SubscriptionQuery(query.into()));
                let _ = app.update(Message::BulkSelection(false));
                assert_eq!(app.show_disabled, show_disabled);
                for repo in &app.data.repositories {
                    assert_eq!(
                        app.preferences
                            .github
                            .repository_watched(repo.id, &repo.full_name),
                        before.repository_watched(repo.id, &repo.full_name)
                    );
                    let affected = repo
                        .full_name
                        .to_lowercase()
                        .contains(query.trim().to_lowercase().as_str())
                        && before.repository_participating(repo.id, &repo.full_name);
                    assert_eq!(
                        app.preferences.github.repository_enabled(repo.id),
                        if affected {
                            false
                        } else {
                            before.repository_enabled(repo.id)
                        }
                    );
                }
                assert_eq!(
                    app.preferences.github.owner_watched("iced-rs"),
                    before.owner_watched("iced-rs")
                );
                let mut restored = participation_restart(&app);
                let _ = restored.update(Message::RepositoryParticipation(389979314, true));
                let _ = restored.update(Message::OwnerParticipation("sample-org".into(), true));
                assert!(
                    restored
                        .preferences
                        .github
                        .repository_allowed(389979314, "iced-rs/book")
                );
                assert!(
                    restored
                        .preferences
                        .github
                        .repository_watched(389979314, "iced-rs/book")
                );
                assert!(
                    restored
                        .preferences
                        .github
                        .repository_allowed(201, "sample-org/widget-api")
                );
                assert!(
                    restored
                        .preferences
                        .github
                        .repository_watched(201, "sample-org/widget-api")
                );
            }
        }
        // A participating nonmatch must also retain its display and watch choices.
        let mut app = app();
        let _ = app.update(Message::SubscriptionQuery("  ICED-RS  ".into()));
        let _ = app.update(Message::BulkSelection(false));
        assert!(
            app.preferences
                .github
                .repository_allowed(201, "sample-org/widget-api")
        );
        assert!(
            app.preferences
                .github
                .repository_watched(201, "sample-org/widget-api")
        );
        assert!(
            app.preferences
                .github
                .repository_watched(197081291, "iced-rs/iced")
        );
        assert_eq!(app.visible_events().len(), 5);
    }

    #[test]
    fn mock_catalog_reconciliation_keeps_new_children_disabled_after_owner_reenable() {
        let mut preferences = Preferences {
            live_github: false,
            ..Default::default()
        };
        preferences.github.set_owner_participating("ICED-RS", false);
        let app = App::new(preferences, None, None);
        let mut restored = participation_restart(&app);
        let _ = restored.update(Message::OwnerParticipation("iced-rs".into(), true));
        for repo in &restored.data.repositories {
            if repo.owner() == "iced-rs" {
                assert!(
                    !restored
                        .preferences
                        .github
                        .repository_participating(repo.id, &repo.full_name)
                );
                assert!(
                    !restored
                        .preferences
                        .github
                        .repository_watched(repo.id, &repo.full_name)
                );
            }
        }
        assert!(
            restored
                .preferences
                .github
                .repository_participating(201, "sample-org/widget-api")
        );
        assert_eq!(restored.visible_events().len(), 5);
    }

    // Exercise the real scheduler/reply boundary, never gh or an async runtime.
    fn discovery_reply(app: &mut App, step: u64, body: serde_json::Value, more: bool) {
        let base = Clock::now();
        let now = Clock {
            monotonic: base.monotonic + Duration::from_secs(step * 100),
            wall: base.wall + Duration::from_secs(step * 100),
        };
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, now)
            .unwrap();
        assert!(!request.is_event_feed());
        let mut response = participation_response(body);
        if more {
            response.headers.insert(
                "link".into(),
                "<https://api.github.com/user/repos?page=2>; rel=\"next\"".into(),
            );
        }
        let _ = app.update(Message::GithubReply {
            epoch: app.github_epoch,
            request,
            result: Ok(response),
        });
    }

    fn discovery_ids(app: &App) -> Vec<u64> {
        app.discovery_notices
            .iter(&app.data.repositories, &app.preferences.github)
            .map(|repo| repo.id)
            .collect()
    }

    #[test]
    fn discovery_initial_catalog_silent_refresh_notifies_after_inheritance_only() {
        let mut app = App::new(Preferences::default(), None, None);
        app.preferences.github.set_owner_watched("watched", true);
        app.preferences.github.set_owner_watched("other", false);
        app.preferences
            .github
            .set_owner_participating("disabled", false);
        discovery_reply(
            &mut app,
            1,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(&mut app, 2, serde_json::json!([]), false);
        assert!(discovery_ids(&app).is_empty());
        app.github.refresh();
        discovery_reply(
            &mut app,
            3,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            4,
            serde_json::json!([
                {"id":2,"full_name":"watched/new"},
                {"id":3,"full_name":"disabled/new"}
            ]),
            true,
        );
        assert!(discovery_ids(&app).is_empty());
        discovery_reply(
            &mut app,
            5,
            serde_json::json!([
                {"id":4,"full_name":"other/new"}
            ]),
            false,
        );
        assert_eq!(discovery_ids(&app), [4, 2]);
        assert!(app.preferences.github.repository_watched(2, "watched/new"));
        assert!(
            !app.preferences
                .github
                .repository_participating(3, "disabled/new")
        );
        assert!(!app.preferences.github.repository_watched(3, "disabled/new"));
        assert!(!app.preferences.github.repository_watched(4, "other/new"));
        let before = app.preferences.clone();
        let save_due = Some(Instant::now() + Duration::from_secs(60));
        app.save_due = save_due;
        let _ = app.update(Message::DismissDiscovery(4));
        assert_eq!(app.preferences, before);
        assert_eq!(app.save_due, save_due);
        assert_eq!(discovery_ids(&app), [2]);
        // Refresh is not a new session and cannot resurrect a dismissal.
        app.github.refresh();
        discovery_reply(
            &mut app,
            6,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            7,
            serde_json::json!([
                {"id":2,"full_name":"watched/renamed"},
                {"id":4,"full_name":"other/new"}
            ]),
            false,
        );
        assert_eq!(discovery_ids(&app), [2]);
    }

    #[test]
    fn discovery_stale_failed_partial_catalog_cannot_establish_baseline() {
        let mut app = App::new(Preferences::default(), None, None);
        discovery_reply(
            &mut app,
            1,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        let now = Clock::now();
        let now = Clock {
            monotonic: now.monotonic + Duration::from_secs(200),
            wall: now.wall + Duration::from_secs(200),
        };
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, now)
            .unwrap();
        let response = participation_response(serde_json::json!([{"id":2,"full_name":"org/old"}]));
        let _ = app.update(Message::GithubReply {
            epoch: app.github_epoch + 1,
            request: request.clone(),
            result: Ok(response.clone()),
        });
        assert!(!app.github.catalog_ready());
        assert!(discovery_ids(&app).is_empty());
        let mut malformed = response;
        malformed.body = b"not json".to_vec();
        let _ = app.update(Message::GithubReply {
            epoch: app.github_epoch,
            request,
            result: Ok(malformed),
        });
        assert!(!app.github.catalog_ready());
        app.github.refresh();
        discovery_reply(
            &mut app,
            3,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            4,
            serde_json::json!([{"id":3,"full_name":"org/partial"}]),
            true,
        );
        assert!(discovery_ids(&app).is_empty());
        // A refresh abandons the incomplete catalog; the first complete one stays silent.
        app.github.refresh();
        discovery_reply(
            &mut app,
            5,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            6,
            serde_json::json!([{"id":4,"full_name":"org/first"}]),
            false,
        );
        assert!(discovery_ids(&app).is_empty());
    }

    #[test]
    fn discovery_watch_rechecks_latest_catalog_and_parent_without_showing_or_dismissing() {
        let mut app = app();
        app.discovery_notices.observe(&[], &app.preferences.github);
        app.discovery_notices
            .observe(&app.data.repositories, &app.preferences.github);
        let repo = app.data.repositories[0].clone();
        app.preferences
            .github
            .set_repository_watched(repo.id, false);
        app.preferences.github.set_repository(repo.id, false);
        app.preferences
            .github
            .set_owner_participating(repo.owner(), false);
        let before = app.preferences.clone();
        let _ = app.update(Message::WatchDiscovery(repo.id));
        assert_eq!(app.preferences, before);
        app.preferences
            .github
            .set_owner_participating(repo.owner(), true);
        let removed = std::mem::take(&mut app.data.repositories);
        let before = app.preferences.clone();
        let _ = app.update(Message::WatchDiscovery(repo.id));
        assert_eq!(app.preferences, before);
        app.data.repositories = removed;
        let _ = app.update(Message::WatchDiscovery(repo.id));
        assert!(
            app.preferences
                .github
                .repository_watched(repo.id, &repo.full_name)
        );
        assert!(
            !app.preferences
                .github
                .repository_allowed(repo.id, &repo.full_name)
        );
        assert!(discovery_ids(&app).contains(&repo.id));
        assert!(!discovery_notice::can_watch(&repo, &app.preferences.github));
        // A queued duplicate activation must not even persist again.
        app.save_due = Some(Instant::now());
        let due = app.save_due;
        let _ = app.update(Message::WatchDiscovery(repo.id));
        assert_eq!(app.save_due, due);
    }

    #[test]
    fn discovery_plus_starts_collection_without_showing_activity_or_dismissing_notice() {
        let mut app = App::new(Preferences::default(), None, None);
        app.preferences.github.set_owner_watched("org", false);
        discovery_reply(
            &mut app,
            1,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(&mut app, 2, serde_json::json!([]), false);
        app.github.refresh();
        discovery_reply(
            &mut app,
            3,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            4,
            serde_json::json!([{"id":2,"full_name":"org/new"}]),
            false,
        );
        app.preferences.github.set_repository(2, false);
        let base = Clock::now();
        let now = Clock {
            monotonic: base.monotonic + Duration::from_secs(500),
            wall: base.wall + Duration::from_secs(500),
        };
        assert!(
            app.github
                .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                .is_none()
        );
        let _ = app.update(Message::WatchDiscovery(2));
        assert_eq!(discovery_ids(&app), [2]);
        assert!(!app.preferences.github.repository_allowed(2, "org/new"));
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, now)
            .unwrap();
        let (scope, kind) = request.resource_context().unwrap();
        assert_eq!(scope.repository_id, 2);
        assert_eq!(scope.repository_name, "org/new");
        assert_eq!(request.endpoint, kind.endpoint(&scope, 1).unwrap());
    }

    #[test]
    fn discovery_source_and_accepted_account_changes_start_silent_sessions() {
        let mut app = App::new(Preferences::default(), None, None);
        discovery_reply(
            &mut app,
            1,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(&mut app, 2, serde_json::json!([]), false);
        app.github.refresh();
        discovery_reply(
            &mut app,
            3,
            serde_json::json!({"id":1,"login":"test"}),
            false,
        );
        discovery_reply(
            &mut app,
            4,
            serde_json::json!([{"id":2,"full_name":"org/new"}]),
            false,
        );
        assert_eq!(discovery_ids(&app), [2]);
        app.github.refresh();
        discovery_reply(
            &mut app,
            5,
            serde_json::json!({"id":99,"login":"different"}),
            false,
        );
        assert!(discovery_ids(&app).is_empty());
        discovery_reply(
            &mut app,
            6,
            serde_json::json!([{"id":3,"full_name":"org/first"}]),
            false,
        );
        assert!(discovery_ids(&app).is_empty());
        // Mock/source changes reset both pending notices and the known-ID baseline.
        let _ = app.update(Message::LiveGithub(false));
        app.discovery_notices
            .observe(&app.data.repositories, &app.preferences.github);
        assert!(discovery_ids(&app).is_empty());
        app.discovery_notices.observe(&[], &app.preferences.github);
        app.data
            .repositories
            .push(gh_ticker::sources::github::Repository {
                id: 999,
                full_name: "org/mock-new".into(),
            });
        app.discovery_notices
            .observe(&app.data.repositories, &app.preferences.github);
        assert_eq!(discovery_ids(&app), [999]);
        let _ = app.update(Message::LiveGithub(false));
        assert!(discovery_ids(&app).is_empty());
        app.discovery_notices
            .observe(&app.data.repositories, &app.preferences.github);
        assert!(discovery_ids(&app).is_empty());
    }

    #[test]
    fn discovery_reconciles_only_complete_catalog_and_persists_before_event_polling() {
        let mut preferences = Preferences::default();
        preferences
            .github
            .set_owner_participating("sample-org", false);
        let mut app = App::new(preferences, None, None);
        let base = Clock::now();
        let mut now = base;
        for (index, body) in [
            serde_json::json!({"id":101,"login":"sample-alex"}),
            serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            serde_json::json!([{"id":202,"full_name":"sample-org/other"}]),
        ]
        .into_iter()
        .enumerate()
        {
            now = Clock {
                monotonic: base.monotonic + Duration::from_secs(index as u64 * 2),
                wall: base.wall + Duration::from_secs(index as u64 * 2),
            };
            let request = app
                .github
                .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                .unwrap();
            assert!(!request.is_event_feed());
            let mut response = participation_response(body);
            if index == 1 {
                response.headers.insert(
                    "link".into(),
                    "<https://api.github.com/user/repos?page=2>; rel=\"next\"".into(),
                );
            }
            // persist() clears this marker; no store or user configuration is touched.
            app.save_due = Some(Instant::now() + Duration::from_secs(60));
            let _ = app.update(Message::GithubReply {
                epoch: app.github_epoch,
                request,
                result: Ok(response),
            });
            assert_eq!(app.catalog_ready, index == 2);
            assert_eq!(app.save_due.is_none(), index == 2);
            assert!(app.github_task.is_none());
            if index < 2 {
                assert!(app.data.repositories.is_empty());
            }
        }
        assert_eq!(app.data.repositories.len(), 2);
        let mut restored = participation_restart(&app);
        let _ = restored.update(Message::OwnerParticipation("SAMPLE-ORG".into(), true));
        for repo in &app.data.repositories {
            assert!(
                !restored
                    .preferences
                    .github
                    .repository_participating(repo.id, &repo.full_name)
            );
        }
        let _ = app.update(Message::OwnerParticipation("sample-org".into(), true));
        now.monotonic += Duration::from_secs(2);
        now.wall += Duration::from_secs(2);
        assert!(
            app.github
                .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                .is_none()
        );
        let _ = app.update(Message::RepositoryParticipation(201, true));
        let request = app
            .github
            .next_request(&app.preferences.github, app.preferences.poll_interval, now)
            .unwrap();
        let (scope, kind) = request.resource_context().unwrap();
        assert_eq!(scope.repository_id, 201);
        assert_eq!(scope.repository_name, "sample-org/widget-api");
        assert_eq!(request.endpoint, kind.endpoint(&scope, 1).unwrap());
    }

    #[test]
    fn pending_reply_after_collection_off_on_is_archived_without_live_effects_or_sound() {
        for gate in 0..4 {
            let (path, archive) = test_archive(&format!("collection-off-on-{gate}"));
            let mut preferences = Preferences::default();
            preferences.sounds.enabled = true;
            preferences.sounds.global = Some("global.wav".into());
            let mut app = App::new(preferences, None, None);
            app.show_all_events = true; // Test raw-receipt readability, not their age.
            // This regression deliberately exercises the legacy Events-only protocol.
            app.github = LiveState::new(Clock::now());
            app.supplementary_events = false;
            app.event_archive = Some(archive);
            let base = Clock::now();
            for (index, body) in [
                serde_json::json!({"id":101,"login":"sample-alex"}),
                serde_json::json!([{"id":201,"full_name":"sample-org/widget-api"}]),
            ]
            .into_iter()
            .enumerate()
            {
                let now = Clock {
                    monotonic: base.monotonic + Duration::from_secs(index as u64 * 2),
                    wall: base.wall + Duration::from_secs(index as u64 * 2),
                };
                let request = app
                    .github
                    .next_request(&app.preferences.github, app.preferences.poll_interval, now)
                    .unwrap();
                let _ = app.update(Message::GithubReply {
                    epoch: app.github_epoch,
                    request,
                    result: Ok(participation_response(body)),
                });
            }
            let later = Clock {
                monotonic: base.monotonic + Duration::from_secs(5),
                wall: base.wall + Duration::from_secs(5),
            };
            let request = app
                .github
                .next_request(
                    &app.preferences.github,
                    app.preferences.poll_interval,
                    later,
                )
                .unwrap();
            assert!(request.is_event_feed());
            // Keep the pending task unpolled: no network or audio IO is performed.
            let (pending, handle) =
                Task::perform(std::future::pending::<()>(), |_| Message::Tick).abortable();
            app.github_task = Some(handle);
            let epoch = app.github_epoch;
            for enabled in [false, true] {
                let _ = app.update(match gate {
                    0 => Message::RepositoryWatch(201, enabled),
                    1 => Message::OwnerWatch("sample-org".into(), enabled),
                    2 => Message::RepositoryParticipation(201, enabled),
                    _ => Message::OwnerParticipation("sample-org".into(), enabled),
                });
                assert_eq!(app.github_epoch, epoch);
                assert!(app.github_task.is_some());
            }
            assert!(
                app.preferences
                    .github
                    .repository_watched(201, "sample-org/widget-api")
            );
            assert!(
                app.github
                    .next_request(
                        &app.preferences.github,
                        app.preferences.poll_interval,
                        later
                    )
                    .is_none()
            );
            let raw: serde_json::Value =
                serde_json::from_str(include_str!("../fixtures/sources/github/events/push.json"))
                    .unwrap();
            let mut response = participation_response(serde_json::json!([raw.clone()]));
            response.headers.insert("etag".into(), "stale-etag".into());
            let _ = app.update(Message::GithubReply {
                epoch,
                request,
                result: Ok(response),
            });
            assert!(app.github_task.is_none());
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            assert!(app.sound_task.is_none());
            assert!(app.sound_queue.is_empty());
            assert!(app.github.problem().is_none());
            assert_eq!(
                app.event_archive
                    .as_ref()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .recent("github", "live", 10)
                    .unwrap(),
                vec![raw.clone()]
            );
            assert!(
                app.data.events.is_empty(),
                "collection gate {gate}: discarded reply entered live data via archive refresh"
            );
            assert!(app.visible_events().is_empty());
            let next = Clock {
                monotonic: later.monotonic + Duration::from_secs(2),
                wall: later.wall + Duration::from_secs(2),
            };
            let fresh = app
                .github
                .next_request(&app.preferences.github, app.preferences.poll_interval, next)
                .unwrap();
            assert!(fresh.endpoint.ends_with("page=1"));
            assert!(fresh.etag.is_none());
            // Raw-only receipts and the next accepted response must all stay quiet.
            let raw_only = (0..5)
                .map(|index| {
                    let mut value = raw.clone();
                    value["id"] = serde_json::json!(format!("raw-only-{index}"));
                    value["created_at"] = serde_json::json!("2099-01-01T00:00:00Z");
                    value
                })
                .collect::<Vec<_>>();
            app.archive_events("live", &raw_only);
            let mut fresh_raw = raw;
            fresh_raw["id"] = serde_json::json!("fresh-after-rewatch");
            let _ = app.update(Message::GithubReply {
                epoch,
                request: fresh,
                result: Ok(participation_response(serde_json::json!([fresh_raw]))),
            });
            // Durable raw receipts remain readable history, not live arrivals.
            assert_eq!(app.data.events.len(), 7);
            assert_eq!(app.visible_events().len(), 7);
            assert!(app.arrivals.is_empty());
            assert!(!app.sound_playing);
            assert!(app.sound_task.is_none());
            assert!(app.sound_queue.is_empty());
            drop((pending, app));
            std::fs::remove_file(path).unwrap();
        }
    }
}

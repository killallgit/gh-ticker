use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gh_ticker::sound::{self, SoundMode, SoundTarget};
use gh_ticker::window_layout::{self, ContentPart, LayoutMeasurements, Surface};
use gh_ticker::{
    event_archive::{EventArchive, HistoryCursor},
    preferences::{Preferences, Store, ViewPreferences},
    sources::github::{
        Entry, EventOrigin, Feed, Filters, MockDataset,
        client::{Error, GhClient, Response},
        drilldown::{Drilldown, GroupKey, Grouping},
        live::{Clock, LiveState, PollInterval, Request},
    },
};
use iced::{Point, Size, Subscription, Task, Theme, window};
use std::path::PathBuf;

use crate::tray::{Action, Tray};

#[path = "app/arrival.rs"]
mod arrival;
#[path = "app/debug.rs"]
mod debug;
#[path = "app/event_icon.rs"]
mod event_icon;
#[path = "app/view.rs"]
mod view;

pub use gh_ticker::window_layout::BAR_HEIGHT;

#[derive(Clone, Copy)]
struct ResizeDrag {
    origin: Point,
    size: Size,
}

const HISTORY_PAGE_SIZE: usize = 100;
const FEED_SCROLL_ID: &str = "activity-feed";

struct History {
    feed: Feed,
    before: Option<HistoryCursor>,
    next: Option<HistoryCursor>,
    previous: Vec<Option<HistoryCursor>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Activity,
    Subscriptions,
    Settings,
}

pub struct App {
    data: Feed,
    query: String,
    grouping: Grouping,
    drill: Drilldown,
    preferences: Preferences,
    store: Option<Store>,
    window: Option<window::Id>,
    controls_window: Option<window::Id>,
    debug_window: Option<window::Id>,
    debug_log: VecDeque<String>,
    refresh_due: Option<Instant>,
    sound_warning: Option<String>,
    sound_picking: bool,
    sound_playing: bool,
    sound_queue: VecDeque<PathBuf>,
    sound_epoch: u64,
    sound_task: Option<iced::task::Handle>,
    page: Page,
    subscription_tab: SubscriptionTab,
    subscription_query: String,
    arrivals: std::collections::BTreeMap<String, Instant>,
    tray: Option<Tray>,
    warning: Option<String>,
    save_warning: Option<String>,
    save_due: Option<Instant>,
    github: LiveState,
    catalog_ready: bool,
    github_epoch: u64,
    github_task: Option<iced::task::Handle>,
    event_archive: Option<Arc<Mutex<EventArchive>>>,
    archive_warning: Option<String>,
    history: Option<History>,
    history_warning: Option<String>,
    archive_required: bool,
    unarchived: VecDeque<(String, Vec<serde_json::Value>)>,
    archive_retry_due: Option<Instant>,
    layout: LayoutMeasurements,
    actual_size: Size,
    requested_sizes: Vec<(Size, Instant)>,
    fit_due: Option<Instant>,
    monitor_height: Option<f32>,
    monitor_due: Option<Instant>,
    grip_pointer: Option<Point>,
    resize_drag: Option<ResizeDrag>,
}

pub use gh_ticker::preferences::SubscriptionTab;

#[derive(Debug, Clone)]
pub enum Message {
    Filter(String),
    OlderEvents,
    NewerEvents,
    Measured(Surface, ContentPart, Size),
    Monitor(Option<Size>),
    FitContent,
    GripPointer(Point),
    ResizeBegin,
    ResizePointer(Point),
    ResizeEnd,
    GroupBy(Grouping),
    DrillInto(GroupKey),
    ClearDrill(Grouping),
    ResetDrill,
    ResetView,
    ActivityEnabled(bool),
    LiveGithub(bool),
    PollInterval(PollInterval),
    RefreshGithub,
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
    ExpandOwner(String),
    ExpandRepository(u64),
    RepositoryKind(u64, String, bool),
    RepositoryKinds(u64, bool),
    EventType(String, bool),
    Actor(u64, bool),
    BulkSelection(bool),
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
        Self {
            data,
            query: preferences.view.query.clone(),
            grouping: preferences.view.grouping,
            drill: preferences.view.drill.clone(),
            store,
            window: None,
            controls_window: None,
            debug_window: None,
            debug_log: VecDeque::new(),
            refresh_due: None,
            sound_warning: None,
            sound_picking: false,
            sound_playing: false,
            sound_queue: VecDeque::new(),
            sound_epoch: 0,
            sound_task: None,
            page: Page::Activity,
            subscription_tab: preferences.subscriptions.tab,
            subscription_query: preferences
                .subscriptions
                .query(preferences.subscriptions.tab)
                .to_owned(),
            arrivals: Default::default(),
            tray: None,
            warning,
            save_warning: None,
            save_due: None,
            github: LiveState::new(Clock::now()),
            catalog_ready: false,
            github_epoch: 0,
            github_task: None,
            event_archive: None,
            archive_warning: None,
            history: None,
            history_warning: None,
            archive_required: false,
            unarchived: VecDeque::new(),
            archive_retry_due: None,
            layout: LayoutMeasurements::default(),
            actual_size: Self::initial_size(&preferences),
            requested_sizes: Vec::new(),
            fit_due: None,
            monitor_height: None,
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
        let mut app = Self::new(preferences, store, warning);
        app.event_archive = event_archive;
        app.archive_required = true;
        app.restore_events();
        app.archive_mocks();
        let task = app.poll_github();
        (app, task)
    }

    pub fn open_ticker(&mut self, settings: window::Settings) -> Task<Message> {
        // macOS otherwise merges decorated Controls/Debug windows into native tabs.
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
    pub fn controls_window_id(&self) -> Option<window::Id> {
        self.controls_window
    }
    pub fn debug_window_id(&self) -> Option<window::Id> {
        self.debug_window
    }

    pub fn debug_geometry(&self) -> String {
        let target = self.target_size();
        format!(
            "Ticker actual: {:.0}×{:.0}; target: {:.0}×{:.0}; saved height: {:?}",
            self.actual_size.width,
            self.actual_size.height,
            target.width,
            target.height,
            self.preferences.window.height
        )
    }

    pub fn title(&self, id: window::Id) -> String {
        if self.controls_window == Some(id) {
            "GH Ticker — Controls"
        } else if self.debug_window == Some(id) {
            "GH Ticker — Debug"
        } else if self.preferences.collapsed {
            return format!("GH Ticker — {}", self.collapsed_event_label());
        } else {
            "GH Ticker"
        }
        .into()
    }

    fn controls_size(&self) -> Size {
        let saved = &self.preferences.settings_window;
        let width = if saved.width.is_finite() && saved.width >= 640.0 {
            saved.width.clamp(640.0, 1600.0)
        } else {
            840.0
        };
        let height = saved
            .height
            .filter(|height| height.is_finite())
            .unwrap_or(640.0)
            .clamp(400.0, 1200.0);
        Size::new(width, height)
    }

    fn open_controls(&mut self, page: Page) -> Task<Message> {
        self.page = page;
        self.capture_view();
        if let Some(id) = self.controls_window_id() {
            return window::gain_focus(id);
        }
        let (id, task) = window::open(window::Settings {
            size: self.controls_size(),
            min_size: Some(Size::new(640.0, 400.0)),
            max_size: Some(Size::new(1600.0, 1200.0)),
            exit_on_close_request: false,
            ..Default::default()
        });
        self.controls_window = Some(id);
        task.discard()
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
        let (task, handle) = Task::perform(
            async move { sound::play(&path).await.map_err(|error| error.to_string()) },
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

    fn restore_events(&mut self) {
        self.arrivals.clear();
        self.history = None;
        self.history_warning = None;
        self.refresh_first_page();
    }

    fn load_history(
        &mut self,
        before: Option<HistoryCursor>,
        previous: Vec<Option<HistoryCursor>>,
    ) -> bool {
        let Some(archive) = &self.event_archive else {
            return false;
        };
        let result = archive
            .lock()
            .map_err(|_| std::io::Error::other("event archive lock poisoned"))
            .and_then(|mut archive| archive.github_page(before.as_ref(), HISTORY_PAGE_SIZE));
        match result {
            Ok(page) => {
                self.arrivals.clear();
                self.data.ingest(page.events.clone(), EventOrigin::Live);
                let mut feed = Feed::default();
                feed.ingest(page.events, EventOrigin::Live);
                self.history = Some(History {
                    feed,
                    before,
                    next: page.next,
                    previous,
                });
                self.history_warning = None;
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
        if let Some(handle) = self.github_task.take() {
            handle.abort();
        }
        self.github_epoch = self.github_epoch.wrapping_add(1);
    }

    fn poll_github(&mut self) -> Task<Message> {
        if !self.preferences.activity_enabled
            || !self.preferences.live_github
            || self.github_task.is_some()
            || self.refresh_due.is_some()
            || (self.archive_required && self.event_archive.is_none())
            || !self.unarchived.is_empty()
        {
            return Task::none();
        }
        let Some(request) = self.github.next_request(
            &self.preferences.github,
            self.preferences.poll_interval,
            Clock::now(),
        ) else {
            return Task::none();
        };
        self.log_debug(format!(
            "GET {} · {}",
            request.endpoint,
            if request.etag.is_some() {
                "conditional (ETag)"
            } else {
                "uncached"
            }
        ));
        let epoch = self.github_epoch;
        let (task, handle) = Task::perform(
            async move {
                let result = GhClient::default()
                    .get(&request.endpoint, request.etag.as_deref())
                    .await;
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
        if !self.preferences.activity_enabled {
            return Vec::new();
        }
        self.display_feed()
            .visible_in_catalog(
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
            .filter(|item| self.drill.matches(&item.event))
            .collect()
    }

    fn animate_arrivals(&mut self, previous: &std::collections::BTreeSet<String>) {
        let now = Instant::now();
        let arrivals: Vec<_> = self
            .visible_events()
            .into_iter()
            .filter(|entry| !previous.contains(entry.event.id()))
            .take(5)
            .map(|entry| (entry.event.id().to_owned(), now))
            .collect();
        self.arrivals.extend(arrivals);
    }

    fn source_label(&self) -> &'static str {
        if !self.preferences.activity_enabled {
            "Paused"
        } else if self.preferences.live_github {
            "GitHub"
        } else {
            "Offline mocks"
        }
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
        if !self.preferences.activity_enabled {
            return "Paused".into();
        }
        let label = self.visible_events().first().map_or_else(
            || "No activity to show".to_owned(),
            |entry| entry.event.title(),
        );
        if self.preferences.live_github {
            label
        } else {
            format!("Offline mocks · {label}")
        }
    }

    fn footer_label(&self, now: Clock) -> String {
        if self.preferences.collapsed {
            return self.collapsed_event_label();
        }
        if let Some(waiting) = self.collection_wait_status(now) {
            return waiting;
        }
        format!(
            "{}/{} · {}",
            self.visible_events().len(),
            self.display_feed().events.len(),
            self.source_label()
        )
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
        let [width, height] = self.layout.size(
            Surface::Stream,
            &self.preferences.window,
            self.preferences.collapsed,
            self.monitor_height,
        );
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

    fn resize(&mut self) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        let collapsed = self.preferences.collapsed;
        window::set_max_size(
            id,
            Some(Size::new(
                window_layout::MAX_WIDTH,
                window_layout::MAX_HEIGHT,
            )),
        )
        .chain(window::set_min_size(
            id,
            Some(Size::new(
                window_layout::MIN_WIDTH,
                if collapsed {
                    BAR_HEIGHT
                } else {
                    Surface::Stream.min_height()
                },
            )),
        ))
        .chain(window::set_max_size(
            id,
            Some(Size::new(
                window_layout::MAX_WIDTH,
                if collapsed {
                    BAR_HEIGHT
                } else {
                    window_layout::MAX_HEIGHT
                },
            )),
        ))
        .chain(self.resize_window())
    }

    fn remember_user_size(&mut self, size: Size) {
        let frame = &mut self.preferences.window;
        frame.width = size.width;
        if !self.preferences.collapsed {
            frame.height = Some(size.height);
        }
        self.save_due = Some(Instant::now() + Duration::from_millis(350));
    }

    fn auto_fit(&mut self) -> Task<Message> {
        if !self.arrivals.is_empty() {
            self.fit_due = Some(Instant::now() + Duration::from_millis(50));
            return Task::none();
        }
        if self
            .requested_sizes
            .last()
            .is_some_and(|(_, since)| since.elapsed() >= Duration::from_secs(1))
        {
            // Accept compositor constraints instead of repeatedly fighting its chosen size.
            self.requested_sizes.clear();
            self.remember_user_size(self.actual_size);
            return Task::none();
        }
        if !self.requested_sizes.is_empty() {
            self.fit_due = Some(Instant::now() + Duration::from_millis(150));
            return Task::none();
        }
        let target = self.target_size();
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
            Action::Show => {
                self.preferences.collapsed = false;
                self.persist();
                Task::batch([self.resize(), self.focus()])
            }
            Action::Settings => self.update(Message::Settings),
            Action::ResetPosition => self.update(Message::ResetPosition),
            Action::Quit => self.update(Message::Quit),
        }
    }

    fn focus(&self) -> Task<Message> {
        self.ticker_window_id()
            .map_or_else(Task::none, window::gain_focus)
    }

    fn bulk_selection(&mut self, enabled: bool) {
        let query = self.subscription_query.trim().to_lowercase();
        match self.subscription_tab {
            SubscriptionTab::Repositories => {
                for repo in &self.data.repositories {
                    if repo.full_name.to_lowercase().contains(&query) {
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
        self.persist();
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AnimationFrame => {
                self.arrivals
                    .retain(|_, start| start.elapsed() < arrival::DURATION);
            }
            Message::Measured(surface, part, size) => {
                if self.layout.record(surface, part, size.height) && surface == Surface::Stream {
                    self.fit_due = Some(Instant::now() + Duration::from_millis(50));
                }
            }
            Message::Monitor(size) => {
                self.monitor_height = size.map(|size| size.height);
                self.fit_due = Some(Instant::now());
            }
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
                    let size = Size::new(
                        (drag.size.width + point.x - drag.origin.x)
                            .clamp(window_layout::MIN_WIDTH, window_layout::MAX_WIDTH),
                        (drag.size.height + point.y - drag.origin.y)
                            .clamp(Surface::Stream.min_height(), window_layout::MAX_HEIGHT),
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
                    return iced::widget::operation::scroll_to(
                        FEED_SCROLL_ID,
                        iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                }
            }
            Message::Filter(query) => {
                self.query = query;
                self.capture_view();
                self.save_due = Some(Instant::now() + Duration::from_millis(350));
            }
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
                self.restore_events();
                self.archive_mocks();
                self.persist();
                return self.poll_github();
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
                let mut sound_ids = std::collections::BTreeSet::new();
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
                if request.is_event_feed()
                    && let Ok(response) = &result
                    && response.status == 200
                {
                    match serde_json::from_slice::<Vec<serde_json::Value>>(&response.body) {
                        Ok(events) => {
                            if epoch == self.github_epoch
                                && self.preferences.live_github
                                && self.preferences.activity_enabled
                                && self.preferences.sounds.enabled
                            {
                                let ids: Vec<_> = events
                                    .iter()
                                    .filter_map(|event| {
                                        event
                                            .get("id")
                                            .and_then(serde_json::Value::as_str)
                                            .map(str::to_owned)
                                    })
                                    .collect();
                                if let Some(archive) = &self.event_archive {
                                    match archive.lock().map_err(|_|std::io::Error::other("Archive lock poisoned")).and_then(|mut archive|archive.unseen_github_ids(&ids)) {
                                        Ok(ids)=>sound_ids=ids,
                                        Err(_)=>self.sound_warning=Some("Could not check event history; skipped sounds to avoid repeats".into()),
                                    }
                                }
                            }
                            self.archive_events("live", &events);
                        }
                        Err(_) => {
                            self.archive_warning =
                                Some("Could not decode received events for the archive".to_owned())
                        }
                    }
                }
                if epoch != self.github_epoch
                    || !self.preferences.live_github
                    || !self.preferences.activity_enabled
                {
                    return Task::none();
                }
                let previous = (request.is_event_feed()
                    && self.grouping == Grouping::All
                    && self
                        .history
                        .as_ref()
                        .is_none_or(|history| history.before.is_none()))
                .then(|| {
                    self.display_feed()
                        .events
                        .iter()
                        .map(|entry| entry.event.id().to_owned())
                        .collect::<std::collections::BTreeSet<_>>()
                });
                self.github_task = None;
                let accepted = self
                    .github
                    .finish(request, result, &mut self.data, Clock::now());
                // Keep the last complete catalog authoritative during subsequent refreshes.
                self.catalog_ready |= self.github.catalog_ready();
                self.refresh_first_page();
                if accepted && let Some(previous) = previous {
                    self.animate_arrivals(&previous);
                }
                if accepted {
                    return self.enqueue_event_sounds(&sound_ids);
                }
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
                self.persist();
            }
            Message::Owner(owner, enabled) => {
                self.preferences.github.set_owner(&owner, enabled);
                if enabled {
                    for repo in &self.data.repositories {
                        if repo.owner().eq_ignore_ascii_case(&owner) {
                            self.preferences.github.set_repository(repo.id, true);
                        }
                    }
                }
                self.persist();
            }
            Message::ExpandOwner(owner) => {
                let key = owner.to_ascii_lowercase();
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
            Message::ResetFilters => {
                self.preferences.github = Filters::default();
                self.persist();
            }
            Message::ToggleCollapsed => {
                self.preferences.collapsed = !self.preferences.collapsed;
                self.persist();
                return self.resize();
            }
            Message::Settings => return self.open_controls(Page::Settings),
            Message::Subscriptions => return self.open_controls(Page::Subscriptions),
            Message::Debug => {
                if let Some(id) = self.debug_window_id() {
                    return window::gain_focus(id);
                }
                let (id, task) = window::open(window::Settings {
                    size: Size::new(760.0, 460.0),
                    min_size: Some(Size::new(520.0, 300.0)),
                    exit_on_close_request: false,
                    ..Default::default()
                });
                self.debug_window = Some(id);
                return task.discard();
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
                return self.open_controls(Page::Subscriptions);
            }
            Message::Back => {
                self.page = Page::Activity;
                self.persist();
                return self
                    .controls_window
                    .take()
                    .map_or_else(Task::none, window::close);
            }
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
                if self.controls_window == Some(id) {
                    match event {
                        window::Event::CloseRequested => return self.update(Message::Back),
                        window::Event::Closed => {
                            self.controls_window = None;
                            self.page = Page::Activity;
                        }
                        window::Event::Resized(size) => {
                            self.preferences.settings_window.width = size.width;
                            self.preferences.settings_window.height = Some(size.height);
                            self.save_due = Some(Instant::now() + Duration::from_millis(350));
                        }
                        _ => {}
                    }
                    return Task::none();
                }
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
                self.arrivals
                    .retain(|_, start| start.elapsed() < arrival::DURATION);
                if !self.unarchived.is_empty() {
                    self.flush_archive();
                    if self.unarchived.is_empty() {
                        self.refresh_first_page();
                    }
                }
                if self.save_due.is_some_and(|due| Instant::now() >= due) {
                    self.persist();
                }
                if let Some(action) = self.tray.as_ref().and_then(Tray::poll) {
                    return self.action(action);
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
                return Task::batch([fit, self.poll_github(), monitor]);
            }
        }
        Task::none()
    }
}

pub fn theme(_: &App) -> Theme {
    view::theme()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_ticker::window_layout::HEIGHT;

    fn app() -> App {
        App::new(
            Preferences {
                live_github: false,
                ..Default::default()
            },
            None,
            None,
        )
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

    #[test]
    fn collapsed_bar_names_the_latest_visible_event_and_keeps_honest_fallbacks() {
        let mut app = app();
        let now = Clock::now();
        let newest = app.visible_events()[0].event.title();
        app.preferences.collapsed = true;
        assert_eq!(app.footer_label(now), format!("Offline mocks · {newest}"));
        assert_eq!(
            app.title(window::Id::unique()),
            format!("GH Ticker — Offline mocks · {newest}")
        );
        app.preferences.live_github = true;
        assert_eq!(app.footer_label(now), newest);
        let repo = app.visible_events()[0].event.repository_id();
        app.preferences.github.set_repository(repo, false);
        let next = app.visible_events()[0].event.title();
        assert_ne!(next, newest);
        assert_eq!(app.footer_label(now), next);
        app.query = "no-such-event-title-or-person".into();
        assert_eq!(app.footer_label(now), "No activity to show");
        app.preferences.activity_enabled = false;
        assert_eq!(app.footer_label(now), "Paused");
        app.preferences.collapsed = false;
        assert!(app.footer_label(now).ends_with("Paused"));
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
    fn arrival_limit_counts_new_items_not_existing_rows_ahead_of_them() {
        let mut app = app();
        let previous = app
            .visible_events()
            .into_iter()
            .take(5)
            .map(|entry| entry.event.id().to_owned())
            .collect();
        let next_id = app.visible_events()[5].event.id().to_owned();
        app.animate_arrivals(&previous);
        assert_eq!(app.arrivals.len(), 5);
        assert!(app.arrivals.contains_key(&next_id));
    }

    #[test]
    fn arrival_animation_defers_fit_but_keeps_the_latest_content_measurement() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.layout
            .record(Surface::Stream, ContentPart::Toolbar, 100.0);
        app.arrivals.insert("new".into(), Instant::now());
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Body,
            Size::new(420.0, 800.0),
        ));
        assert!(!app.layout.record(Surface::Stream, ContentPart::Body, 800.0));
        let _ = app.auto_fit();
        assert!(app.requested_sizes.is_empty());
        app.arrivals
            .insert("new".into(), Instant::now() - Duration::from_secs(1));
        let _ = app.update(Message::AnimationFrame);
        assert!(app.arrivals.is_empty());
        let _ = app.auto_fit();
        assert!(!app.requested_sizes.is_empty());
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
        assert_eq!(app.target_size(), Size::new(600.0, BAR_HEIGHT));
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
        assert_eq!(app.target_size(), first);
        assert_eq!(app.requested_sizes.len(), 1);
        app.preferences.window.width = first.width + 100.0;
        let second = app.target_size();
        let _ = app.resize();
        let _ = app.update(Message::Window(id, window::Event::Resized(first)));
        assert_eq!(app.requested_sizes.len(), 1);
        let _ = app.update(Message::Window(id, window::Event::Resized(second)));
        assert!(app.requested_sizes.is_empty());
        assert!(app.preferences.window.height.is_none());
        assert!(app.preferences.settings_window.height.is_none());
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
        app.actual_size = Size::new(420.0, BAR_HEIGHT);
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
    fn minus_collapses_ticker_without_closing_controls() {
        let mut app = app();
        let _ = app.update(Message::Settings);
        let controls = app.controls_window.unwrap();
        let _ = app.update(Message::ToggleCollapsed);
        assert_eq!(app.controls_window, Some(controls));
        assert_eq!(app.page, Page::Settings);
        assert!(app.preferences.collapsed);
        assert_eq!(app.height(), BAR_HEIGHT);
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
                assert_eq!(app.footer_label(later), expected);
                let _ = app.update(Message::Tick);
                assert!(app.github_task.is_none());
            }
            app.preferences.collapsed = true;
            assert_eq!(app.collection_wait_status(later).as_deref(), Some(expected));
            app.preferences.collapsed = false;
            let _ = app.update(Message::ActivityEnabled(false));
            assert!(app.footer_label(later).ends_with("Paused"));
            let _ = app.update(Message::ActivityEnabled(true));
            assert_eq!(app.footer_label(later), expected);
            let _ = app.update(Message::LiveGithub(false));
            assert!(app.footer_label(later).ends_with("Offline mocks"));
            let _ = app.update(Message::LiveGithub(true));
            assert_eq!(app.footer_label(later), expected);
            let _ = app.update(Message::RefreshGithub);
            app.refresh_due = Some(Instant::now() - Duration::from_millis(1));
            let _ = app.update(Message::Tick);
            assert_eq!(app.footer_label(later), expected);
            assert!(app.github_task.is_none());
        }
    }

    #[test]
    fn controls_tabs_do_not_block_ticker_polling_geometry_or_animations() {
        for message in [Message::Settings, Message::Subscriptions] {
            let mut app = app();
            app.preferences.live_github = true;
            app.window = Some(window::Id::unique());
            let size = app.target_size();
            let _ = app.update(message);
            assert_eq!(app.target_size(), size);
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
    fn received_batches_archive_before_validation_but_only_new_accepted_batches_play() {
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
                assert_eq!(app.sound_playing, !rejected && !reopened);
                assert_eq!(app.sound_task.is_some(), !rejected && !reopened);
                assert!(app.sound_queue.is_empty());
                if rejected || reopened {
                    assert!(app.arrivals.is_empty());
                }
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
            result: Err(Error::MissingGh),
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
            result: Err(Error::MissingGh),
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
        assert_eq!(app.height(), BAR_HEIGHT);
        assert_eq!(app.query, "session");
        assert!(!app.preferences.github.repository_enabled(201));
        assert_eq!(app.preferences.position, Some([130.0, 240.0]));
        let _ = app.update(Message::ToggleCollapsed);
        assert_eq!(app.height(), HEIGHT);
    }

    #[test]
    fn settings_and_back_leave_a_collapsed_ticker_unchanged() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        let _ = app.update(Message::ToggleCollapsed);
        let requests = app.requested_sizes.clone();
        let _ = app.update(Message::Settings);
        assert!(app.controls_window.is_some());
        assert!(app.preferences.collapsed);
        assert_eq!(app.height(), BAR_HEIGHT);
        assert_eq!(app.requested_sizes, requests);
        let _ = app.update(Message::Back);
        assert!(app.controls_window.is_none());
        assert_eq!(app.page, Page::Activity);
        assert!(app.preferences.collapsed);
        assert_eq!(app.height(), BAR_HEIGHT);
        assert_eq!(app.requested_sizes, requests);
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
        let controls = app.controls_window.unwrap();
        assert_ne!(controls, id);
        let _ = app.update(Message::SubscriptionQuery("iced".into()));
        let _ = app.update(Message::OpenTab(SubscriptionTab::Types));
        assert_eq!(app.controls_window, Some(controls));
        assert_eq!(app.page, Page::Subscriptions);
        let _ = app.update(Message::SubscriptionQuery("Push".into()));
        let preferences = app.preferences.clone();
        let visible: Vec<_> = app
            .visible_events()
            .iter()
            .map(|entry| entry.event.id().to_owned())
            .collect();
        assert!(!visible.is_empty());

        let geometry = app.target_size();
        let mut controls = Some(controls);
        let mut last_closed = None;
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
            if page == Page::Activity {
                assert!(app.controls_window.is_none());
                last_closed = controls.take();
            } else {
                let current = app.controls_window.unwrap();
                assert_ne!(current, id);
                if let Some(previous) = controls {
                    assert_eq!(current, previous);
                } else {
                    assert_ne!(Some(current), last_closed);
                }
                controls = Some(current);
            }
            assert_eq!(app.window, Some(id));
            assert_eq!(app.target_size(), geometry);
            assert!(app.requested_sizes.is_empty());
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
    fn native_auxiliary_close_leaves_ticker_and_other_window_alone() {
        for collapsed in [false, true] {
            for event in [window::Event::CloseRequested, window::Event::Closed] {
                for close_controls in [true, false] {
                    let mut app = app();
                    let ticker = window::Id::unique();
                    app.window = Some(ticker);
                    app.preferences.collapsed = collapsed;
                    let _ = app.update(Message::Settings);
                    let _ = app.update(Message::Debug);
                    let controls = app.controls_window.unwrap();
                    let debug = app.debug_window.unwrap();
                    assert_ne!(controls, ticker);
                    assert_ne!(debug, ticker);
                    assert_ne!(debug, controls);
                    let size = app.target_size();
                    let actual = app.actual_size;
                    let frame = app.preferences.window.clone();
                    let position = app.preferences.position;
                    let epoch = app.github_epoch;
                    let closing = if close_controls { controls } else { debug };
                    let _ = app.update(Message::Window(closing, event.clone()));
                    assert_eq!(app.window, Some(ticker));
                    assert_eq!(app.target_size(), size);
                    assert_eq!(app.actual_size, actual);
                    assert_eq!(app.preferences.window, frame);
                    assert_eq!(app.preferences.position, position);
                    assert_eq!(app.preferences.collapsed, collapsed);
                    assert_eq!(app.github_epoch, epoch);
                    assert!(app.requested_sizes.is_empty());
                    if close_controls {
                        assert!(app.controls_window.is_none());
                        assert_eq!(app.page, Page::Activity);
                        assert_eq!(app.debug_window, Some(debug));
                    } else {
                        assert!(app.debug_window.is_none());
                        assert_eq!(app.controls_window, Some(controls));
                        assert_eq!(app.page, Page::Settings);
                    }
                }
            }
        }
    }

    #[test]
    fn native_auxiliary_geometry_is_isolated_from_ticker() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        app.preferences.window.width = 510.0;
        app.preferences.window.height = Some(330.0);
        app.preferences.position = Some([120.0, 140.0]);
        let _ = app.update(Message::Settings);
        let _ = app.update(Message::Debug);
        let controls = app.controls_window.unwrap();
        let debug = app.debug_window.unwrap();
        let actual = app.actual_size;
        let size = app.target_size();
        let frame = app.preferences.window.clone();
        let _ = app.update(Message::Window(
            controls,
            window::Event::Resized(Size::new(920.0, 720.0)),
        ));
        assert_eq!(app.preferences.settings_window.width, 920.0);
        assert_eq!(app.preferences.settings_window.height, Some(720.0));
        assert!(app.save_due.is_some());
        let preferences = app.preferences.clone();
        for id in [controls, debug, window::Id::unique()] {
            let _ = app.update(Message::Window(
                id,
                window::Event::Moved(Point::new(900.0, 800.0)),
            ));
        }
        for id in [debug, window::Id::unique()] {
            let _ = app.update(Message::Window(
                id,
                window::Event::Resized(Size::new(1000.0, 800.0)),
            ));
        }
        let unknown = window::Id::unique();
        let epoch = app.github_epoch;
        let _ = app.update(Message::Window(unknown, window::Event::CloseRequested));
        let _ = app.update(Message::Window(unknown, window::Event::Closed));
        assert_eq!(app.github_epoch, epoch);
        assert_eq!(app.preferences, preferences);
        assert_eq!(app.preferences.window, frame);
        assert_eq!(app.actual_size, actual);
        assert_eq!(app.target_size(), size);
        assert_eq!(app.controls_window, Some(controls));
        assert_eq!(app.debug_window, Some(debug));
        assert!(app.requested_sizes.is_empty());
        assert!(app.fit_due.is_none());
        assert!(app.monitor_due.is_none());
    }

    #[test]
    fn debug_reuses_its_window_and_close_debug_leaves_controls_open() {
        let mut app = app();
        app.window = Some(window::Id::unique());
        let _ = app.update(Message::Settings);
        let controls = app.controls_window;
        let ticker = app.window;
        let size = app.target_size();
        let _ = app.update(Message::Debug);
        let debug = app.debug_window.unwrap();
        let _ = app.update(Message::Debug);
        assert_eq!(app.debug_window, Some(debug));
        let _ = app.update(Message::CloseDebug);
        assert!(app.debug_window.is_none());
        assert_eq!(app.controls_window, controls);
        assert_eq!(app.page, Page::Settings);
        assert_eq!(app.window, ticker);
        assert_eq!(app.target_size(), size);
        let _ = app.update(Message::Debug);
        assert_ne!(app.debug_window.unwrap(), debug);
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
}

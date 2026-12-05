//! Opt-in captures only. Never run without approval: windows can disrupt mouse/focus.
#[path = "../src/app.rs"]
mod app;
#[path = "../src/tray.rs"]
mod tray;

use app::{App, Message as AppMessage, SubscriptionTab};
use gh_ticker::{preferences::Preferences, window_layout};
use iced::{Element, Subscription, Task, window};
use std::{collections::VecDeque, io::Write, time::Duration};

enum Step {
    Wait,
    Change(Vec<AppMessage>),
    Capture(&'static str, bool),
}
fn steps() -> VecDeque<Step> {
    use AppMessage::*;
    use Step::*;
    if let Ok(scenario) = std::env::var("GH_TICKER_UI_BUDGET") {
        let names = match scenario.as_str() {
            "known" => ["budget-known", "budget-known-later", "budget-known-bar"],
            "unknown" => [
                "budget-unknown",
                "budget-unknown-later",
                "budget-unknown-bar",
            ],
            _ => panic!("budget fixture must be known or unknown"),
        };
        return VecDeque::from([
            Wait,
            Capture(names[0], false),
            Wait,
            Capture(names[1], false),
            Change(vec![ToggleCollapsed]),
            Capture(names[2], true),
        ]);
    }
    if std::env::var_os("GH_TICKER_UI_SHORT").is_some() {
        return VecDeque::from([Wait, Wait, Wait, Capture("geometry", false)]);
    }
    let mut steps = VecDeque::from([
        Capture("ticker", false),
        Change(vec![Filter("sample-alex".into())]),
        Capture("search", false),
        Change(vec![Filter("no-such-event".into())]),
        Capture("empty-search", false),
        Change(vec![Filter(String::new()), Repository(197081291, false)]),
        Capture("repo-filtered", false),
        Change(vec![
            EventType("PushEvent".into(), false),
            Actor(102, false),
        ]),
        Capture("combined-filters", false),
        Change(vec![Repository(201, false)]),
        Capture("empty-settings", false),
        Change(vec![ResetFilters, ToggleCollapsed]),
        Capture("bar", true),
        Change(vec![Subscriptions]),
        Capture("repositories", false),
        Change(vec![
            ExpandOwner("sample-org".into()),
            ExpandRepository(201),
        ]),
        Capture("repository-types", false),
        Change(vec![
            SubscriptionQuery("iced-rs/iced".into()),
            BulkSelection(false),
        ]),
        Capture("repo-selection", false),
        Change(vec![OpenTab(SubscriptionTab::Types)]),
        Capture("event-types", false),
        Change(vec![
            SubscriptionQuery("PullRequestReview".into()),
            BulkSelection(false),
        ]),
        Capture("type-selection", false),
        Change(vec![
            OpenTab(SubscriptionTab::People),
            SubscriptionQuery("sample".into()),
        ]),
        Capture("people", false),
        Change(vec![SubscriptionQuery("no-such-actor".into())]),
        Capture("empty-catalog-search", false),
        Change(vec![Settings]),
        Capture("app-settings", false),
        Change(vec![SoundMode(gh_ticker::sound::SoundMode::PerEventType)]),
        Capture("individual-sounds", false),
        Change(vec![Debug]),
        Capture("debug", false),
        Change(vec![CloseDebug]),
        Capture("settings-after-debug-close", false),
        Change(vec![Back]),
        Capture("restored-bar", true),
    ]);
    if std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some() {
        steps.push_front(Wait);
        steps.push_front(Wait);
        steps.extend([
            Change(vec![RefreshGithub, RefreshGithub, RefreshGithub]),
            Wait,
            Wait,
            Wait,
            Wait,
            Wait,
            Change(vec![Debug]),
            Capture("debug-conditional-and-451", false),
            Change(vec![CloseDebug]),
        ]);
    }
    steps
}
struct Check {
    app: App,
    window: Option<window::Id>,
    steps: VecDeque<Step>,
    capturing: bool,
}
#[derive(Debug, Clone)]
enum Message {
    App(AppMessage),
    Advance,
    Captured(&'static str, bool, window::Screenshot),
}
impl Check {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::App(message) => {
                // Allow layout feedback, not accidental pointer/key actions during a capture.
                if !matches!(
                    message,
                    AppMessage::Window(_, _)
                        | AppMessage::Measured(_, _, _)
                        | AppMessage::Monitor(_)
                        | AppMessage::Tick
                        | AppMessage::AnimationFrame
                        | AppMessage::SoundFinished(..)
                        | AppMessage::GithubReply { .. }
                ) {
                    return Task::none();
                }
                if let AppMessage::Window(
                    id,
                    event @ (window::Event::Opened { .. } | window::Event::Resized(_)),
                ) = &message
                {
                    println!("Native window {id:?}: {event:?}");
                }
                if let AppMessage::Measured(surface, part, size) = &message {
                    println!("Measured {surface:?} {part:?}: {size:?}");
                }
                self.app.update(message).map(Message::App)
            }
            Message::Advance => {
                if self.capturing {
                    return Task::none();
                }
                let Some(id) = self.window else {
                    return Task::none();
                };
                match self.steps.pop_front() {
                    Some(Step::Capture(name, collapsed)) => {
                        println!("{name}: {}", self.app.debug_geometry());
                        self.capturing = true;
                        let id = if collapsed {
                            id
                        } else if name.starts_with("debug") {
                            self.app.debug_window_id().expect("Debug window opened")
                        } else {
                            self.app.controls_window_id().unwrap_or(id)
                        };
                        window::screenshot(id)
                            .map(move |image| Message::Captured(name, collapsed, image))
                    }
                    Some(Step::Wait) => Task::none(),
                    Some(Step::Change(messages)) => Task::batch(
                        messages
                            .into_iter()
                            .map(|message| self.app.update(message).map(Message::App)),
                    ),
                    None => iced::exit(),
                }
            }
            Message::Captured(name, collapsed, image) => {
                self.capturing = false;
                let logical_width = image.size.width as f32 / image.scale_factor;
                let logical_height = image.size.height as f32 / image.scale_factor;
                assert!(
                    (window_layout::MIN_WIDTH..=window_layout::MAX_WIDTH).contains(&logical_width)
                );
                if name == "debug" {
                    assert_eq!(
                        (logical_width, logical_height),
                        (760.0, 460.0),
                        "Debug must remain an independent native window, not an automatically merged macOS tab"
                    );
                }
                if name == "settings-after-debug-close" {
                    assert_eq!((logical_width, logical_height), (840.0, 640.0));
                }
                if name == "geometry" && std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some() {
                    assert!(
                        logical_height < 400.0,
                        "Two fixture rows should fit naturally, not fill the startup viewport"
                    );
                }
                if collapsed {
                    assert!((logical_height - window_layout::BAR_HEIGHT).abs() <= 1.0);
                } else {
                    assert!((128.0..=window_layout::MAX_HEIGHT).contains(&logical_height));
                }
                let directory = std::path::Path::new("/tmp/gh-ticker-visual");
                std::fs::create_dir_all(directory).unwrap();
                let mut file =
                    std::fs::File::create(directory.join(format!("{name}.ppm"))).unwrap();
                write!(
                    file,
                    "P6\n{} {}\n255\n",
                    image.size.width, image.size.height
                )
                .unwrap();
                let rgb: Vec<u8> = image
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|pixel| pixel[..3].iter().copied())
                    .collect();
                file.write_all(&rgb).unwrap();
                println!(
                    "Captured {name}: {} × {}",
                    image.size.width, image.size.height
                );
                Task::none()
            }
        }
    }
    fn view(&self, id: window::Id) -> Element<'_, Message> {
        self.app.view(id).map(Message::App)
    }
    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            self.app.subscription().map(Message::App),
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Advance),
        ])
    }
}
fn main() -> iced::Result {
    if !std::env::args().any(|argument| argument == "--allow-gui") {
        eprintln!(
            "GUI checks are paused. Ask for approval before --allow-gui; these windows can disrupt mouse/focus."
        );
        return Ok(());
    }
    iced::daemon(
        || {
            let live = std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some();
            let mut preferences = Preferences {
                live_github: live,
                ..Default::default()
            };
            if live {
                preferences.poll_interval =
                    gh_ticker::sources::github::live::PollInterval::try_from(30).unwrap();
            }
            if let Some(path) = std::env::var_os("GH_TICKER_UI_SOUND") {
                preferences.sounds.enabled = true;
                preferences.sounds.global = Some(path.into());
            }
            let archive = std::env::var_os("GH_TICKER_UI_ARCHIVE").map(|path| {
                std::sync::Arc::new(std::sync::Mutex::new(
                    gh_ticker::event_archive::EventArchive::open(path).unwrap(),
                ))
            });
            if std::env::var_os("GH_TICKER_UI_BUDGET").is_some() {
                preferences.window.width = window_layout::MIN_WIDTH;
            }
            let width = preferences.window.width;
            let (mut app, boot_task) = App::boot(preferences, None, None, archive);
            let open_task = app.open_ticker(window::Settings {
                size: iced::Size::new(width, window_layout::HEIGHT),
                decorations: false,
                resizable: true,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            });
            let window = app.ticker_window_id();
            (
                Check {
                    app,
                    window,
                    steps: steps(),
                    capturing: false,
                },
                Task::batch([boot_task, open_task]).map(Message::App),
            )
        },
        Check::update,
        Check::view,
    )
    .title(|state: &Check, id| state.app.title(id))
    .theme(|state: &Check, _id| app::theme(&state.app))
    .subscription(Check::subscription)
    .run()
}

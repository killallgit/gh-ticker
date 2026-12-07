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
    CaptureNextPresented(&'static str),
    WaitForPresented(usize),
    ScrollSettings(bool),
    ResizeConfiguration,
}
fn steps() -> VecDeque<Step> {
    use AppMessage::*;
    use Step::*;
    if std::env::var_os("GH_TICKER_UI_BURST").is_some() {
        return VecDeque::from([
            CaptureNextPresented("burst-early"),
            CaptureNextPresented("burst-middle"),
            CaptureNextPresented("burst-progress"),
            CaptureNextPresented("burst-later"),
            WaitForPresented(6),
            Wait,
            Wait,
            Capture("burst-complete", false),
        ]);
    }
    if std::env::var_os("GH_TICKER_UI_ACTIONS_CHECK").is_some() {
        return VecDeque::from([
            Change(vec![
                Subscriptions,
                OpenTab(SubscriptionTab::Repositories),
                ToggleFilterActions,
            ]),
            Wait,
            Capture("actions-minimum", false),
        ]);
    }
    if std::env::var_os("GH_TICKER_UI_NAVIGATION_CHECK").is_some() {
        return VecDeque::from([
            Wait,
            Wait,
            Change(vec![Filter("session".into())]),
            Capture("navigation-activity", false),
            Change(vec![Subscriptions, SubscriptionQuery("iced".into())]),
            Capture("navigation-repositories", false),
            Change(vec![
                OpenTab(SubscriptionTab::Types),
                SubscriptionQuery("Push".into()),
            ]),
            Capture("navigation-types", false),
            Change(vec![
                OpenTab(SubscriptionTab::People),
                SubscriptionQuery("sample".into()),
            ]),
            Capture("navigation-people", false),
            Change(vec![OpenTab(SubscriptionTab::Repositories)]),
            Capture("navigation-repositories-restored", false),
            Change(vec![OpenTab(SubscriptionTab::Types)]),
            Capture("navigation-types-restored", false),
            Change(vec![OpenTab(SubscriptionTab::People)]),
            Capture("navigation-people-restored", false),
            Change(vec![Settings]),
            Capture("navigation-settings", false),
            Change(vec![SettingsQuery("Sound mode".into())]),
            Capture("navigation-settings-match", false),
            Change(vec![SettingsQuery("no-such-setting".into())]),
            Capture("navigation-settings-no-match", false),
            Change(vec![
                SoundMode(gh_ticker::sound::SoundMode::AllEvents),
                SettingsQuery("PushEvent".into()),
            ]),
            Capture("navigation-settings-push-all", false),
            Change(vec![SoundMode(gh_ticker::sound::SoundMode::PerEventType)]),
            Wait,
            Capture("navigation-settings-push-types", false),
            Change(vec![SoundMode(gh_ticker::sound::SoundMode::AllEvents)]),
            Capture("navigation-settings-push-all-restored", false),
            Change(vec![SettingsQuery(String::new())]),
            Capture("navigation-settings-clear", false),
            ResizeConfiguration,
            Wait,
            Capture("navigation-settings-resized", false),
            Change(vec![ToggleCollapsed]),
            Capture("navigation-settings-collapsed", true),
            Change(vec![ToggleCollapsed]),
            Capture("navigation-settings-expanded", false),
            Change(vec![Subscriptions, OpenTab(SubscriptionTab::Repositories)]),
            Capture("navigation-filters-resized", false),
            Change(vec![ToggleFilterActions]),
            Capture("navigation-filters-actions-open", false),
            Change(vec![ToggleFilterActions]),
            Capture("navigation-filters-actions-closed", false),
            Change(vec![Back]),
            Capture("navigation-activity-restored", false),
        ]);
    }
    if std::env::var_os("GH_TICKER_UI_SUBSCRIPTIONS_CHECK").is_some() {
        return VecDeque::from([
            Change(vec![Subscriptions, ExpandOwner("sample-org".into())]),
            Capture("watch-on", false),
            Change(vec![RepositoryWatch(201, false)]),
            Capture("watch-off-shown", false),
            Change(vec![Repository(201, false), RepositoryWatch(201, true)]),
            Capture("watch-on-hidden", false),
            Change(vec![RepositoryParticipation(201, false)]),
            Capture("participation-disabled", false),
            Change(vec![ShowDisabled(true)]),
            Capture("show-disabled", false),
            Change(vec![
                RepositoryParticipation(201, true),
                Repository(201, true),
            ]),
            Capture("participation-restored", false),
            Change(vec![OwnerWatch("sample-org".into(), false)]),
            Capture("owner-watch-off", false),
            Change(vec![OwnerWatch("sample-org".into(), true)]),
            Capture("owner-watch-on", false),
        ]);
    }
    if let Ok(size) = std::env::var("GH_TICKER_UI_SETTINGS_CHECK") {
        let names = match size.as_str() {
            "default" => ["settings-default", "settings-types", "settings-bottom"],
            "minimum" => [
                "settings-minimum",
                "settings-types-minimum",
                "settings-bottom-minimum",
            ],
            _ => panic!("settings size must be default or minimum"),
        };
        return VecDeque::from([
            Change(vec![Settings]),
            Wait,
            Capture(names[0], false),
            Change(vec![SoundMode(gh_ticker::sound::SoundMode::PerEventType)]),
            Capture(names[1], false),
            ScrollSettings(true),
            Capture(names[2], false),
        ]);
    }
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
        Capture("restored-ticker", false),
    ]);
    if std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some() {
        steps.push_front(WaitForPresented(1));
        steps.push_front(Capture("baseline-quiet", false));
        steps.push_front(Wait);
        steps.push_front(Wait);
        steps.extend([
            Change(vec![RefreshGithub, RefreshGithub, RefreshGithub]),
            Wait,
            Wait,
            Wait,
            Wait,
            Wait,
            Wait,
            Wait,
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
fn expected_page(name: &str) -> Option<&'static str> {
    match name {
        "actions-minimum"
        | "repositories"
        | "repository-types"
        | "repo-selection"
        | "event-types"
        | "type-selection"
        | "people"
        | "empty-catalog-search"
        | "watch-on"
        | "watch-off-shown"
        | "watch-on-hidden"
        | "participation-disabled"
        | "show-disabled"
        | "participation-restored"
        | "owner-watch-off"
        | "owner-watch-on"
        | "navigation-repositories"
        | "navigation-types"
        | "navigation-people"
        | "navigation-repositories-restored"
        | "navigation-types-restored"
        | "navigation-people-restored"
        | "navigation-filters-resized"
        | "navigation-filters-actions-open"
        | "navigation-filters-actions-closed" => Some("Filters"),
        "app-settings" | "individual-sounds" | "debug" | "settings-after-debug-close" => {
            Some("Settings")
        }
        name if name.starts_with("settings-") || name.starts_with("navigation-settings") => {
            Some("Settings")
        }
        _ => None,
    }
}

fn resized_configuration_capture(name: &str) -> bool {
    matches!(
        name,
        "navigation-settings-resized"
            | "navigation-settings-collapsed"
            | "navigation-settings-expanded"
            | "navigation-filters-resized"
            | "navigation-filters-actions-open"
            | "navigation-filters-actions-closed"
    )
}

#[test]
fn actions_captures_keep_the_explicitly_resized_configuration_frame() {
    for name in [
        "navigation-filters-actions-open",
        "navigation-filters-actions-closed",
    ] {
        assert!(resized_configuration_capture(name));
        assert_eq!(expected_page(name), Some("Filters"));
    }
    assert!(!resized_configuration_capture("navigation-settings"));
    assert!(!resized_configuration_capture("actions-minimum"));
    assert_eq!(expected_page("actions-minimum"), Some("Filters"));
}

struct Check {
    app: App,
    window: Option<window::Id>,
    steps: VecDeque<Step>,
    capturing: bool,
    monitor: Option<iced::Size>,
    settings_match: Option<(String, usize, Option<f32>)>,
    activity_size: Option<(f32, f32)>,
    last_captured_presented: usize,
}

// Reuse the existing App diagnostic rather than adding production test hooks.
fn presented_count(geometry: &str) -> usize {
    geometry
        .rsplit_once("; presented: ")
        .expect("App geometry must include the presented count")
        .1
        .parse()
        .expect("App presented count must be numeric")
}

#[test]
fn presented_count_uses_the_existing_app_diagnostic() {
    assert_eq!(
        presented_count(
            "Ticker actual: 420×257; target: 420×257; saved height: None; presented: 6"
        ),
        6
    );
}

#[derive(Debug, Clone)]
enum Message {
    App(AppMessage),
    Advance,
    NativeWindowProof {
        name: &'static str,
        collapsed: bool,
        capture_id: window::Id,
        proofs: Vec<NativeWindowProof>,
    },
    Captured(&'static str, bool, iced::Size, window::Screenshot),
}

#[derive(Debug, Clone)]
struct NativeWindowProof {
    id: window::Id,
    #[cfg(target_os = "macos")]
    address: usize,
}

fn prove_native_window(id: window::Id) -> Task<NativeWindowProof> {
    window::run(id, move |handle| {
        #[cfg(target_os = "macos")]
        {
            use iced::window::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use objc2::MainThreadMarker;
            use objc2_app_kit::NSWindow;

            let mtm = MainThreadMarker::new().expect("Native proof must run on the UI thread");
            // NSRunningApplication is the OS-facing identity used by window managers,
            // not merely the identifier written in our fixture's Info.plist.
            // SAFETY: AppKit is loaded and this callback runs on the UI thread.
            // Each selector has its documented object/C-string return type; all
            // nullable results are checked and the string is copied while live.
            let bundle_id = unsafe {
                let class = objc2::runtime::AnyClass::get(c"NSRunningApplication")
                    .expect("AppKit must provide NSRunningApplication");
                let application: *mut objc2::runtime::AnyObject =
                    objc2::msg_send![class, currentApplication];
                let application = application.as_ref().expect("Current running application");
                let identifier: *mut objc2::runtime::AnyObject =
                    objc2::msg_send![application, bundleIdentifier];
                identifier.as_ref().map(|identifier| {
                    let utf8: *const std::ffi::c_char = objc2::msg_send![identifier, UTF8String];
                    assert!(!utf8.is_null(), "Bundle identifier must have UTF-8 bytes");
                    // Copy while the autoreleased NSString and its bytes are live in
                    // this UI-thread callback. No Objective-C pointers escape.
                    std::ffi::CStr::from_ptr(utf8)
                        .to_str()
                        .expect("Bundle identifier must be UTF-8")
                        .to_owned()
                })
            };
            println!("Native application bundle identifier: {bundle_id:?}");
            if let Some(expected) = std::env::var_os("GH_TICKER_UI_EXPECT_BUNDLE_ID") {
                assert_bundle_identity(
                    expected.to_str().expect("Expected bundle ID must be UTF-8"),
                    bundle_id.as_deref(),
                );
            }
            let RawWindowHandle::AppKit(appkit) = HasWindowHandle::window_handle(handle)
                .expect("Live native window handle")
                .as_raw()
            else {
                panic!("Expected an AppKit native window for {id:?}");
            };
            // SAFETY: Iced runs this callback on the UI thread with a borrowed live
            // window. AppKit's NSView and its owning NSWindow remain valid during
            // this callback. Neither pointer nor reference escapes; only the
            // address is returned for identity comparison (never dereferenced).
            let native = unsafe {
                let view = appkit.ns_view.as_ptr().cast::<objc2::runtime::AnyObject>();
                let pointer: *mut NSWindow = objc2::msg_send![view, window];
                pointer.as_ref().expect("NSView must belong to an NSWindow")
            };
            let tabs = native.tabbedWindows().map_or(0, |windows| windows.len());
            let visible = native.isVisible();
            let automatic = NSWindow::allowsAutomaticWindowTabbing(mtm);
            println!(
                "Native proof {id:?}: window={native:p}; visible={visible}; tabs={tabs}; automatic-tabbing={automatic}"
            );
            assert_native_independence(id, visible, tabs, automatic);
            NativeWindowProof {
                id,
                address: std::ptr::from_ref(native) as usize,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = handle;
            NativeWindowProof { id }
        }
    })
}
#[cfg(target_os = "macos")]
fn assert_native_independence(id: window::Id, visible: bool, tabs: usize, automatic: bool) {
    assert!(visible, "Native window {id:?} must be visible");
    assert!(
        tabs <= 1,
        "Native window {id:?} is grouped into {tabs} tabs"
    );
    assert!(
        !automatic,
        "Automatic native window tabbing must be disabled"
    );
}

#[cfg(target_os = "macos")]
fn assert_bundle_identity(expected: &str, actual: Option<&str>) {
    assert_eq!(
        expected, "dev.killallgit.gh-ticker",
        "Expected production bundle ID"
    );
    assert_eq!(
        actual,
        Some(expected),
        "NSRunningApplication bundle identity mismatch"
    );
}

#[cfg(all(test, target_os = "macos"))]
mod native_proof_tests {
    use super::*;

    #[test]
    fn accepts_production_bundle_identity() {
        assert_bundle_identity("dev.killallgit.gh-ticker", Some("dev.killallgit.gh-ticker"));
    }

    #[test]
    #[should_panic(expected = "bundle identity mismatch")]
    fn rejects_unbundled_identity() {
        assert_bundle_identity("dev.killallgit.gh-ticker", None);
    }

    #[test]
    #[should_panic(expected = "bundle identity mismatch")]
    fn rejects_wrong_os_identity() {
        assert_bundle_identity("dev.killallgit.gh-ticker", Some("visual_check"));
    }

    #[test]
    #[should_panic(expected = "Expected production bundle ID")]
    fn rejects_nonproduction_expectation() {
        assert_bundle_identity("visual_check", Some("visual_check"));
    }

    #[test]
    fn accepts_visible_ungrouped_windows_only_with_automatic_tabbing_disabled() {
        for tabs in [0, 1] {
            assert_native_independence(window::Id::unique(), true, tabs, false);
        }
    }

    #[test]
    #[should_panic(expected = "grouped into 2 tabs")]
    fn rejects_grouped_tabs() {
        assert_native_independence(window::Id::unique(), true, 2, false);
    }

    #[test]
    #[should_panic(expected = "must be visible")]
    fn rejects_hidden_window() {
        assert_native_independence(window::Id::unique(), false, 0, false);
    }

    #[test]
    #[should_panic(expected = "tabbing must be disabled")]
    fn rejects_automatic_tabbing() {
        assert_native_independence(window::Id::unique(), true, 0, true);
    }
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
                        | AppMessage::SettingsSearchMeasured(_)
                        | AppMessage::Tick
                        | AppMessage::AnimationFrame
                        | AppMessage::SoundFinished(..)
                        | AppMessage::GithubReply { .. }
                        | AppMessage::GraphqlReply { .. }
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
                if let AppMessage::Monitor(size) = &message {
                    self.monitor = *size;
                    println!("Observed monitor: {size:?}");
                }
                if let AppMessage::SettingsSearchMeasured(measured) = &message {
                    self.settings_match =
                        Some((measured.query.clone(), measured.count, measured.offset));
                    println!("Settings search measured: {measured:?}");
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
                // Resolve a presentation-gated capture into the ordinary capture
                // arm now, not on the next one-second scenario tick.
                let step = match self.steps.pop_front() {
                    Some(Step::CaptureNextPresented(name)) => {
                        let count = presented_count(&self.app.debug_geometry());
                        if count <= self.last_captured_presented {
                            self.steps.push_front(Step::CaptureNextPresented(name));
                            return Task::none();
                        }
                        assert_eq!(
                            count,
                            self.last_captured_presented + 1,
                            "Must capture strictly successive presented rows"
                        );
                        Some(Step::Capture(name, false))
                    }
                    Some(Step::WaitForPresented(target)) => {
                        if presented_count(&self.app.debug_geometry()) < target {
                            self.steps.push_front(Step::WaitForPresented(target));
                        }
                        return Task::none();
                    }
                    step => step,
                };
                match step {
                    Some(Step::Capture(name, collapsed)) => {
                        let geometry = self.app.debug_geometry();
                        self.last_captured_presented = presented_count(&geometry);
                        if name == "baseline-quiet" {
                            let expected =
                                usize::from(std::env::var_os("GH_TICKER_UI_RESTART").is_some());
                            assert_eq!(
                                self.last_captured_presented, expected,
                                "Baseline must not replay Events/history"
                            );
                        }
                        println!("{name}: {geometry}");
                        self.capturing = true;
                        assert_eq!(
                            self.app.ticker_window_id(),
                            Some(id),
                            "Inline navigation must retain the native ticker ID"
                        );
                        assert_eq!(
                            self.app.controls_window_id(),
                            None,
                            "Compatibility Controls ID must always be absent"
                        );
                        assert_eq!(
                            self.app.controls_page(),
                            expected_page(name),
                            "Wrong inline page for {name}"
                        );
                        let capture_id = if name.starts_with("debug") {
                            let debug = self.app.debug_window_id().expect("Debug window opened");
                            assert_ne!(debug, id, "Debug must have an independent native ID");
                            debug
                        } else {
                            id // Configuration is a page in the ticker, never a Controls window.
                        };
                        println!(
                            "Inline {name}: page={:?}; ticker={id:?}; capture={capture_id:?}; controls={:?}",
                            self.app.controls_page(),
                            self.app.controls_window_id()
                        );
                        if name == "settings-after-debug-close" {
                            assert!(self.app.debug_window_id().is_none());
                        }
                        if name == "navigation-settings-match" {
                            let (query, count, offset) = self
                                .settings_match
                                .as_ref()
                                .expect("Native layout must measure Settings matches");
                            assert_eq!(query, "Sound mode");
                            assert!(
                                *count > 0 && offset.is_some_and(|y| y > 0.0),
                                "Highlight and first-match scroll must use native layout"
                            );
                        }
                        if name == "navigation-settings-no-match" {
                            assert_eq!(
                                self.settings_match,
                                Some(("no-such-setting".into(), 0, None))
                            );
                        }
                        if matches!(
                            name,
                            "navigation-settings-push-all"
                                | "navigation-settings-push-all-restored"
                        ) {
                            assert_eq!(self.settings_match, Some(("PushEvent".into(), 0, None)));
                        }
                        if name == "navigation-settings-push-types" {
                            let (query, count, offset) = self
                                .settings_match
                                .as_ref()
                                .expect("Native layout must remeasure dynamic Settings matches");
                            assert_eq!(query, "PushEvent");
                            assert!(
                                *count > 0 && offset.is_some_and(|y| y > 0.0),
                                "New event-kind row must match and scroll in native layout"
                            );
                        }
                        let mut ids = vec![id];
                        if let Some(debug) = self.app.debug_window_id() {
                            assert_ne!(debug, id, "Debug must have an independent native ID");
                            ids.push(debug);
                        }
                        Task::batch(ids.into_iter().map(prove_native_window))
                            .collect()
                            .map(move |proofs| Message::NativeWindowProof {
                                name,
                                collapsed,
                                capture_id,
                                proofs,
                            })
                    }
                    Some(Step::CaptureNextPresented(_) | Step::WaitForPresented(_)) => {
                        unreachable!("Presentation gates resolved above")
                    }
                    Some(Step::Wait) => Task::none(),
                    Some(Step::ResizeConfiguration) => {
                        assert_eq!(self.app.controls_page(), Some("Settings"));
                        let [width, height] = window_layout::clamp_to_monitor(
                            [920.0, 720.0],
                            self.monitor.map(|size| [size.width, size.height]),
                        );
                        window::resize(id, iced::Size::new(width, height))
                    }
                    Some(Step::ScrollSettings(bottom)) => iced::widget::operation::snap_to(
                        "application-settings",
                        iced::widget::scrollable::RelativeOffset {
                            x: 0.0,
                            y: if bottom { 1.0 } else { 0.0 },
                        },
                    ),
                    Some(Step::Change(messages)) => Task::batch(
                        messages
                            .into_iter()
                            .map(|message| self.app.update(message).map(Message::App)),
                    ),
                    None => iced::exit(),
                }
            }
            Message::NativeWindowProof {
                name,
                collapsed,
                capture_id,
                proofs,
            } => {
                let ticker = self.window.expect("Ticker window exists");
                assert!(proofs.iter().any(|proof| proof.id == ticker));
                if let Some(debug) = self.app.debug_window_id() {
                    assert_eq!(proofs.len(), 2, "Both native windows must be proved");
                    assert!(proofs.iter().any(|proof| proof.id == debug));
                    #[cfg(target_os = "macos")]
                    assert_ne!(
                        proofs[0].address, proofs[1].address,
                        "Ticker and Debug must have distinct NSWindows"
                    );
                } else {
                    assert_eq!(proofs.len(), 1);
                }
                // Query the actual native client size, not the requested/default
                // frame: an external window manager may legitimately resize it.
                window::size(capture_id).then(move |size| {
                    window::screenshot(capture_id)
                        .map(move |image| Message::Captured(name, collapsed, size, image))
                })
            }
            Message::Captured(name, collapsed, native_size, image) => {
                self.capturing = false;
                let logical_width = image.size.width as f32 / image.scale_factor;
                let logical_height = image.size.height as f32 / image.scale_factor;
                println!(
                    "Native capture {name}: actual={}×{}; screenshot={logical_width}×{logical_height}; scale={}",
                    native_size.width, native_size.height, image.scale_factor
                );
                assert!(
                    (logical_width - native_size.width).abs() <= 1.0
                        && (logical_height - native_size.height).abs() <= 1.0,
                    "Screenshot must match the actual native client size for {name}: native={native_size:?}, screenshot={logical_width}×{logical_height}"
                );
                let [minimum_width, minimum_height] = window_layout::clamp_to_monitor(
                    [window_layout::MIN_WIDTH, 128.0],
                    self.monitor.map(|size| [size.width, size.height]),
                );
                assert!((minimum_width..=window_layout::MAX_WIDTH).contains(&logical_width));
                if expected_page(name).is_some() && !name.starts_with("debug") {
                    let minimum =
                        std::env::var("GH_TICKER_UI_SETTINGS_CHECK").as_deref() == Ok("minimum");
                    let resized = resized_configuration_capture(name);
                    let mut size = if resized {
                        [920.0, 720.0]
                    } else if minimum {
                        [640.0, 400.0]
                    } else {
                        [840.0, 640.0]
                    };
                    if collapsed {
                        size[1] = window_layout::COLLAPSED_HEIGHT;
                    }
                    let [width, height] = window_layout::clamp_to_monitor(
                        size,
                        self.monitor.map(|size| [size.width, size.height]),
                    );
                    assert!(
                        (logical_width - width).abs() <= 1.0
                            && (logical_height - height).abs() <= 1.0,
                        "Inline configuration must use its independent frame, clamped only to the observed monitor: expected {width}×{height}, got {logical_width}×{logical_height}"
                    );
                }
                if name == "navigation-activity" {
                    self.activity_size = Some((logical_width, logical_height));
                }
                if name == "navigation-activity-restored" {
                    let (width, height) = self.activity_size.expect("Activity baseline captured");
                    assert!(
                        (logical_width - width).abs() <= 1.0
                            && (logical_height - height).abs() <= 1.0,
                        "Back must restore the ticker frame independently of configuration resizing"
                    );
                }
                if name == "geometry" && std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some() {
                    assert!(
                        logical_height < 400.0,
                        "Two fixture rows should fit naturally, not fill the startup viewport"
                    );
                }
                if collapsed {
                    assert!((logical_height - window_layout::COLLAPSED_HEIGHT).abs() <= 1.0);
                } else {
                    assert!((minimum_height..=window_layout::MAX_HEIGHT).contains(&logical_height));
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
            iced::time::every(
                if matches!(
                    self.steps.front(),
                    Some(Step::CaptureNextPresented(_) | Step::WaitForPresented(_))
                ) {
                    Duration::from_millis(50)
                } else {
                    Duration::from_secs(1)
                },
            )
            .map(|_| Message::Advance),
        ])
    }
}
fn fixture_client(
    live: bool,
    address: Option<&std::ffi::OsStr>,
) -> Result<Option<gh_ticker::sources::github::client::GithubClient>, &'static str> {
    match (live, address) {
        (false, None) => Ok(None),
        (true, Some(address)) => {
            #[cfg(debug_assertions)]
            {
                let address = address
                    .to_str()
                    .and_then(|value| value.parse::<std::net::SocketAddr>().ok())
                    .ok_or("Fixture HTTP address must be a literal loopback IP and nonzero port")?;
                gh_ticker::sources::github::client::GithubClient::loopback_fixture(address)
                    .map(Some)
                    .map_err(
                        |_| "Fixture HTTP address/client is invalid; no credential store accessed",
                    )
            }
            #[cfg(not(debug_assertions))]
            {
                let _ = address;
                Err("Live HTTP fixtures require a debug example build")
            }
        }
        _ => Err(
            "Live fixtures require paired LIVE_FIXTURES and HTTP_ADDR; refusing credential fallback",
        ),
    }
}

#[cfg(test)]
mod fixture_config_tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn rejects_unpaired_unsafe_and_malformed_fixture_inputs_without_side_effects() {
        assert!(fixture_client(false, None).unwrap().is_none());
        assert!(fixture_client(true, None).is_err());
        assert!(fixture_client(false, Some(OsStr::new("127.0.0.1:1234"))).is_err());
        for address in [
            "",
            "localhost:1234",
            "https://127.0.0.1:1234",
            "127.0.0.1:0",
            "0.0.0.0:1234",
            "192.0.2.1:1234",
            "[::]:1234",
            "127.0.0.1:1234/path",
            "127.0.0.1:1234?token=secret",
        ] {
            let error = fixture_client(true, Some(OsStr::new(address))).unwrap_err();
            assert!(!error.contains("secret"));
        }
    }

    #[test]
    fn only_debug_examples_can_construct_explicit_loopback_clients() {
        for address in ["127.0.0.1:1234", "[::1]:1234"] {
            let result = fixture_client(true, Some(OsStr::new(address)));
            #[cfg(debug_assertions)]
            assert!(result.unwrap().is_some());
            #[cfg(not(debug_assertions))]
            assert!(result.is_err());
        }
    }
}

fn main() -> iced::Result {
    // Validate and construct the isolated capability before archives, keyrings,
    // GUI approval or window startup. Production never reads these fixture inputs.
    let fixture_client = match fixture_client(
        std::env::var_os("GH_TICKER_UI_LIVE_FIXTURES").is_some(),
        std::env::var_os("GH_TICKER_UI_HTTP_ADDR").as_deref(),
    ) {
        Ok(client) => client,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    if !std::env::args().any(|argument| argument == "--allow-gui") {
        eprintln!(
            "GUI checks are paused. Ask for approval before --allow-gui; these windows can disrupt mouse/focus."
        );
        return Ok(());
    }
    #[cfg(debug_assertions)]
    if std::env::args().any(|argument| argument == "--gallery") {
        return app::run_gallery();
    }
    iced::daemon(
        move || {
            let live = fixture_client.is_some();
            let mut preferences = Preferences {
                live_github: live,
                ..Default::default()
            };
            if std::env::var("GH_TICKER_UI_SETTINGS_CHECK").as_deref() == Ok("minimum") {
                preferences.settings_window.width = 640.0;
                preferences.settings_window.height = Some(400.0);
            }
            if live {
                preferences.poll_interval =
                    gh_ticker::sources::github::live::PollInterval::try_from(15).unwrap();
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
            let (mut app, boot_task) = if let Some(client) = fixture_client.clone() {
                App::boot_with_github_client(preferences, None, None, archive, Some(client))
            } else {
                App::boot(preferences, None, None, archive)
            };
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
                    monitor: None,
                    settings_match: None,
                    activity_size: None,
                    last_captured_presented: 0,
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

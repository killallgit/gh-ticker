#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod tray;

use app::{App, BAR_HEIGHT};
use gh_ticker::event_archive::EventArchive;
use gh_ticker::preferences::{Preferences, Store};
use gh_ticker::window_layout;
use iced::{Point, Size, window};
use std::sync::{Arc, Mutex};

fn main() -> iced::Result {
    let mock_mode = std::env::args().any(|argument| argument == "--mock");
    let profile = if mock_mode {
        Store::for_mock()
    } else {
        Store::for_app()
    };
    let (store, mut preferences, mut warning) = match profile {
        Ok(store) => store.restore(),
        Err(error) => (
            None,
            Preferences::default(),
            Some(format!("Preferences are unavailable: {error}")),
        ),
    };
    if mock_mode {
        preferences.live_github = false;
    }
    preferences.reset_main_view();
    let event_archive = match EventArchive::default_path(mock_mode).and_then(EventArchive::open) {
        Ok(archive) => Some(Arc::new(Mutex::new(archive))),
        Err(error) => {
            let message = format!("Event archive unavailable; collection paused: {error}");
            warning = Some(warning.map_or_else(
                || message.clone(),
                |previous| format!("{previous}\n{message}"),
            ));
            None
        }
    };
    if let Some(warning) = &warning {
        eprintln!("{warning}");
    }
    let position = preferences.position.map_or(
        window::Position::Specific(Point::new(80.0, 80.0)),
        |[x, y]| window::Position::Specific(Point::new(x, y)),
    );
    let size = App::initial_size(&preferences);
    let collapsed = preferences.collapsed;
    let min_height = if collapsed {
        BAR_HEIGHT
    } else {
        window_layout::Surface::Stream.min_height()
    };

    iced::daemon(
        move || {
            let (mut app, task) = App::boot(
                preferences.clone(),
                store.clone(),
                warning.clone(),
                event_archive.clone(),
            );
            let open = app.open_ticker(window::Settings {
                size,
                min_size: Some(Size::new(window_layout::MIN_WIDTH, min_height)),
                max_size: Some(Size::new(
                    window_layout::MAX_WIDTH,
                    if collapsed {
                        BAR_HEIGHT
                    } else {
                        window_layout::MAX_HEIGHT
                    },
                )),
                position,
                resizable: true,
                decorations: false,
                level: window::Level::AlwaysOnTop,
                exit_on_close_request: false,
                ..Default::default()
            });
            (app, iced::Task::batch([task, open]))
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(|app: &App, _| app::theme(app))
    .subscription(App::subscription)
    .run()
}

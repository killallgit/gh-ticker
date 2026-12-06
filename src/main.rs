#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod tray;

use app::App;
use gh_ticker::event_archive::EventArchive;
use gh_ticker::preferences::{Preferences, Store};
use gh_ticker::window_layout;
use gh_ticker::window_layout::COLLAPSED_HEIGHT;
use iced::{Point, Size, window};
use std::sync::{Arc, Mutex};

#[derive(Debug, PartialEq, Eq)]
enum LaunchMode {
    App { mock: bool },
    Gallery,
}

fn launch_mode(arguments: impl IntoIterator<Item = impl AsRef<str>>) -> LaunchMode {
    let mut mock = false;
    for argument in arguments {
        match argument.as_ref() {
            "--gallery" => return LaunchMode::Gallery,
            "--mock" => mock = true,
            _ => {}
        }
    }
    LaunchMode::App { mock }
}

fn main() -> iced::Result {
    // Route before touching profiles, archives, services, or tray state.
    let mock_mode = match launch_mode(std::env::args().skip(1)) {
        LaunchMode::Gallery => {
            #[cfg(debug_assertions)]
            return app::run_gallery();
            #[cfg(not(debug_assertions))]
            {
                eprintln!(
                    "The --gallery flag is only available in debug builds. \
                     Run `cargo run --locked --offline -- --gallery` from the source checkout."
                );
                std::process::exit(2);
            }
        }
        LaunchMode::App { mock } => mock,
    };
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
        COLLAPSED_HEIGHT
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
                        COLLAPSED_HEIGHT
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_routes_before_normal_or_mock_startup() {
        for arguments in [
            vec!["--gallery"],
            vec!["--mock", "--gallery"],
            vec!["--gallery", "--mock"],
        ] {
            assert_eq!(launch_mode(arguments), LaunchMode::Gallery);
        }
    }

    #[test]
    fn ordinary_launch_keeps_existing_mock_behavior() {
        assert_eq!(
            launch_mode(Vec::<String>::new()),
            LaunchMode::App { mock: false }
        );
        assert_eq!(launch_mode(["--mock"]), LaunchMode::App { mock: true });
        assert_eq!(
            launch_mode(["--gallery-check"]),
            LaunchMode::App { mock: false }
        );
    }
}

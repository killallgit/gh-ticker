#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod tray;
mod version_output;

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
    Version,
    ImportToken,
}

fn launch_mode(arguments: impl IntoIterator<Item = impl AsRef<str>>) -> LaunchMode {
    let mut mock = false;
    let mut gallery = false;
    let mut import_token = false;
    for argument in arguments {
        match argument.as_ref() {
            "--version" => return LaunchMode::Version,
            "--gallery" => gallery = true,
            "--import-token" => import_token = true,
            "--mock" => mock = true,
            _ => {}
        }
    }
    if import_token {
        LaunchMode::ImportToken
    } else if gallery {
        LaunchMode::Gallery
    } else {
        LaunchMode::App { mock }
    }
}

fn main() -> iced::Result {
    // Route before touching profiles, archives, services, or tray state.
    let mock_mode = match launch_mode(std::env::args().skip(1)) {
        LaunchMode::Version => {
            if let Err(error) = version_output::write(&gh_ticker::build_identity::description()) {
                eprintln!("Unable to write build identity: {error}");
                std::process::exit(1);
            }
            return Ok(());
        }
        LaunchMode::ImportToken => {
            if let Err(error) = gh_ticker::sources::github::credentials::import_stdin() {
                eprintln!("Token import failed: {error}");
                std::process::exit(1);
            }
            println!("GitHub token saved to the OS credential store. Restart GH Ticker.");
            return Ok(());
        }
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
    fn exact_version_takes_precedence_over_every_startup_route() {
        for arguments in [
            vec!["--version"],
            vec!["--version", "--gallery", "--mock"],
            vec!["--version", "--mock", "--gallery"],
            vec!["--gallery", "--version", "--mock"],
            vec!["--mock", "--version", "--gallery"],
            vec!["--gallery", "--mock", "--version"],
            vec!["--mock", "--gallery", "--version"],
        ] {
            assert_eq!(launch_mode(arguments), LaunchMode::Version);
        }
        for argument in ["--version-check", "--version=1", "version", "-V"] {
            assert_eq!(launch_mode([argument]), LaunchMode::App { mock: false });
        }
    }

    #[test]
    fn token_import_is_explicit_and_version_never_reads_stdin_or_keyring() {
        assert_eq!(launch_mode(["--import-token"]), LaunchMode::ImportToken);
        assert_eq!(
            launch_mode(["--import-token", "--version"]),
            LaunchMode::Version
        );
        assert_eq!(
            launch_mode(["--version", "--import-token"]),
            LaunchMode::Version
        );
        assert_eq!(
            launch_mode(["--import-token=secret"]),
            LaunchMode::App { mock: false }
        );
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

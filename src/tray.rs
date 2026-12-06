#[derive(Debug, Clone, Copy)]
pub enum Action {
    Show,
    Settings,
    Debug,
    ResetPosition,
    Quit,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use super::Action;
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    pub struct Tray {
        _icon: TrayIcon,
        show: MenuItem,
        settings: MenuItem,
        debug: MenuItem,
        reset: MenuItem,
        quit: MenuItem,
    }

    impl Tray {
        pub fn new() -> Result<Self, String> {
            let menu = Menu::new();
            let show = MenuItem::new("Show activity", true, None);
            let settings = MenuItem::new("Settings…", true, None);
            let debug = MenuItem::new("Open Debug…", true, None);
            let reset = MenuItem::new("Reset overlay position", true, None);
            let quit = MenuItem::new("Quit GH Ticker", true, None);
            menu.append_items(&[
                &show,
                &settings,
                &debug,
                &reset,
                &PredefinedMenuItem::separator(),
                &quit,
            ])
            .map_err(|error| error.to_string())?;

            let mut rgba = vec![0; 22 * 22 * 4];
            for y in 3..19 {
                for x in 3..19 {
                    let bell = match y {
                        3..=4 => (10..=11).contains(&x),
                        5..=6 => (8..=13).contains(&x),
                        7..=13 => (6..=15).contains(&x),
                        14..=15 => (4..=17).contains(&x),
                        17..=18 => (9..=12).contains(&x),
                        _ => false,
                    };
                    if bell {
                        rgba[(y * 22 + x) * 4..(y * 22 + x) * 4 + 4]
                            .copy_from_slice(&[45, 95, 154, 255]);
                    }
                }
            }
            let icon = Icon::from_rgba(rgba, 22, 22).map_err(|error| error.to_string())?;
            let icon = TrayIconBuilder::new()
                .with_tooltip("GH Ticker · offline activity ticker")
                .with_icon_templated(icon)
                .with_menu(Box::new(menu))
                .build()
                .map_err(|error| error.to_string())?;
            Ok(Self {
                _icon: icon,
                show,
                settings,
                debug,
                reset,
                quit,
            })
        }

        pub fn poll(&self) -> Option<Action> {
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                let action = if event.id == *self.show.id() {
                    Action::Show
                } else if event.id == *self.settings.id() {
                    Action::Settings
                } else if event.id == *self.debug.id() {
                    Action::Debug
                } else if event.id == *self.reset.id() {
                    Action::ResetPosition
                } else if event.id == *self.quit.id() {
                    Action::Quit
                } else {
                    continue;
                };
                return Some(action);
            }
            None
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub use native::Tray;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub struct Tray;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Tray {
    pub fn new() -> Result<Self, String> {
        Err("System tray is not implemented on this platform; use the overlay controls.".into())
    }
    pub fn poll(&self) -> Option<Action> {
        None
    }
}

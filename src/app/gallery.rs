//! Development-only, in-memory component host. No production App is constructed.
//! The CLI must dispatch here before creating preferences, services, or tray state.

use iced::widget::{button, column, container, row, rule::horizontal, scrollable, text};
use iced::{Alignment, Element, Length, Task, window};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CONTENT_ID: &str = "gallery-content";

use super::components::{search, selection_row, tab_style, table_header, theme};
use super::inline_notice::inline_notice;
use super::subscription_control::{action, check, eye, focus_scope};

pub(super) fn run() -> iced::Result {
    iced::application(Gallery::boot, Gallery::update, Gallery::view)
        .title("GH Ticker — Component gallery")
        .theme(|_: &Gallery| theme())
        .window_size((840.0, 640.0))
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Category {
    Types,
    People,
}

impl Category {
    fn index(self) -> usize {
        match self {
            Self::Types => 0,
            Self::People => 1,
        }
    }

    fn rows(self) -> [(&'static str, usize); 3] {
        match self {
            Self::Types => [("Push", 24), ("Pull request", 8), ("Issue comment", 0)],
            Self::People => [("octocat", 18), ("dependabot", 11), ("hubot", 3)],
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Search(String),
    Category(Category),
    Select(Category, usize, bool),
    Check(usize, bool),
    Watch(usize),
    ShowError,
    Retry,
    WatchNotice,
    Dismiss(usize),
    Reset,
    Capture {
        bottom: bool,
    },
    Captured {
        bottom: bool,
        image: window::Screenshot,
    },
}

struct Gallery {
    category: Category,
    queries: [String; 2],
    selected: [[bool; 3]; 2],
    checks: [bool; 3],
    check_mixed: bool,
    watches: [bool; 3],
    watch_mixed: bool,
    notices: [bool; 2],
    notice_watched: bool,
    error: bool,
    capture_path: Option<PathBuf>,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            category: Category::Types,
            queries: Default::default(),
            selected: [[true, false, true], [true, true, false]],
            checks: [true, false, false],
            check_mixed: true,
            watches: [true, false, false],
            watch_mixed: true,
            notices: [true; 2],
            notice_watched: false,
            error: true,
            capture_path: None,
        }
    }
}

impl Gallery {
    fn boot() -> (Self, Task<Message>) {
        // Opt-in only; never consult the production App or saved preferences.
        let capture_path = std::env::var_os("GH_TICKER_GALLERY_CAPTURE").map(PathBuf::from);
        let task = if capture_path.is_some() {
            capture_after_render(false)
        } else {
            Task::none()
        };
        (
            Self {
                capture_path,
                ..Self::default()
            },
            task,
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Search(query) => self.queries[self.category.index()] = query,
            Message::Category(category) => self.category = category,
            Message::Select(category, index, selected) => {
                self.selected[category.index()][index] = selected;
            }
            Message::Check(index, selected) => {
                self.checks[index] = selected;
                if index == 2 {
                    self.check_mixed = false;
                }
            }
            Message::Watch(index) => {
                self.watches[index] = !(self.watches[index] || (index == 2 && self.watch_mixed));
                if index == 2 {
                    self.watch_mixed = false;
                }
            }
            Message::ShowError => self.error = true,
            Message::Retry => self.error = false,
            Message::WatchNotice => self.notice_watched = true,
            Message::Dismiss(index) => self.notices[index] = false,
            Message::Reset => {
                let capture_path = self.capture_path.take();
                *self = Self {
                    capture_path,
                    ..Self::default()
                };
            }
            Message::Capture { bottom } => {
                if self.capture_path.is_some() {
                    return window::oldest().then(move |id| match id {
                        Some(id) => window::screenshot(id)
                            .map(move |image| Message::Captured { bottom, image }),
                        None => {
                            eprintln!(
                                "Gallery capture has no window. Retry the debug --gallery launch."
                            );
                            std::process::exit(1);
                        }
                    });
                }
            }
            Message::Captured { bottom, image } => {
                let Some(path) = &self.capture_path else {
                    return Task::none();
                };
                let path = capture_path(path, bottom);
                if let Err(error) =
                    std::fs::File::create(&path).and_then(|mut file| write_ppm(&mut file, &image))
                {
                    eprintln!(
                        "Cannot save gallery capture {}: {error}. Set GH_TICKER_GALLERY_CAPTURE to a writable PPM path in an existing directory.",
                        path.display()
                    );
                    std::process::exit(1);
                }
                println!("Gallery capture: {}", path.display());
                if bottom {
                    return iced::exit();
                }
                return Task::batch([
                    iced::widget::operation::snap_to_end(CONTENT_ID),
                    capture_after_render(true),
                ]);
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let palette = theme().palette();
        let query = &self.queries[self.category.index()];
        let mut tabs = row![].spacing(6);
        for (category, label) in [
            (Category::Types, "Event types"),
            (Category::People, "People"),
        ] {
            let selected = category == self.category;
            tabs = tabs.push(action(
                button(text(label).size(12))
                    .padding([6, 9])
                    .style(move |_, status| tab_style(selected, status)),
                Message::Category(category),
            ));
        }
        let mut table = column![table_header("Name", "Events")];
        let needle = query.trim().to_lowercase();
        let mut matches = 0;
        for (index, (label, count)) in self.category.rows().into_iter().enumerate() {
            if label.to_lowercase().contains(&needle) {
                matches += 1;
                let category = self.category;
                table = table.push(selection_row(
                    label.to_owned(),
                    count,
                    self.selected[category.index()][index],
                    move |selected| Message::Select(category, index, selected),
                ));
            }
        }
        if matches == 0 {
            table = table.push(container(text("No matching rows").size(12)).padding([12, 18]));
        }
        let mut content = column![
            text("Component gallery").size(18),
            text("Sample data · memory only · Tab / Shift-Tab to focus; Space / Enter to activate.")
                .size(11),
            text("Tables and contextual search").size(13),
            search(
                match self.category {
                    Category::Types => "Search filters: event types…",
                    Category::People => "Search filters: seen actors…",
                },
                query,
                Message::Search,
            ),
            row![
                tabs,
                container(action(
                    button(text("Clear").size(12)).style(button::text),
                    (!query.is_empty()).then_some(Message::Search(String::new())),
                ))
                .align_right(Length::Fill),
            ]
            .align_y(Alignment::Center),
            table,
            text("Compact display and watch controls").size(13),
            text("Off controls remain interactive. Mixed display selects all; mixed watch switches off.")
                .size(11),
        ]
        .spacing(10);
        for (index, label) in ["example/active", "example/quiet", "example/owner"]
            .into_iter()
            .enumerate()
        {
            content = content.push(
                row![
                    check(
                        label.to_owned(),
                        self.checks[index],
                        index == 2 && self.check_mixed,
                        move |selected| Message::Check(index, selected),
                    ),
                    eye(
                        self.watches[index],
                        index == 2 && self.watch_mixed,
                        Message::Watch(index),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        content = content
            .push(text("Buttons and disabled state").size(13))
            .push(
                row![
                    action(button(text("Show error").size(12)), Message::ShowError),
                    action(button(text("Disabled").size(12)), None::<Message>),
                    action(
                        button(text("Reset examples").size(12)).style(button::text),
                        Message::Reset,
                    ),
                ]
                .spacing(8),
            )
            .push(
                text("Disabled buttons are not focusable; off checks and eyes above are.").size(11),
            );
        if self.error {
            content = content.push(
                row![
                    text("Example error: refresh failed. Retry to clear.")
                        .size(12)
                        .color(palette.danger)
                        .width(Length::Fill),
                    action(
                        button(text("Retry").size(12)).style(button::text),
                        Message::Retry,
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        content = content
            .push(horizontal(1))
            .push(text("Inline notices").size(13));
        if self.notices[0] {
            content = content.push(inline_notice(
                if self.notice_watched {
                    "Now watching example/new-repository (sample only)."
                } else {
                    "Discovered example/new-repository."
                },
                (!self.notice_watched).then_some((
                    Message::WatchNotice,
                    "Start watching example/new-repository",
                )),
                Message::Dismiss(0),
            ));
        }
        if self.notices[1] {
            content = content.push(inline_notice(
                "Discovered example/already-watched; already watching. This longer sample also demonstrates notice wrapping at narrow window widths.",
                None,
                Message::Dismiss(1),
            ));
        }
        focus_scope(
            container(
                scrollable(container(content).padding(16).width(Length::Fill)).id(CONTENT_ID),
            )
            .width(Length::Fill)
            .height(Length::Fill),
        )
    }
}

// Normal interactive launches have no timer or automatic exit. Capture mode
// waits for a render at the top, then another after scrolling to the bottom.
fn capture_after_render(bottom: bool) -> Task<Message> {
    Task::perform(
        async { tokio::time::sleep(Duration::from_secs(1)).await },
        move |_| Message::Capture { bottom },
    )
}

fn capture_path(top: &Path, bottom: bool) -> PathBuf {
    if bottom {
        top.with_extension("bottom.ppm")
    } else {
        top.to_owned()
    }
}

fn write_ppm(writer: &mut impl Write, image: &window::Screenshot) -> io::Result<()> {
    write!(
        writer,
        "P6\n{} {}\n255\n",
        image.size.width, image.size.height
    )?;
    let rgb: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| pixel[..3].iter().copied())
        .collect();
    writer.write_all(&rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_is_opt_in_and_reset_preserves_only_explicit_capture_path() {
        let mut gallery = Gallery::default();
        assert!(gallery.capture_path.is_none());
        assert!(gallery.update(Message::Capture { bottom: false }).units() == 0);
        gallery.capture_path = Some(PathBuf::from("/tmp/gallery.ppm"));
        let _ = gallery.update(Message::Reset);
        assert_eq!(
            gallery.capture_path.as_deref(),
            Some(Path::new("/tmp/gallery.ppm"))
        );
        assert_eq!(
            capture_path(Path::new("/tmp/gallery.ppm"), true),
            Path::new("/tmp/gallery.bottom.ppm")
        );
    }

    #[test]
    fn ppm_writer_emits_rgb_without_alpha() {
        let image = window::Screenshot {
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 0].into(),
            size: iced::Size::new(2, 1),
            scale_factor: 1.0,
        };
        let mut bytes = Vec::new();
        write_ppm(&mut bytes, &image).unwrap();
        assert_eq!(bytes, b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06");
    }

    #[test]
    fn all_examples_build_without_production_services() {
        use iced::advanced::widget::Tree;

        let mut gallery = Gallery::default();
        let _ = Tree::new(gallery.view());
        for message in [
            Message::Category(Category::People),
            Message::Search("no matching sample".into()),
            Message::WatchNotice,
            Message::Dismiss(0),
            Message::Dismiss(1),
            Message::Retry,
        ] {
            let _ = gallery.update(message);
            let _ = Tree::new(gallery.view());
        }
    }

    #[test]
    fn queries_and_selections_remain_category_local() {
        let mut gallery = Gallery::default();
        let _ = gallery.update(Message::Search("push".into()));
        let _ = gallery.update(Message::Select(Category::Types, 0, false));
        let _ = gallery.update(Message::Category(Category::People));
        assert!(gallery.queries[1].is_empty());
        assert!(gallery.selected[1][0]);
        let _ = gallery.update(Message::Category(Category::Types));
        assert_eq!(gallery.queries[0], "push");
        assert!(!gallery.selected[0][0]);
    }

    #[test]
    fn mixed_controls_resolve_and_off_controls_restore() {
        let mut gallery = Gallery::default();
        let _ = gallery.update(Message::Check(2, true));
        assert!(gallery.checks[2]);
        assert!(!gallery.check_mixed);
        let _ = gallery.update(Message::Check(1, true));
        assert!(gallery.checks[1]);
        let _ = gallery.update(Message::Watch(2));
        assert!(!gallery.watches[2]);
        assert!(!gallery.watch_mixed);
        let _ = gallery.update(Message::Watch(2));
        assert!(gallery.watches[2]);
        let _ = gallery.update(Message::Watch(1));
        assert!(gallery.watches[1]);
    }

    #[test]
    fn notices_and_errors_have_only_local_effects() {
        let mut gallery = Gallery::default();
        let _ = gallery.update(Message::Dismiss(0));
        assert!(!gallery.notice_watched);
        assert!(!gallery.notices[0]);
        let _ = gallery.update(Message::WatchNotice);
        assert!(gallery.notice_watched);
        let _ = gallery.update(Message::Retry);
        assert!(!gallery.error);
        let _ = gallery.update(Message::ShowError);
        assert!(gallery.error);
        let _ = gallery.update(Message::Retry);
        assert!(!gallery.error);
        let _ = gallery.update(Message::Reset);
        assert!(gallery.error);
        assert!(gallery.notices.iter().all(|visible| *visible));
        assert!(!gallery.notice_watched);
    }
}

//! Stateless production components shared with the development gallery.

use iced::widget::{button, column, container, row, rule::horizontal, text, text_input};
use iced::{Alignment, Color, Element, Length, Theme};

use super::subscription_control::check;

const INK: Color = Color::from_rgb8(231, 237, 245);
const MUTED: Color = Color::from_rgb8(164, 180, 200);
const BLUE: Color = Color::from_rgb8(130, 184, 248);
const HEADER: Color = Color::from_rgb8(27, 43, 64);
const GROUND: Color = Color::from_rgb8(17, 25, 35);
const ERROR: Color = Color::from_rgb8(255, 170, 160);
const COUNT_WIDTH: f32 = 40.0;

/// The production palette, without constructing an application or its services.
pub(super) fn theme() -> Theme {
    Theme::custom(
        "Activity".to_owned(),
        iced::theme::Palette {
            background: GROUND,
            text: INK,
            primary: BLUE,
            danger: ERROR,
            ..Theme::Dark.palette()
        },
    )
}

pub(super) fn tab_style(selected: bool, status: button::Status) -> button::Style {
    button::Style {
        background: (selected
            || matches!(status, button::Status::Hovered | button::Status::Pressed))
        .then_some(HEADER.into()),
        text_color: if selected { BLUE } else { INK },
        border: iced::Border {
            radius: 3.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) fn search_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        placeholder: MUTED,
        ..text_input::default(theme, status)
    }
}

/// One contextual search field, matching the production navigation header.
/// A stable ID lets the host focus it without coupling it to a message enum.
pub(super) fn search<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    text_input(placeholder, value)
        .id("context-search")
        .on_input(on_input)
        .style(search_style)
        .size(12)
        .padding([10, 12])
        .into()
}

pub(super) fn table_header<'a, M: 'a>(heading: &'a str, count_noun: &'a str) -> Element<'a, M> {
    column![
        container(
            row![
                text(heading).size(10).color(MUTED).width(Length::Fill),
                text(count_noun)
                    .size(10)
                    .color(MUTED)
                    .width(COUNT_WIDTH)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(6)
        )
        .padding([6, 12]),
        horizontal(1),
    ]
    .into()
}

/// The production display-only table row (event types and people).
pub(super) fn selection_row<'a, M: Clone + 'a>(
    label: String,
    count: usize,
    selected: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    column![
        container(
            row![
                check(label, selected, false, on_toggle),
                text(count.to_string())
                    .size(11)
                    .color(MUTED)
                    .width(COUNT_WIDTH)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        )
        .padding([8, 12]),
        horizontal(1),
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_states_use_production_colors() {
        assert!(
            tab_style(false, button::Status::Active)
                .background
                .is_none()
        );
        for status in [button::Status::Hovered, button::Status::Pressed] {
            assert_eq!(tab_style(false, status).background, Some(HEADER.into()));
        }
        assert_eq!(tab_style(true, button::Status::Active).text_color, BLUE);
    }
}

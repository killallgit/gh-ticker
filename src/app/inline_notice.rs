//! Stateless notice shared by production views and the development gallery.
//!
//! The caller owns visibility and action policy. Dismiss only emits its supplied
//! message; it never changes enabled/watch preferences. Omit `action` when the
//! action is not applicable (for example, an already-watched repository).
//!
//! Controls reuse the host keyboard/focus wrapper (Tab and Enter/Space).
//! Tooltips provide descriptive visual labels, not native screen-reader semantics.

use iced::widget::{button, container, row, svg, text, tooltip};
use iced::{Alignment, Element, Length, Theme};

// Match the existing authored close icon's canvas, stroke and line caps.
const PLUS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="#a4b4c8" stroke-width="1.5" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>"##;
const CLOSE: &[u8] = include_bytes!("../../assets/close.svg");
const CONTROL_SIZE: f32 = 28.0;

/// Compact, wrapping message with an optional plus action and an always-present X.
///
/// `action` pairs the emitted message with a descriptive tooltip, such as
/// "Start watching owner/repository". Both owned and borrowed message text work.
/// Width comes from the parent: text takes the remainder after fixed-size
/// controls, and height grows with wrapped text rather than clipping it.
pub(super) fn inline_notice<'a, Message: Clone + 'a>(
    message: impl Into<String>,
    action: Option<(Message, &'a str)>,
    dismiss: Message,
) -> Element<'a, Message> {
    let mut content = row![
        text(message.into())
            .size(12)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    if let Some((message, label)) = action {
        content = content.push(icon_button(PLUS.as_bytes(), message, label));
    }
    content = content.push(icon_button(CLOSE, dismiss, "Dismiss notice"));

    container(content)
        .width(Length::Fill)
        .padding([6, 8])
        .style(|theme: &Theme| {
            let palette = theme.extended_palette();
            container::Style {
                background: Some(palette.background.strong.color.into()),
                text_color: Some(palette.background.strong.text),
                ..Default::default()
            }
        })
        .into()
}

fn icon_button<'a, Message: Clone + 'a>(
    bytes: &'static [u8],
    message: Message,
    label: &'a str,
) -> Element<'a, Message> {
    let icon = svg(svg::Handle::from_memory(bytes))
        .width(16)
        .height(16)
        .style(|theme: &Theme, _| svg::Style {
            color: Some(theme.extended_palette().background.strong.text),
        });
    let control = button(icon)
        .width(CONTROL_SIZE)
        .height(CONTROL_SIZE)
        .padding(6)
        .style(button::text);
    let control = super::subscription_control::action(control, message);

    // view::compact_tooltip is private and tied to the application's Message.
    // Keep its visual contract here without coupling this generic component.
    tooltip(control, text(label).size(11), tooltip::Position::Bottom)
        .padding(8)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::widget::{Tree, tree::Tag};

    #[test]
    fn optional_plus_and_dismiss_reuse_keyboard_focus_controls() {
        fn count(tree: &Tree, tag: Tag) -> usize {
            usize::from(tree.tag == tag)
                + tree
                    .children
                    .iter()
                    .map(|child| count(child, tag))
                    .sum::<usize>()
        }
        let focus_control = super::super::subscription_control::action(button(text("")), ());
        let tag = Tree::new(&focus_control).tag;
        for (action, expected) in [
            (None, 1),
            (Some(((), "Start collecting repository activity")), 2),
        ] {
            let notice = inline_notice("New repository: owner/name.", action, ());
            assert_eq!(count(&Tree::new(&notice), tag), expected);
        }
    }
}

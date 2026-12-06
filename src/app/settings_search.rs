//! Search marks rows, never filters controls or focuses a setting. Measure the
//! actual widget layout, so wrapping, sound modes and screen size need no guesses.
use super::Message;
use iced::advanced::widget::{Id, Operation, operation};
use iced::{Color, Element, Rectangle, Task, Vector, widget::container};

const MATCH: &str = "matching-setting";
pub const SCROLL: &str = "application-settings";

pub fn matches(query: &str, label: &str) -> bool {
    let query = query.trim().to_lowercase();
    !query.is_empty() && label.to_lowercase().contains(&query)
}

pub fn row<'a>(
    query: &str,
    label: &str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let matched = matches(query, label);
    let row = container(content)
        .width(iced::Length::Fill)
        .style(move |_| container::Style {
            background: matched.then(|| Color::from_rgb8(38, 65, 91).into()),
            border: iced::Border {
                color: Color::from_rgb8(130, 184, 248),
                width: if matched { 1.0 } else { 0.0 },
                radius: 3.0.into(),
            },
            ..Default::default()
        });
    if matched {
        row.id(MATCH).into()
    } else {
        row.into()
    }
}

#[derive(Debug, Clone)]
pub struct Measurement {
    pub query: String,
    pub count: usize,
    pub offset: Option<f32>,
}

#[derive(Default)]
struct FindMatches {
    query: String,
    first: Option<Rectangle>,
    viewport: Option<Rectangle>,
    count: usize,
}
impl Operation<Measurement> for FindMatches {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Measurement>)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(MATCH)) {
            self.first.get_or_insert(bounds);
            self.count += 1;
        }
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&Id::new(SCROLL)) {
            self.viewport = Some(bounds);
        }
    }
    fn finish(&self) -> operation::Outcome<Measurement> {
        operation::Outcome::Some(Measurement {
            query: self.query.clone(),
            count: self.count,
            // Operations visit untranslated content layouts, as in the existing
            // subscription focus/reveal pattern. No fixed row-height arithmetic.
            offset: self
                .first
                .zip(self.viewport)
                .map(|(row, viewport)| (row.y - viewport.y).max(0.0)),
        })
    }
}

pub fn scroll_first(query: &str) -> Task<Message> {
    if query.trim().is_empty() {
        return Task::none();
    }
    iced::advanced::widget::operate(FindMatches {
        query: query.to_owned(),
        ..Default::default()
    })
    .map(Message::SettingsSearchMeasured)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_is_trimmed_case_insensitive_and_clear_removes_marks() {
        assert!(matches("  SOUND MODE  ", "Sound mode"));
        assert!(matches("github", "Activity & GitHub"));
        assert!(!matches(" ", "Anything"));
        assert!(!matches("unknown", "Activity enabled"));
    }
    #[test]
    fn measured_first_match_uses_layout_not_row_height_and_counts_every_match() {
        let mut op = FindMatches {
            query: "sound".into(),
            viewport: Some(Rectangle::new(
                iced::Point::new(8.0, 100.0),
                iced::Size::new(500.0, 300.0),
            )),
            ..Default::default()
        };
        op.container(
            Some(&Id::new(MATCH)),
            Rectangle::new(iced::Point::new(8.0, 733.0), iced::Size::new(500.0, 50.0)),
        );
        op.container(
            Some(&Id::new(MATCH)),
            Rectangle::new(iced::Point::new(8.0, 810.0), iced::Size::new(500.0, 80.0)),
        );
        let operation::Outcome::Some(found) = op.finish() else {
            panic!("missing measurement")
        };
        assert_eq!(found.count, 2);
        assert_eq!(found.offset, Some(633.0));
        assert_eq!(found.query, "sound");
    }
}

use std::time::Duration;

use iced::advanced::Renderer as _;

pub(super) const DURATION: Duration = Duration::from_millis(900);
pub(super) const CADENCE: Duration = Duration::from_secs(1);
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{Operation, Tree, tree},
};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, gradient};

pub(super) fn reveal<'a, Message: 'a>(
    content: Element<'a, Message>,
    progress: f32,
) -> Element<'a, Message> {
    if progress >= 1.0 {
        content
    } else {
        Element::new(Reveal { content, progress })
    }
}

// Scrollable gives its child a viewport-height minimum; measure rows without that floor.
pub(super) fn natural_height<'a, Message: 'a>(
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    Element::new(Reveal {
        content,
        progress: 1.0,
    })
}

struct Reveal<'a, Message> {
    content: Element<'a, Message>,
    progress: f32,
}

fn expansion(progress: f32) -> f32 {
    let t = (progress / 0.55).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

impl<Message> Widget<Message, Theme, Renderer> for Reveal<'_, Message> {
    // Sharing the child's tree keeps its state intact when the wrapper disappears.
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.content.as_widget().size().width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        // Measure at the parent's width, but never compress the natural row height.
        let child_limits = layout::Limits::with_compression(
            Size::new(limits.min().width, 0.0),
            Size::new(limits.max().width, f32::INFINITY),
            Size::new(limits.compression().width, true),
        );
        let child = self
            .content
            .as_widget_mut()
            .layout(tree, renderer, &child_limits);
        let amount = expansion(self.progress);
        let size = Size::new(child.size().width, child.size().height * amount);
        layout::Node::with_children(
            size,
            vec![child.move_to(iced::Point::new(0.0, -6.0 * (1.0 - amount)))],
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        if clip.width <= 0.0 || clip.height <= 0.0 {
            return;
        }
        let cursor = if cursor.is_over(clip) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        renderer.with_layer(clip, |renderer| {
            self.content.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                layout.children().next().unwrap(),
                cursor,
                &clip,
            );

            let sweep = ((self.progress - 0.3) / 0.7).clamp(0.0, 1.0);
            if sweep > 0.0 && sweep < 1.0 {
                let width = bounds.width * 0.45;
                let band = Rectangle {
                    x: bounds.x - width + (bounds.width + width) * sweep,
                    width,
                    ..bounds
                };
                let alpha = 0.09 * (std::f32::consts::PI * sweep).sin();
                let shimmer = gradient::Linear::new(iced::Radians(0.0))
                    .add_stop(0.0, Color::TRANSPARENT)
                    .add_stop(0.4, Color::from_rgba(0.55, 0.75, 1.0, alpha * 0.6))
                    .add_stop(0.6, Color::from_rgba(0.85, 0.93, 1.0, alpha))
                    .add_stop(1.0, Color::TRANSPARENT);
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: band,
                        snap: false,
                        ..Default::default()
                    },
                    shimmer,
                );
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let clip = layout.bounds().intersection(viewport).unwrap_or_default();
        let cursor = if cursor.is_over(clip) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        self.content.as_widget_mut().update(
            tree,
            event,
            layout.children().next().unwrap(),
            cursor,
            renderer,
            clipboard,
            shell,
            &clip,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Some(clip) = layout.bounds().intersection(viewport) else {
            return mouse::Interaction::None;
        };
        if !cursor.is_over(clip) {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            tree,
            layout.children().next().unwrap(),
            cursor,
            &clip,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            tree,
            layout.children().next().unwrap(),
            renderer,
            operation,
        );
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            tree,
            layout.children().next().unwrap(),
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::expansion;

    #[test]
    fn expansion_has_exact_endpoints() {
        assert_eq!(expansion(0.0), 0.0);
        assert_eq!(expansion(0.55), 1.0);
        assert_eq!(expansion(1.0), 1.0);
    }

    #[test]
    fn expansion_stays_bounded_and_monotonic() {
        let mut previous = 0.0;
        for step in 0..=1000 {
            let amount = expansion(step as f32 / 1000.0);
            assert!((previous..=1.0).contains(&amount));
            previous = amount;
        }
    }
}

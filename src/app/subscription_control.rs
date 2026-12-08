//! Compact subscription toggles. Wrap their common ancestor in [`focus_scope`]
//! for Tab/Shift-Tab navigation (including other focusable Iced children).
//!
//! Tooltips expose names and state visually; Iced 0.14's Widget API has no
//! accessibility role/checked-state backend. These are NOT screen-reader
//! checkboxes. Mixed activation always selects all, not the inverse of selected.

use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
    widget::{
        Operation, Tree,
        operation::{self, Focusable},
        tree,
    },
};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{button, row, svg, text, tooltip};
use iced::{Border, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

const OPEN_EYE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/></svg>"#;
const CLOSED_EYE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9c2 4 5 6 9 6s7-2 9-6M5 13l-2 3m6-1-1 4m7-4 1 4m3-6 2 3"/></svg>"#;

const CHECK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 4 4L19 6"/></svg>"#;
const DASH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round"><path d="M5 12h14"/></svg>"#;

const UNCHECKED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linejoin="round"><path d="M5 5h14v14H5Z"/></svg>"#;

fn check_svg(selected: bool, mixed: bool) -> &'static str {
    if mixed {
        DASH
    } else if selected {
        CHECK
    } else {
        UNCHECKED
    }
}

/// Unboxed check mark and label; state is shown in the tooltip.
pub fn check<'a, M: Clone + 'a>(
    label: String,
    selected: bool,
    mixed: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    check_control(label, selected, mixed, on_toggle, false)
}

/// Named, icon-only display toggle; leaves the row label free for expansion.
pub fn check_icon<'a, M: Clone + 'a>(
    label: String,
    selected: bool,
    mixed: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    check_control(label, selected, mixed, on_toggle, true)
}

fn check_control<'a, M: Clone + 'a>(
    label: String,
    selected: bool,
    mixed: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
    icon_only: bool,
) -> Element<'a, M> {
    let state = if mixed {
        "Mixed"
    } else if selected {
        "Shown"
    } else {
        "Hidden"
    };
    let action = if mixed || !selected {
        "Show activity"
    } else {
        "Hide activity"
    };
    let name = format!("{label}: {state}. {action}");
    let icon = svg(svg::Handle::from_memory(
        check_svg(selected, mixed).as_bytes(),
    ))
    .width(18)
    .height(18)
    .style(move |theme: &Theme, _| svg::Style {
        color: Some(
            theme
                .extended_palette()
                .background
                .base
                .text
                .scale_alpha(check_opacity(selected, mixed)),
        ),
    });
    let content: Element<'a, M> = if icon_only {
        icon.into()
    } else {
        row![icon, text(label).size(12).width(Length::Fill)]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
    };
    toggle(
        content,
        on_toggle(mixed || !selected),
        name,
        !icon_only,
        selected || mixed,
    )
}

fn check_opacity(selected: bool, mixed: bool) -> f32 {
    if selected || mixed { 1.0 } else { 0.5 }
}

/// Compact watch control; place after a Fill-width sibling at the row's right edge.
pub fn eye<'a, M: Clone + 'a>(watched: bool, mixed: bool, message: M) -> Element<'a, M> {
    let icon = svg(svg::Handle::from_memory(
        if watched || mixed {
            OPEN_EYE
        } else {
            CLOSED_EYE
        }
        .as_bytes(),
    ))
    .width(18)
    .height(18)
    .style(move |theme: &Theme, _| svg::Style {
        color: Some(
            theme
                .extended_palette()
                .background
                .base
                .text
                .scale_alpha(if watched || mixed { 1.0 } else { 0.8 }),
        ),
    });
    toggle(
        icon.into(),
        message,
        watch_hint(watched, mixed).into(),
        false,
        watched || mixed,
    )
}

fn watch_hint(watched: bool, mixed: bool) -> &'static str {
    if watched || mixed {
        "Don't watch"
    } else {
        "Watch"
    }
}

fn toggle<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    message: M,
    name: String,
    fill: bool,
    active: bool,
) -> Element<'a, M> {
    let control = button(content)
        .on_press(message.clone())
        .width(if fill { Length::Fill } else { Length::Shrink })
        .padding([4, 6])
        .style(move |theme: &Theme, status| {
            let palette = theme.extended_palette();
            button::Style {
                text_color: palette.background.base.text.scale_alpha(if active {
                    1.0
                } else {
                    0.8
                }),
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        Some(palette.background.strong.color.into())
                    }
                    _ => None,
                },
                border: Border {
                    radius: 4.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    // Tooltip is a visual pointer hint, not an accessibility semantics node.
    let content = tooltip(control, text(name).size(11), tooltip::Position::Bottom)
        .padding(8)
        .into();
    Element::new(Control {
        content,
        activation: Some(message),
    })
}

/// Give an existing control keyboard activation and a visible focus ring.
/// The caller retains its pointer behavior.
pub fn focusable<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    message: M,
) -> Element<'a, M> {
    Element::new(Control {
        content: content.into(),
        activation: Some(message),
    })
}

/// Preserve button styling and pointer behavior; disabled buttons do not tab.
pub fn action<'a, M: Clone + 'a>(
    control: button::Button<'a, M>,
    message: impl Into<Option<M>>,
) -> Element<'a, M> {
    match message.into() {
        Some(message) => focusable(control.on_press(message.clone()), message),
        None => control.on_press_maybe(None).into(),
    }
}

/// Wrap once around the common ancestor, not around each individual toggle.
/// Handles traversal locally, without subscriptions, globals, or Message variants.
/// Native Iced traversal leaves focus empty at the end, then starts at the other
/// end on the next Tab. The scope should include all controls in the form.
pub fn focus_scope<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Control {
        content: content.into(),
        activation: None,
    })
}

#[derive(Default)]
struct State {
    focused: bool,
    key_down: Option<Named>,
}

impl State {
    fn press(&mut self, key: Named, repeat: bool) {
        if !repeat && self.focused && self.key_down.is_none() {
            self.key_down = Some(key);
        }
    }

    fn release(&mut self, key: Named) -> bool {
        if self.focused && self.key_down == Some(key) {
            self.key_down = None;
            true
        } else {
            false
        }
    }
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }
    fn focus(&mut self) {
        self.focused = true;
    }
    fn unfocus(&mut self) {
        self.focused = false;
        self.key_down = None;
    }
}

// Operations visit untranslated content layouts. Pass one records the focused
// node and its scroll ancestor; pass two adjusts that viewport, not the toolbar.
#[derive(Default)]
struct FocusBounds {
    focused: Option<Rectangle>,
    scroll_bounds: Option<Rectangle>,
    pending_scroll: Option<Rectangle>,
}

impl Operation for FocusBounds {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let ancestor = self.pending_scroll.take();
        let mut child = Self::default();
        operate(&mut child);
        if child.focused.is_some() {
            self.focused = child.focused;
            self.scroll_bounds = child.scroll_bounds.or(ancestor);
        }
    }

    fn focusable(
        &mut self,
        _: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        state: &mut dyn Focusable,
    ) {
        if state.is_focused() {
            self.focused = Some(bounds);
        }
    }

    fn scrollable(
        &mut self,
        _: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        self.pending_scroll = Some(bounds);
    }
}

struct RevealFocus(FocusBounds);

fn reveal_offset(
    start: f32,
    size: f32,
    viewport: f32,
    extent: f32,
    translation: f32,
    content: f32,
) -> f32 {
    let visible_start = start - translation;
    let delta = if visible_start < viewport {
        visible_start - viewport
    } else if visible_start + size > viewport + extent {
        (visible_start + size - viewport - extent).min(visible_start - viewport)
    } else {
        0.0
    };
    (translation + delta).clamp(0.0, (content - extent).max(0.0))
}

impl Operation for RevealFocus {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        if self.0.scroll_bounds != Some(bounds) {
            return;
        }
        if let Some(focus) = self.0.focused {
            state.scroll_to(operation::scrollable::AbsoluteOffset {
                x: Some(reveal_offset(
                    focus.x,
                    focus.width,
                    bounds.x,
                    bounds.width,
                    translation.x,
                    content.width,
                )),
                y: Some(reveal_offset(
                    focus.y,
                    focus.height,
                    bounds.y,
                    bounds.height,
                    translation.y,
                    content.height,
                )),
            });
        }
    }
}

struct Control<'a, M> {
    content: Element<'a, M>,
    // None is a traversal scope; Some is one focusable toggle.
    activation: Option<M>,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Control<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.activation.is_some() {
            operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<State>());
        }
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if self.activation.is_none() {
            if let Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                modifiers,
                ..
            }) = event
            {
                let mut op: Box<dyn Operation> = if modifiers.shift() {
                    Box::new(operation::focusable::focus_previous::<()>())
                } else {
                    Box::new(operation::focusable::focus_next::<()>())
                };
                loop {
                    self.operate(tree, layout, renderer, op.as_mut());
                    match op.finish() {
                        operation::Outcome::Chain(next) => op = next,
                        _ => break,
                    }
                }
                let mut focused = FocusBounds::default();
                self.operate(tree, layout, renderer, &mut focused);
                self.operate(tree, layout, renderer, &mut RevealFocus(focused));
                shell.capture_event();
                shell.request_redraw();
                return;
            }
        } else if let Some(activation) = &self.activation {
            let state = tree.state.downcast_mut::<State>();
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerPressed { .. }) => {
                    state.focused = cursor.is_over(layout.bounds());
                    state.key_down = None;
                    shell.request_redraw();
                }
                Event::Window(iced::window::Event::Unfocused) => {
                    state.unfocus();
                    shell.request_redraw();
                }
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(key @ (Named::Space | Named::Enter)),
                    modifiers,
                    repeat,
                    ..
                }) if state.focused && !modifiers.command() && !modifiers.alt() => {
                    // Ignore auto-repeat; publish once on matching release.
                    state.press(*key, *repeat);
                    shell.capture_event();
                    return;
                }
                Event::Keyboard(keyboard::Event::KeyReleased {
                    key: Key::Named(key @ (Named::Space | Named::Enter)),
                    ..
                }) if state.focused => {
                    if state.release(*key) {
                        shell.publish(activation.clone());
                    }
                    shell.capture_event();
                    return;
                }
                _ => {}
            }
        }
        // Button retains hit testing, press/release cancellation, touch, hover,
        // cursor semantics, and its own pressed state.
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if self.activation.is_some() && tree.state.downcast_ref::<State>().focused {
            use iced::advanced::Renderer as _;
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        color: theme.extended_palette().primary.strong.color,
                        width: 2.0,
                        radius: 4.0.into(),
                    },
                    ..renderer::Quad::default()
                },
                iced::Color::TRANSPARENT,
            );
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hidden_check_uses_an_empty_outline_not_a_dim_checkmark() {
        assert_eq!(check_svg(false, false), UNCHECKED);
        assert!(check_svg(false, false).contains(r#"<path d="M5 5h14v14H5Z"/>"#));
        assert!(!check_svg(false, false).contains("m5 12 4 4L19 6"));
        assert_eq!(check_svg(true, false), CHECK);
        for selected in [false, true] {
            assert_eq!(check_svg(selected, true), DASH);
        }
    }
    use super::*;
    use crate::app::Message;

    fn traverse(states: &mut [State], mut op: Box<dyn Operation>) {
        loop {
            for state in states.iter_mut() {
                op.focusable(None, Rectangle::default(), state);
            }
            match op.finish() {
                operation::Outcome::Chain(next) => op = next,
                _ => break,
            }
        }
    }

    #[test]
    fn unchecked_glyph_is_dim_but_checked_and_mixed_glyphs_are_opaque() {
        assert_eq!(check_opacity(false, false), 0.5);
        for (selected, mixed) in [(true, false), (false, true), (true, true)] {
            assert_eq!(check_opacity(selected, mixed), 1.0);
        }
    }

    #[test]
    fn watch_tooltip_is_only_the_next_action() {
        assert_eq!(watch_hint(false, false), "Watch");
        for (watched, mixed) in [(true, false), (false, true), (true, true)] {
            assert_eq!(watch_hint(watched, mixed), "Don't watch");
        }
    }

    #[test]
    fn keyboard_activation_ignores_repeat_and_requires_matching_release() {
        for key in [Named::Space, Named::Enter] {
            let mut state = State::default();
            state.focus();
            state.press(key, false);
            state.press(key, true);
            state.press(key, true);
            let other = if key == Named::Space {
                Named::Enter
            } else {
                Named::Space
            };
            assert!(!state.release(other));
            assert!(state.release(key));
            assert!(!state.release(key));
            state.press(key, false);
            assert!(state.release(key));
        }
    }

    #[test]
    fn focus_loss_cancels_keyboard_activation() {
        for key in [Named::Space, Named::Enter] {
            let mut state = State::default();
            state.press(key, false);
            assert!(state.key_down.is_none());
            state.focus();
            state.press(key, false);
            state.unfocus();
            assert!(state.key_down.is_none());
            assert!(!state.release(key));
            state.focus();
            assert!(!state.release(key));
            state.press(key, false);
            assert!(state.release(key));
        }
    }

    #[test]
    fn held_key_cannot_arm_new_focus_after_tab() {
        for key in [Named::Space, Named::Enter] {
            let mut states = [State::default(), State::default()];
            states[0].focus();
            states[0].press(key, false);
            traverse(
                &mut states,
                Box::new(operation::focusable::focus_next::<()>()),
            );
            states[1].press(key, true);
            assert!(!states[0].release(key));
            assert!(!states[1].release(key));
            states[1].press(key, false);
            assert!(states[1].release(key));
        }
    }

    #[test]
    fn disabled_actions_have_no_keyboard_control_state() {
        let enabled = action(button("Expand"), Message::ExpandRepository(1));
        let disabled: Element<'_, Message> = action(button("Disabled"), None);
        assert_eq!(Tree::new(&enabled).tag, tree::Tag::of::<State>());
        assert_ne!(Tree::new(&disabled).tag, tree::Tag::of::<State>());
    }

    #[test]
    fn controls_accept_an_independent_borrowed_message() {
        #[derive(Clone)]
        struct OtherMessage<'a>(&'a str);

        let label = String::from("Gallery");
        let message = OtherMessage(&label);
        let check = check(label.clone(), false, true, |_| message.clone());
        let eye = eye(true, false, message.clone());
        let focusable = focusable(text("Focusable"), message.clone());
        let enabled = action(button("Enabled"), message.clone());
        let disabled = action(button("Disabled"), None::<OtherMessage<'_>>);
        let scope = focus_scope(iced::widget::column![
            check, eye, focusable, enabled, disabled
        ]);

        let tree = Tree::new(&scope);
        assert_eq!(tree.tag, tree::Tag::of::<State>());
        assert_eq!(message.0, "Gallery");
    }

    #[derive(Default)]
    struct ScrollState(Option<operation::scrollable::AbsoluteOffset<Option<f32>>>);

    impl operation::Scrollable for ScrollState {
        fn snap_to(&mut self, _: operation::scrollable::RelativeOffset<Option<f32>>) {
            panic!("unexpected snap");
        }
        fn scroll_to(&mut self, offset: operation::scrollable::AbsoluteOffset<Option<f32>>) {
            self.0 = Some(offset);
        }
        fn scroll_by(
            &mut self,
            _: operation::scrollable::AbsoluteOffset,
            _: Rectangle,
            _: Rectangle,
        ) {
            panic!("unexpected relative scroll");
        }
    }

    fn rect(y: f32, height: f32) -> Rectangle {
        Rectangle {
            x: 10.0,
            y,
            width: 200.0,
            height,
        }
    }

    #[test]
    fn two_pass_reveal_tracks_ancestor_and_untranslated_layout() {
        let viewport = rect(100.0, 200.0);
        let content = rect(100.0, 1000.0);
        for (focus_y, translation_y, expected) in [
            (600.0, 0.0, 330.0),   // Tab down to a clipped row
            (200.0, 400.0, 100.0), // Shift-Tab above the scrolled viewport
            (550.0, 400.0, 400.0), // Already visible: retain offset
            (1070.0, 0.0, 800.0),  // Last row at bottom of long list
        ] {
            let mut scroll = ScrollState::default();
            let mut state = State::default();
            state.focus();
            let mut found = FocusBounds::default();
            found.traverse(&mut |op| {
                op.scrollable(
                    None,
                    viewport,
                    content,
                    Vector::new(0.0, translation_y),
                    &mut scroll,
                );
                op.traverse(&mut |op| {
                    // An intervening container must not lose the scroll ancestor.
                    op.traverse(&mut |op| op.focusable(None, rect(focus_y, 30.0), &mut state));
                });
            });
            assert_eq!(found.scroll_bounds, Some(viewport));
            let mut reveal = RevealFocus(found);
            reveal.scrollable(
                None,
                viewport,
                content,
                Vector::new(0.0, translation_y),
                &mut scroll,
            );
            assert_eq!(scroll.0.unwrap().y, Some(expected));
        }
    }

    #[test]
    fn toolbar_focus_does_not_scroll_list() {
        let mut found = FocusBounds::default();
        let mut state = State::default();
        state.focus();
        let mut scroll = ScrollState::default();
        found.traverse(&mut |op| {
            op.focusable(None, rect(20.0, 30.0), &mut state);
            op.scrollable(
                None,
                rect(100.0, 200.0),
                rect(100.0, 1000.0),
                Vector::ZERO,
                &mut scroll,
            );
            op.traverse(&mut |_| {});
        });
        assert!(found.focused.is_some());
        assert!(found.scroll_bounds.is_none());
        RevealFocus(found).scrollable(
            None,
            rect(100.0, 200.0),
            rect(100.0, 1000.0),
            Vector::ZERO,
            &mut scroll,
        );
        assert!(scroll.0.is_none());
    }

    #[test]
    fn traversal_preserves_native_text_input_focus() {
        type Paragraph = <Renderer as iced::advanced::text::Renderer>::Paragraph;
        let mut input = iced::widget::text_input::State::<Paragraph>::new();
        let mut control = State::default();
        input.focus();
        for previous in [false, true] {
            let mut op: Box<dyn Operation> = if previous {
                Box::new(operation::focusable::focus_previous::<()>())
            } else {
                Box::new(operation::focusable::focus_next::<()>())
            };
            loop {
                op.focusable(None, Rectangle::default(), &mut input);
                op.focusable(None, Rectangle::default(), &mut control);
                match op.finish() {
                    operation::Outcome::Chain(next) => op = next,
                    _ => break,
                }
            }
            assert_eq!(input.is_focused(), previous);
            assert_eq!(control.focused, !previous);
        }
    }

    #[test]
    fn traversal_moves_focus_and_clears_pending_activation() {
        let mut states = [State::default(), State::default()];
        traverse(
            &mut states,
            Box::new(operation::focusable::focus_next::<()>()),
        );
        assert!(states[0].focused && !states[1].focused);
        states[0].key_down = Some(Named::Space);
        traverse(
            &mut states,
            Box::new(operation::focusable::focus_next::<()>()),
        );
        assert!(!states[0].focused && states[1].focused);
        assert!(states[0].key_down.is_none());
        traverse(
            &mut states,
            Box::new(operation::focusable::focus_previous::<()>()),
        );
        assert!(states[0].focused && !states[1].focused);
    }
}

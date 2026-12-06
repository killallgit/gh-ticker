//! Preserve row widget state when filter sections reorder their children.
//! Iced's keyed column only handles contiguous insertions/removals, not arbitrary
//! permutations; watch/display toggles can move a row across section headings.
use super::Message;
use iced::{
    Element, Event, Length, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
    mouse,
    widget::Column,
};
use std::collections::BTreeMap;

pub(super) struct StableColumn<'a, Key> {
    keys: Vec<Key>,
    content: Column<'a, Message>,
}

impl<'a, Key> StableColumn<'a, Key> {
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            content: Column::new(),
        }
    }
    pub fn push(mut self, key: Key, child: impl Into<Element<'a, Message>>) -> Self {
        let child = child.into();
        // Keep our keys aligned with Column::push, which discards void children.
        if child.as_widget().size_hint().is_void() {
            return self;
        }
        self.keys.push(key);
        self.content = self.content.push(child);
        self
    }
}

impl<Key: Clone + Ord + 'static> Widget<Message, Theme, Renderer> for StableColumn<'_, Key> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Vec<Key>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(self.keys.clone())
    }
    fn children(&self) -> Vec<Tree> {
        self.content.children()
    }
    fn diff(&self, tree: &mut Tree) {
        let old_keys = tree.state.downcast_ref::<Vec<Key>>();
        if old_keys != &self.keys {
            let mut old: BTreeMap<_, _> = old_keys
                .iter()
                .cloned()
                .zip(std::mem::take(&mut tree.children))
                .collect();
            tree.children = self
                .keys
                .iter()
                .map(|key| old.remove(key).unwrap_or_else(Tree::empty))
                .collect();
            tree.state = tree::State::new(self.keys.clone());
        }
        self.content.diff(tree);
    }
    fn size(&self) -> Size<Length> {
        self.content.size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.layout(tree, renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.operate(tree, layout, renderer, operation);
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
        self.content.update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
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
        self.content
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.content
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Key: Clone + Ord + 'static> From<StableColumn<'a, Key>> for Element<'a, Message> {
    fn from(column: StableColumn<'a, Key>) -> Self {
        Self::new(column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn void_children_do_not_desynchronize_keys_and_widget_trees() {
        let column = StableColumn::new()
            .push((0, 0), iced::widget::Space::new().width(0).height(0))
            .push((1, 1), iced::widget::text("Repository"));
        assert_eq!(column.keys, [(1, 1)]);
        assert_eq!(column.children().len(), 1);
    }
}

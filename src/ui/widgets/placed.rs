//! Parts put exactly where they are told to be.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

use crate::app::Message;

/// Where a part goes. Empty: nowhere.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: Rectangle,
    /// Nothing of it shows outside of this.
    pub within: Option<Rectangle>,
    /// How far from there it is drawn once more.
    pub again: Option<Vector>,
}

impl Place {
    /// Out of sight, but still there: it can be told to scroll, say.
    pub fn hidden(at: Rectangle) -> Self {
        Place { at, within: Some(Rectangle::default()), again: None }
    }

    pub fn is_seen(&self) -> bool {
        self.at.width > 0.0 && self.within.is_none_or(|w| w.width > 0.0)
    }
}

pub struct Placed<'a, F> {
    parts: Vec<Element<'a, Message>>,
    height: Length,
    /// The place of each part in the room there is.
    places: F,
    placed: Vec<Place>,
}

impl<'a, F: Fn(Size) -> Vec<Place> + 'a> Placed<'a, F> {
    pub fn new(parts: Vec<Element<'a, Message>>, height: impl Into<Length>, places: F) -> Self {
        Placed { parts, height: height.into(), places, placed: Vec::new() }
    }
}

/// The parts that have a place, each with its state and whether it is seen.
macro_rules! parts {
    ($parts:expr, $trees:expr, $layout:expr, $places:expr) => {
        $parts.into_iter().zip($trees).zip($layout.children()).zip($places).filter(|(_, place)| place.at.width > 0.0).map(|(((part, tree), layout), place)| (part, tree, layout, place.is_seen()))
    };
}

impl<F: Fn(Size) -> Vec<Place>> Widget<Message, Theme, Renderer> for Placed<'_, F> {
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, self.height)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let room = limits.resolve(Length::Fill, self.height, Size::ZERO);
        self.placed = (self.places)(room);
        let nodes = self.parts.iter_mut().zip(&mut tree.children).zip(&self.placed).map(|((part, tree), place)| {
            if place.at.width <= 0.0 {
                return layout::Node::default();
            }
            part.as_widget_mut().layout(tree, renderer, &layout::Limits::new(Size::ZERO, place.at.size())).move_to(place.at.position())
        });
        layout::Node::with_children(room, nodes.collect())
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let origin = layout.position() - iced::Point::ORIGIN;
        for (((part, tree), layout), place) in self.parts.iter().zip(&tree.children).zip(layout.children()).zip(&self.placed) {
            let part = part.as_widget();
            let bounds = layout.bounds();
            let Some(within) = place.within else {
                if bounds.intersects(viewport) {
                    part.draw(tree, renderer, theme, style, layout, cursor, viewport);
                }
                continue;
            };
            let Some(within) = (within + origin).intersection(viewport) else { continue };
            for by in [Some(Vector::ZERO), place.again].into_iter().flatten() {
                if (bounds + by).intersects(&within) {
                    // Layers inside of this one only know the viewport.
                    renderer.with_layer(within, |renderer| {
                        renderer.with_translation(by, |renderer| part.draw(tree, renderer, theme, style, layout, mouse::Cursor::Unavailable, &(within - by)));
                    });
                }
            }
        }
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        for (part, tree, layout, is_seen) in parts!(&mut self.parts, &mut tree.children, layout, &self.placed) {
            // Out of sight, only that what was held there has been let go.
            let cursor = if is_seen { cursor } else { mouse::Cursor::Unavailable };
            if is_seen || matches!(event, Event::Mouse(mouse::Event::ButtonReleased(_))) {
                part.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
            }
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        let seen = parts!(&self.parts, &tree.children, layout, &self.placed).filter(|(.., is_seen)| *is_seen);
        seen.map(|(part, tree, layout, _)| part.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)).max().unwrap_or_default()
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for (part, tree, layout, _) in parts!(&mut self.parts, &mut tree.children, layout, &self.placed) {
                part.as_widget_mut().operate(tree, layout, renderer, operation);
            }
        });
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let seen = parts!(&mut self.parts, &mut tree.children, layout, &self.placed).filter(|(.., is_seen)| *is_seen);
        let over: Vec<_> = seen.filter_map(|(part, tree, layout, _)| part.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)).collect();
        (!over.is_empty()).then(|| overlay::Group::with_children(over).overlay())
    }
}

impl<'a, F: Fn(Size) -> Vec<Place> + 'a> From<Placed<'a, F>> for Element<'a, Message> {
    fn from(placed: Placed<'a, F>) -> Self {
        Element::new(placed)
    }
}

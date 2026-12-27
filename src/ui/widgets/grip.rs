//! A part that can be picked up and dropped somewhere else, or on which
//! something can be dropped.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::app::{Message, Spot};
use crate::ui::theme;

/// How far the pointer goes with the button down before it isn't a click.
const FAR: f32 = 7.0;

/// Where on a part it shows that what is dragged would go there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Above,
    Below,
    Whole,
}

pub struct Grip<'a> {
    content: Element<'a, Message>,
    lift: Option<Message>,
    spot: Option<Spot>,
    mark: Option<Mark>,
}

#[derive(Default)]
struct State {
    pressed: Option<Point>,
    lifted: bool,
    over: bool,
}

impl<'a> Grip<'a> {
    /// `lift` is sent when it is picked up.
    pub fn new(content: impl Into<Element<'a, Message>>, lift: Option<Message>) -> Self {
        Grip { content: content.into(), lift, spot: None, mark: None }
    }

    /// The place that it is for what is being dragged now.
    pub fn spot(mut self, spot: Option<Spot>, mark: Option<Mark>) -> Self {
        (self.spot, self.mark) = (spot, mark);
        self
    }
}

impl Widget<Message, Theme, Renderer> for Grip<'_> {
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
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        let Some(mark) = self.mark else { return };
        let b = layout.bounds();
        let line = |y: f32| Rectangle { x: b.x + 8.0, y: y - 1.0, width: b.width - 16.0, height: 2.0 };
        let (bounds, color, radius) = match mark {
            Mark::Above => (line(b.y), theme::accent(), 1.0),
            Mark::Below => (line(b.y + b.height), theme::accent(), 1.0),
            Mark::Whole => (b, theme::with_alpha(theme::accent(), 0.25), theme::small_radius()),
        };
        renderer.with_layer(*viewport, |renderer| {
            renderer.fill_quad(renderer::Quad { bounds, border: iced::Border { radius: radius.into(), ..Default::default() }, ..Default::default() }, color);
        });
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        let state = tree.state.downcast_mut::<State>();
        let over = cursor.is_over(layout.bounds());
        let mut cursor = cursor;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => state.pressed = cursor.position(),
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(from), Some(now), Some(lift)) = (state.pressed, cursor.position(), &self.lift) {
                    if from.distance(now) > FAR {
                        (state.pressed, state.lifted) = (None, true);
                        shell.publish(lift.clone());
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.pressed = None;
                if std::mem::take(&mut state.lifted) {
                    // What is dropped where it was isn't clicked.
                    cursor = mouse::Cursor::Unavailable;
                }
            }
            _ => {}
        }
        match &self.spot {
            Some(spot) if state.over != over => {
                state.over = over;
                shell.publish(if over { Message::Over(spot.clone()) } else { Message::NotOver(spot.clone()) });
            }
            Some(_) => {}
            None => state.over = false,
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().lifted {
            return mouse::Interaction::Grabbing;
        }
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a> From<Grip<'a>> for Element<'a, Message> {
    fn from(grip: Grip<'a>) -> Self {
        Element::new(grip)
    }
}

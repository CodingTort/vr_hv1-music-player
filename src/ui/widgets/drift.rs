//! The blurred cover behind the Now Playing page, on the move: it turns, and
//! a second one flows over it the other way, while the music plays.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, Clipboard, Shell};
use iced::{window, Element, Event, Length, Radians, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::clock::Clock;

/// 30 times a second is enough for something so slow and soft.
const FRAME: Duration = Duration::from_millis(33);
/// Seconds for a full turn.
const TURN: f32 = 80.0;

pub struct Drift {
    picture: Handle,
    clock: Arc<Clock>,
}

impl Drift {
    pub fn new(picture: Handle, clock: Arc<Clock>) -> Self {
        Drift { picture, clock }
    }
}

#[derive(Default)]
struct State {
    /// How long it has moved.
    secs: f32,
    last: Option<Instant>,
}

impl Widget<Message, Theme, Renderer> for Drift {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, _layout: Layout<'_>, _cursor: mouse::Cursor, _renderer: &Renderer, _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, _viewport: &Rectangle) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return };
        let state = tree.state.downcast_mut::<State>();
        if !self.clock.is_playing() {
            state.last = None;
            return;
        }
        let since = state.last.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        state.last = Some(*now);
        // (After this long it is as at the beginning.)
        state.secs = (state.secs + since.as_secs_f32().min(0.1)) % (2.0 * TURN);
        shell.request_redraw_at(*now + FRAME);
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        let b = layout.bounds();
        let turned = tree.state.downcast_ref::<State>().secs / TURN * TAU;
        // Large enough to reach the corners however it is turned.
        let reach = b.width.hypot(b.height);
        // (In another shape than its own it would be skewed.)
        let shape = match self.picture {
            Handle::Rgba { width, height, .. } => width as f32 / height.max(1) as f32,
            _ => 1.0,
        };
        let mut lay = |size: f32, away: f32, angle: f32, opacity: f32| {
            let (width, height) = (size * shape.max(1.0), size / shape.min(1.0));
            let (x, y) = (b.center_x() + away * angle.cos(), b.center_y() + away * angle.sin());
            let at = Rectangle { x: x - width / 2.0, y: y - height / 2.0, width, height };
            renderer.draw_image(Image::new(self.picture.clone()).rotation(Radians(angle)).opacity(opacity), at, b);
        };
        lay(reach, 0.0, turned, 1.0);
        let away = reach * 0.2;
        lay(reach + 2.0 * away, away, 2.0 - turned * 1.5, 0.5);
    }
}

impl<'a> From<Drift> for Element<'a, Message> {
    fn from(drift: Drift) -> Self {
        Element::new(drift)
    }
}

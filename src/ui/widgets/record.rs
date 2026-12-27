//! The cover as a record that turns while the music plays.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, Clipboard, Renderer as _, Shell};
use iced::{window, Border, Color, Element, Event, Length, Radians, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::clock::Clock;
use crate::ui::theme;

/// 60 times a second.
const FRAME: Duration = Duration::from_micros(16_667);
/// Slower than a real one, which nobody could look at.
const TURN: f32 = 9.0;

pub struct Record {
    cover: Option<Handle>,
    clock: Arc<Clock>,
    size: f32,
}

impl Record {
    pub fn new(cover: Option<Handle>, clock: Arc<Clock>, size: f32) -> Self {
        Record { cover, clock, size }
    }
}

#[derive(Default)]
struct State {
    angle: f32,
    last: Option<Instant>,
}

impl Widget<Message, Theme, Renderer> for Record {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, _limits: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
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
        state.angle = (state.angle + since.as_secs_f32().min(0.1) / TURN * std::f32::consts::TAU) % std::f32::consts::TAU;
        shell.request_redraw_at(*now + FRAME);
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        let b = layout.bounds();
        let circle = |size: f32| Rectangle { x: b.center_x() - size / 2.0, y: b.center_y() - size / 2.0, width: size, height: size };
        let ring = |size: f32, fill: Color, line: Color| {
            (Quad { bounds: circle(size), border: Border { radius: (size / 2.0).into(), width: 1.0, color: line }, ..Quad::default() }, fill)
        };
        let white = |alpha| theme::with_alpha(Color::WHITE, alpha);
        let (disc, black) = ring(b.width, Color::from_rgb8(0x12, 0x12, 0x14), white(0.12));
        renderer.fill_quad(disc, black);
        // The grooves, and a wider gap between two songs here and there.
        let label = b.width * 0.62;
        let n = ((b.width - label) / 9.0) as usize;
        for i in 1..n {
            let (groove, none) = ring(b.width - i as f32 * 9.0, Color::TRANSPARENT, white(if i % 5 == 0 { 0.13 } else { 0.05 }));
            renderer.fill_quad(groove, none);
        }
        match &self.cover {
            Some(cover) => {
                let angle = tree.state.downcast_ref::<State>().angle;
                let at = circle(label);
                let picture = Image { border_radius: (label / 2.0).into(), ..Image::new(cover.clone()).rotation(Radians(angle)) };
                renderer.draw_image(picture, at, at);
            }
            None => {
                let (plain, color) = ring(label, theme::accent(), white(0.2));
                renderer.fill_quad(plain, color);
            }
        }
        renderer.with_layer(b, |renderer| {
            let (hole, color) = ring((b.width * 0.035).max(8.0), theme::base(), theme::with_alpha(Color::BLACK, 0.5));
            renderer.fill_quad(hole, color);
        });
    }
}

impl<'a> From<Record> for Element<'a, Message> {
    fn from(record: Record) -> Self {
        Element::new(record)
    }
}

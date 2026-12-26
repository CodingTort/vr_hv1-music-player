//! The visualiser: bars that jump with the music. It asks for the levels as
//! it draws, and stops once the bars have settled.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, Clipboard, Renderer as _, Shell};
use iced::{window, Border, Element, Event, Length, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::audio::spectrum::{arrange, Live};
use crate::clock::Clock;
use crate::ui::theme;

/// 60 times a second.
const FRAME: Duration = Duration::from_micros(16_667);

pub struct Bars {
    live: Arc<Live>,
    clock: Arc<Clock>,
    /// From the middle to all sides, or up from the bottom.
    mirrored: bool,
    height: f32,
    opacity: f32,
}

impl Bars {
    pub fn new(live: Arc<Live>, clock: Arc<Clock>, mirrored: bool, height: f32) -> Self {
        Bars { live, clock, mirrored, height, opacity: 1.0 }
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

#[derive(Default)]
struct State {
    levels: Vec<f32>,
    last: Option<Instant>,
}

impl Widget<Message, Theme, Renderer> for Bars {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fixed(self.height), Size::ZERO))
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, _layout: Layout<'_>, _cursor: mouse::Cursor, _renderer: &Renderer, _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, _viewport: &Rectangle) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return };
        let state = tree.state.downcast_mut::<State>();
        if state.last.is_none_or(|t| *now >= t + FRAME - Duration::from_millis(4)) {
            state.last = Some(*now);
            state.levels = self.live.bars(*now);
        }
        if self.clock.is_playing() || state.levels.iter().any(|l| *l > 0.004) {
            shell.request_redraw_at(state.last.unwrap_or(*now) + FRAME);
        }
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        let levels = &tree.state.downcast_ref::<State>().levels;
        let b = layout.bounds();
        if levels.is_empty() || b.width < 8.0 {
            return;
        }
        // As many bars as fit, spread over the whole width.
        let most = if self.mirrored { 2 * levels.len() } else { levels.len() };
        let n = ((b.width / 5.0) as usize).clamp(1, most);
        let slot = b.width / n as f32;
        let bar = (slot * 0.6).max(2.0);
        let color = theme::accent();
        for (i, level) in arrange(levels, n, self.mirrored).into_iter().enumerate() {
            // At rest a row of dots.
            let h = (level * b.height).max(bar.min(4.0));
            let y = if self.mirrored { b.center_y() - h / 2.0 } else { b.y + b.height - h };
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle { x: b.x + (i as f32 + 0.5) * slot - bar / 2.0, y, width: bar, height: h },
                    border: Border { radius: (bar / 2.0).min(3.0).into(), ..Border::default() },
                    ..Quad::default()
                },
                theme::with_alpha(color, (0.35 + 0.65 * level) * self.opacity),
            );
        }
    }
}

impl<'a> From<Bars> for Element<'a, Message> {
    fn from(bars: Bars) -> Self {
        Element::new(bars)
    }
}

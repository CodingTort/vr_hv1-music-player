//! The visualiser: bars that jump with the music. It reads the newest levels
//! as it draws, 30 times a second, and stops once the bars have settled.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, Clipboard, Renderer as _, Shell};
use iced::{window, Border, Element, Event, Length, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::audio::spectrum::Live;
use crate::clock::Clock;
use crate::ui::theme;

const FRAME: Duration = Duration::from_millis(33);

pub struct Bars {
    live: Arc<Live>,
    clock: Arc<Clock>,
    /// Up and down from the middle, or up from the bottom.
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
    fresh: Vec<f32>,
    shown: RefCell<Vec<f32>>,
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
        let playing = self.clock.is_playing();
        let due = state.last.is_none_or(|t| *now >= t + FRAME - Duration::from_millis(4));
        let shown = state.shown.get_mut();
        if due {
            state.last = Some(*now);
            self.live.read(&mut state.fresh);
            shown.resize(state.fresh.len(), 0.0);
            for (bar, &level) in shown.iter_mut().zip(&state.fresh) {
                let level = if playing { level } else { 0.0 };
                // Up with a hit, down more slowly, so beats stay readable.
                *bar += (level - *bar) * if level > *bar { 0.7 } else { 0.25 };
            }
        }
        if playing || shown.iter().any(|b| *b > 0.004) {
            shell.request_redraw_at(state.last.unwrap_or(*now) + FRAME);
        }
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        let levels = tree.state.downcast_ref::<State>().shown.borrow();
        let b = layout.bounds();
        if levels.is_empty() || b.width < 8.0 {
            return;
        }
        // As many bars as fit, spread over the whole width.
        let n = ((b.width / 5.0) as usize).clamp(1, levels.len());
        let slot = b.width / n as f32;
        let bar = (slot * 0.6).max(2.0);
        let color = theme::accent();
        for i in 0..n {
            let level = levels[i * levels.len() / n].clamp(0.0, 1.0);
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

//! The visualiser: bars, dots or a line that jump with the music. It asks
//! for the levels as it draws, and stops once they have settled.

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
use crate::config::Config;
use crate::ui::theme;

/// 60 times a second.
const FRAME: Duration = Duration::from_micros(16_667);

#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    /// From the middle to all sides.
    Mirrored,
    /// Up from the bottom.
    Bottom,
    /// Up from the bottom in rows of dots.
    Dots,
    Line,
}

pub struct Bars {
    live: Arc<Live>,
    clock: Arc<Clock>,
    shape: Shape,
    rainbow: bool,
    height: f32,
    opacity: f32,
}

impl Bars {
    pub fn new(live: Arc<Live>, clock: Arc<Clock>, cfg: &Config, height: f32) -> Self {
        let shape = match cfg.spectrum_style.as_str() {
            "bottom" => Shape::Bottom,
            "dots" => Shape::Dots,
            "line" => Shape::Line,
            _ => Shape::Mirrored,
        };
        Bars { live, clock, shape, rainbow: cfg.spectrum_colors == "rainbow", height, opacity: 1.0 }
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
        let mut draw = |x: f32, y: f32, width: f32, height: f32, radius: f32, alpha: f32| {
            let color = if self.rainbow { theme::rainbow((x - b.x) / b.width) } else { theme::accent() };
            let border = Border { radius: radius.into(), ..Border::default() };
            renderer.fill_quad(Quad { bounds: Rectangle { x, y, width, height }, border, ..Quad::default() }, theme::with_alpha(color, alpha * self.opacity));
        };
        let mirrored = self.shape == Shape::Mirrored;
        // As many bars as fit, spread over the whole width.
        let most = if mirrored { 2 * levels.len() } else { levels.len() };
        let across = if self.shape == Shape::Dots { 9.0 } else { 5.0 };
        let n = ((b.width / across) as usize).clamp(1, most);
        let slot = b.width / n as f32;
        let bar = (slot * 0.6).max(2.0);
        let levels = arrange(levels, n, mirrored);
        match self.shape {
            Shape::Mirrored | Shape::Bottom => {
                for (i, level) in levels.into_iter().enumerate() {
                    // At rest a row of dots.
                    let h = (level * b.height).max(bar.min(4.0));
                    let y = if mirrored { b.center_y() - h / 2.0 } else { b.y + b.height - h };
                    draw(b.x + (i as f32 + 0.5) * slot - bar / 2.0, y, bar, h, (bar / 2.0).min(3.0), 0.35 + 0.65 * level);
                }
            }
            Shape::Dots => {
                let size = bar.min(6.0);
                let row = size + 3.0;
                let rows = ((b.height / row) as usize).max(1);
                for (i, level) in levels.into_iter().enumerate() {
                    let lit = (level * rows as f32).round().max(1.0) as usize;
                    for r in 0..lit.min(rows) {
                        // Brighter towards the top.
                        let alpha = 0.4 + 0.6 * r as f32 / rows as f32;
                        draw(b.x + (i as f32 + 0.5) * slot - size / 2.0, b.y + b.height - (r + 1) as f32 * row + 3.0, size, size, size / 2.0, alpha);
                    }
                }
            }
            Shape::Line => {
                // In narrow steps that overlap, so it is one line, with a
                // soft shade under it.
                const STEP: f32 = 2.0;
                const THICK: f32 = 2.5;
                let at = |x: f32| {
                    let p = (x / slot - 0.5).clamp(0.0, (n - 1) as f32);
                    let (i, t) = (p as usize, p.fract());
                    let (from, to) = (levels[i], levels[(i + 1).min(n - 1)]);
                    // Round tops: the slope is flat at each value.
                    let t = t * t * (3.0 - 2.0 * t);
                    b.y + (b.height - THICK) * (1.0 - (from + (to - from) * t))
                };
                let steps = (b.width / STEP) as usize;
                for i in 0..steps {
                    let x = i as f32 * STEP;
                    let (y, next) = (at(x), at(x + STEP));
                    let top = y.min(next);
                    draw(b.x + x, top, STEP, (y - next).abs() + THICK, 0.0, 1.0);
                    draw(b.x + x, top + THICK, STEP, b.y + b.height - top - THICK, 0.0, 0.14);
                }
            }
        }
    }
}

impl<'a> From<Bars> for Element<'a, Message> {
    fn from(bars: Bars) -> Self {
        Element::new(bars)
    }
}

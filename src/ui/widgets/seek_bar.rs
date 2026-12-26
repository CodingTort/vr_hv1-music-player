//! The song's progress: click or drag to move, times at the ends. It reads
//! the playback clock itself and redraws only when the bar would move by a
//! pixel or a time label changes.

use std::sync::Arc;
use std::time::Duration;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, Clipboard, Renderer as _, Shell};
use iced::font::Weight;
use iced::{alignment, window, Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::clock::Clock;
use crate::ui::{icons, theme};

pub struct SeekBar {
    clock: Arc<Clock>,
    /// The length from the file's tags, until the decoder knows better.
    duration: Duration,
    place: Place,
    opacity: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// A line of its own, with the times at its ends.
    Line,
    /// The same in white, over a picture whatever the theme.
    Video,
    /// The edge of the panel it lies on, round corners included: the one
    /// towards the middle of the window.
    Edge,
}

impl SeekBar {
    pub fn new(clock: Arc<Clock>, duration: Duration) -> Self {
        SeekBar { clock, duration, place: Place::Line, opacity: 1.0 }
    }

    pub fn on_video(self) -> Self {
        SeekBar { place: Place::Video, ..self }
    }

    pub fn along_edge(self) -> Self {
        SeekBar { place: Place::Edge, ..self }
    }

    pub fn opacity(self, opacity: f32) -> Self {
        SeekBar { opacity, ..self }
    }

    fn total(&self) -> Duration {
        let own = self.clock.duration();
        if own.is_zero() { self.duration } else { own }
    }

    /// Where it can be grabbed.
    fn rail(&self, bounds: Rectangle, window: &Rectangle) -> Rectangle {
        match self.place {
            Place::Edge => {
                let y = if upper(bounds, window) { bounds.y - 5.0 } else { bounds.y + bounds.height - 11.0 };
                Rectangle { y, height: 16.0, ..bounds }
            }
            _ => bounds.shrink([0.0, LABEL_W]),
        }
    }

    /// The panel's own border, coloured as far as the song has played.
    fn draw_edge(&self, renderer: &mut Renderer, bounds: Rectangle, done: f32, active: bool, viewport: &Rectangle) {
        let upper = upper(bounds, viewport);
        let radius = theme::corner_radius().min(bounds.height / 2.0);
        let thick = if active { 5.0 } else { 3.0 };
        let depth = radius.max(thick);
        let y = if upper { bounds.y } else { bounds.y + bounds.height - depth };
        for (part, color) in [(1.0, theme::tint(0.14)), (done, theme::accent())] {
            let color = color.scale_alpha(self.opacity);
            renderer.with_layer(Rectangle { y, width: bounds.width * part, height: depth, ..bounds }, |renderer| {
                renderer.fill_quad(Quad { bounds, border: Border { color, width: thick, radius: radius.into() }, ..Quad::default() }, Color::TRANSPARENT);
            });
        }
        if active {
            let x = bounds.width * done;
            let from_edge = edge_curve(x.min(bounds.width - x), radius, thick / 2.0);
            let y = if upper { bounds.y + from_edge } else { bounds.y + bounds.height - from_edge };
            renderer.with_layer(*viewport, |renderer| knob(renderer, Point::new(bounds.x + x, y), theme::text()));
        }
    }
}

fn upper(bounds: Rectangle, window: &Rectangle) -> bool {
    bounds.center_y() > window.center_y()
}

/// How far below the edge a line `inset` inside a rounded corner lies, `x`
/// from the panel's side.
fn edge_curve(x: f32, radius: f32, inset: f32) -> f32 {
    if x >= radius {
        return inset;
    }
    let (r, side) = (radius - inset, radius - x);
    radius - (r * r - side * side).max(0.0).sqrt()
}

fn knob(renderer: &mut Renderer, at: Point, color: Color) {
    let r = 6.5;
    renderer.fill_quad(
        Quad { bounds: Rectangle { x: at.x - r, y: at.y - r, width: 2.0 * r, height: 2.0 * r }, border: Border { radius: r.into(), ..Border::default() }, ..Quad::default() },
        color,
    );
}

const LABEL_W: f32 = 48.0;

#[derive(Default)]
struct State {
    /// Where the handle is held, 0‥1.
    drag: Option<f32>,
    hovered: bool,
}

pub fn clock_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// How long until the bar looks different: it moved a pixel, or a second went by.
fn until_change(position: Duration, total: Duration, width: f32) -> Duration {
    let second = Duration::from_micros(1_000_000 - position.subsec_micros() as u64);
    let pixel = Duration::from_secs_f32((total.as_secs_f32() / width.max(1.0)).clamp(0.2, 1.0));
    second.min(pixel)
}

impl Widget<Message, Theme, Renderer> for SeekBar {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        let height = if self.place == Place::Edge { Length::Fill } else { Length::Fixed(18.0) };
        Size::new(Length::Fill, height)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let size = self.size();
        layout::Node::new(limits.resolve(size.width, size.height, Size::ZERO))
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _renderer: &Renderer, _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        let state = tree.state.downcast_mut::<State>();
        let rail = self.rail(layout.bounds(), viewport);
        let total = self.total();
        let at = |p: Point| ((p.x - rail.x) / rail.width.max(1.0)).clamp(0.0, 1.0);
        match event {
            Event::Window(window::Event::RedrawRequested(now)) if self.clock.is_playing() && state.drag.is_none() => {
                shell.request_redraw_at(*now + until_change(self.clock.position(), total, rail.width));
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !total.is_zero() => {
                if let Some(p) = cursor.position_over(rail) {
                    state.drag = Some(at(p));
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if state.drag.is_some() {
                    state.drag = Some(at(*position));
                    shell.capture_event();
                    shell.request_redraw();
                }
                let hovered = cursor.is_over(rail);
                if hovered != state.hovered {
                    state.hovered = hovered;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(to) = state.drag.take() {
                    shell.publish(Message::Seek(total.mul_f32(to)));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, viewport: &Rectangle) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let rail = self.rail(bounds, viewport);
        let total = self.total();
        let position = match state.drag {
            Some(f) => total.mul_f32(f),
            None => self.clock.position(),
        };
        let done = if total.is_zero() { 0.0 } else { (position.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0) };
        let active = state.hovered || state.drag.is_some();
        if self.place == Place::Edge {
            return self.draw_edge(renderer, bounds, done, active, viewport);
        }
        let h = if active { 5.0 } else { 4.0 };
        let y = rail.center_y() - h / 2.0;
        let mut bar = |x: f32, w: f32, color: Color| {
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle { x, y, width: w, height: h },
                    border: Border { radius: (h / 2.0).into(), ..Border::default() },
                    ..Quad::default()
                },
                color.scale_alpha(self.opacity),
            );
        };
        let on_video = self.place == Place::Video;
        let (rest, done_color, words) = match (on_video, active) {
            (true, _) => (theme::with_alpha(Color::WHITE, 0.32), Color::WHITE, theme::with_alpha(Color::WHITE, 0.85)),
            (false, true) => (theme::tint(0.18), theme::accent(), theme::subtext()),
            (false, false) => (theme::tint(0.18), theme::text(), theme::subtext()),
        };
        bar(rail.x, rail.width, rest);
        if done > 0.0 {
            bar(rail.x, rail.width * done, done_color);
        }
        if active {
            knob(renderer, Point::new(rail.x + rail.width * done, rail.center_y()), if on_video { Color::WHITE } else { theme::text() });
        }
        let mut label = |content: String, x: f32, align_x| {
            renderer.fill_text(
                text::Text {
                    content,
                    bounds: bounds.size(),
                    size: Pixels(12.0),
                    line_height: text::LineHeight::default(),
                    font: icons::ui(Weight::Normal),
                    align_x,
                    align_y: alignment::Vertical::Center,
                    shaping: text::Shaping::Basic,
                    wrapping: text::Wrapping::None,
                },
                Point::new(x, bounds.center_y()),
                words.scale_alpha(self.opacity),
                *viewport,
            );
        };
        label(clock_text(position), rail.x - 10.0, text::Alignment::Right);
        // A stream or a file that doesn't say how long it is.
        let end = if total.is_zero() && !position.is_zero() { "--:--".into() } else { clock_text(total) };
        label(end, rail.x + rail.width + 10.0, text::Alignment::Left);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(self.rail(layout.bounds(), viewport)) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

impl<'a> From<SeekBar> for Element<'a, Message> {
    fn from(bar: SeekBar) -> Self {
        Element::new(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraws_no_more_often_than_it_changes() {
        // 200 s over 600 px: a pixel every third of a second.
        let d = until_change(Duration::from_millis(10_000), Duration::from_secs(200), 600.0);
        assert!((d.as_secs_f32() - 1.0 / 3.0).abs() < 0.01);
        // The next second comes first.
        assert_eq!(until_change(Duration::from_millis(10_900), Duration::from_secs(200), 600.0), Duration::from_millis(100));
    }

    #[test]
    fn the_line_along_the_edge_follows_the_corner() {
        // Along the straight part it lies on the edge, whatever the corner.
        assert_eq!(edge_curve(300.0, 22.0, 1.5), 1.5);
        assert_eq!(edge_curve(0.0, 0.0, 1.5), 1.5);
        // In the corner it comes up from the side without a jump.
        let curve: Vec<f32> = (0..=22).map(|x| edge_curve(x as f32, 22.0, 1.5)).collect();
        assert_eq!((curve[0], curve[22]), (22.0, 1.5));
        assert!(curve.windows(2).all(|w| w[1] <= w[0]));
        assert!((edge_curve(21.9, 22.0, 1.5) - 1.5).abs() < 0.01);
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(clock_text(Duration::from_secs(65)), "1:05");
        assert_eq!(clock_text(Duration::from_secs(3 * 3600 + 62)), "3:01:02");
    }
}

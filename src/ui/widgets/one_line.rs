//! One line of text that ends in "…" when it doesn't fit. (iced can only
//! wrap text or cut it off mid-letter.)

use std::hash::{DefaultHasher, Hash, Hasher};

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{mouse, renderer};
use iced::font::Weight;
use iced::{alignment, Color, Element, Font, Length, Pixels, Point, Rectangle, Size};

use crate::ui::icons;

pub struct OneLine {
    content: String,
    size: f32,
    font: Font,
    color: Option<Color>,
    width: Length,
}

pub fn one_line(content: impl Into<String>, size: f32) -> OneLine {
    let content = content.into();
    let font = icons::font_for(&content, Weight::Normal);
    OneLine { content, size, font, color: None, width: Length::Shrink }
}

impl OneLine {
    pub fn weight(mut self, weight: Weight) -> Self {
        self.font = icons::font_for(&self.content, weight);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

#[derive(Default)]
struct State<P> {
    key: u64,
    /// All of it, and as much as fits into so much room.
    whole: P,
    cut: Option<(f32, P)>,
}

/// The byte position `at` or the closest one before it that doesn't split a
/// character.
fn floor_char(s: &str, at: usize) -> usize {
    (0..=at.min(s.len())).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0)
}

impl<Message, Theme, Renderer: text::Renderer<Font = Font>> Widget<Message, Theme, Renderer> for OneLine {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();
        let limits = limits.width(self.width);
        let room = limits.max().width;

        let make = |content: &str| {
            Renderer::Paragraph::with_text(text::Text {
                content,
                bounds: Size::INFINITE,
                size: Pixels(self.size),
                line_height: text::LineHeight::Relative(1.35),
                font: self.font,
                align_x: text::Alignment::Default,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Auto,
                wrapping: text::Wrapping::None,
            })
        };
        let mut h = DefaultHasher::new();
        (&self.content, self.size.to_bits(), self.font).hash(&mut h);
        let key = h.finish() | 1;
        if state.key != key {
            *state = State { key, whole: make(&self.content), cut: None };
        }
        if state.whole.min_width() <= room + 0.5 {
            state.cut = None;
        } else if state.cut.as_ref().is_none_or(|(r, _)| *r != room) {
            let keep = room - make("…").min_width();
            let x = if crate::lang::right_to_left(&self.content) { state.whole.min_width() - keep } else { keep };
            let end = Point::new(x, state.whole.min_height() / 2.0);
            let mut cut = floor_char(&self.content, state.whole.hit_test(end).map_or(0, text::Hit::cursor));
            // Without room for even the dots, nothing.
            let mut line = make("");
            while keep >= 0.0 {
                line = make(&format!("{}…", self.content[..cut].trim_end()));
                if cut == 0 || line.min_width() <= room + 0.5 {
                    break;
                }
                cut = floor_char(&self.content, cut - 1);
            }
            state.cut = Some((room, line));
        }
        let line = state.cut.as_ref().map_or(&state.whole, |(_, line)| line);
        let size = Size::new(line.min_width(), state.whole.min_height());
        layout::Node::new(limits.resolve(self.width, Length::Shrink, size))
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, viewport: &Rectangle) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        if let Some(clip) = layout.bounds().intersection(viewport) {
            // The glyphs of some scripts reach past the measured width.
            let clip = clip.expand(iced::Padding::ZERO.right(2));
            let line = state.cut.as_ref().map_or(&state.whole, |(_, line)| line);
            renderer.fill_paragraph(line, layout.position(), self.color.unwrap_or(style.text_color), clip);
        }
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: text::Renderer<Font = Font> + 'a> From<OneLine> for Element<'a, Message, Theme, Renderer> {
    fn from(line: OneLine) -> Self {
        Element::new(line)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cuts_between_characters() {
        let s = "夜空 a";
        for at in 0..=s.len() + 3 {
            assert!(s.is_char_boundary(super::floor_char(s, at)));
        }
        assert_eq!(super::floor_char(s, 4), 3);
    }
}

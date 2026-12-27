//! The lyrics: the line being sung is lit, the rest are dimmed, and the text
//! glides so that line stays in place. Under each line, its pronunciation
//! and its translation; over Japanese and Chinese characters, their
//! readings. Click a line to jump there, scroll to look around (it follows
//! the song again after a few seconds), right-click the line being sung to
//! re-sync lyrics that were timed for another cut of the song.
//!
//! A custom widget rather than a `scrollable`, because following the song
//! needs the exact height of every wrapped line, which only exists after
//! layout, and gliding needs per-frame animation. It reads the playback
//! clock itself and sleeps from one line to the next.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::font::Weight;
use iced::{alignment, mouse, window, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size};

use crate::app::{Menu, Message};
use crate::clock::Clock;
use crate::lyrics::{LyricLine, Ruby};
use crate::ui::{icons, theme};

/// Where the current line sits, as a fraction of the height from the top.
const ANCHOR: f32 = 0.36;
/// Lines fade out over this fraction of the height at the top and bottom.
const EDGE_FADE: f32 = 0.16;
/// Easing rates (per second) for the glide and for a line lighting up.
const GLIDE: f32 = 9.0;
const GLOW: f32 = 10.0;
/// How long a manual scroll holds before the view follows the song again.
const HOLD: Duration = Duration::from_secs(10);
/// Opacity of lines that are not being sung, and of a hovered one.
const DIM: f32 = 0.38;
const HOVER: f32 = 0.7;
/// Readings relative to the lyrics, and the row height that fits them.
const RUBY_SCALE: f32 = 0.5;
/// Pinyin is wider than its character: smaller, syllables stay apart.
const PINYIN_SCALE: f32 = 0.43;
const RUBY_LINE_HEIGHT: f32 = 2.0;
/// Smallest gap kept between two readings that would touch.
const RUBY_GAP: f32 = 4.0;
const PADDING: f32 = 24.0;

/// Shifts readings horizontally so none overlaps its neighbour: each starts
/// at its preferred left edge when it fits, is pushed right past the previous
/// reading otherwise, and the row is pulled back inside the line from the
/// right if it overflows. `items` are (wanted left, width) in text order;
/// returns the left edge of each.
fn place_readings(items: &[(f32, f32)], line_left: f32, line_right: f32) -> Vec<f32> {
    let n = items.len();
    let mut xs = vec![0.0f32; n];
    let mut right = line_left;
    for (i, &(want, width)) in items.iter().enumerate() {
        let x = want.max(right);
        xs[i] = x;
        right = x + width + RUBY_GAP;
    }
    if n > 0 && xs[n - 1] + items[n - 1].1 > line_right {
        let mut left = line_right;
        for i in (0..n).rev() {
            let x = xs[i].min(left - items[i].1).max(line_left);
            xs[i] = x;
            left = x - RUBY_GAP;
        }
    }
    xs
}

pub struct LyricsView<'a> {
    lines: &'a [LyricLine],
    synced: bool,
    clock: Arc<Clock>,
    /// Seconds the lyrics are delayed by (negative = sooner).
    offset: f32,
    lang: Option<&'static str>,
    ruby: Option<&'a [Vec<Ruby>]>,
    below: [Option<&'a [String]>; 2],
    size: f32,
    color: Color,
    centered: bool,
    weight: Weight,
    /// Lines jump to their place instead of gliding there.
    still: bool,
}

impl<'a> LyricsView<'a> {
    pub fn new(lines: &'a [LyricLine], synced: bool, clock: Arc<Clock>, offset: f32, lang: Option<&'static str>) -> Self {
        LyricsView { lines, synced, clock, offset, lang, ruby: None, below: [None, None], size: 22.0, color: theme::text(), centered: false, weight: Weight::Bold, still: false }
    }

    pub fn look(mut self, size: f32, color: Color, centered: bool, weight: Weight) -> Self {
        (self.size, self.color, self.centered, self.weight) = (size, color, centered, weight);
        self
    }

    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// Readings over the characters (ignored unless they match the lines).
    pub fn readings(mut self, ruby: Option<&'a [Vec<Ruby>]>) -> Self {
        self.ruby = ruby.filter(|r| r.len() == self.lines.len());
        self
    }

    /// Pronunciation and translation, a line for each.
    pub fn below(mut self, pronunciation: Option<&'a [String]>, translation: Option<&'a [String]>) -> Self {
        self.below = [pronunciation, translation].map(|b| b.filter(|b| b.len() == self.lines.len()));
        self
    }

    fn align(&self) -> text::Alignment {
        if self.centered {
            text::Alignment::Center
        } else if matches!(self.lang, Some("ar" | "fa" | "ur" | "he" | "yi")) {
            text::Alignment::Right
        } else {
            text::Alignment::Left
        }
    }

    /// Where paragraphs are attached, and how much of their width is to the
    /// left of that.
    fn anchor(&self, bounds: Rectangle) -> (f32, f32) {
        match self.align() {
            text::Alignment::Center => (bounds.center_x(), 0.5),
            text::Alignment::Right => (bounds.x + bounds.width - PADDING, 1.0),
            _ => (bounds.x + PADDING, 0.0),
        }
    }

    /// Screen y of the content before scrolling. Synced lyrics scroll so the
    /// current line's centre lands here; unsynced ones start at the top.
    fn origin(&self, bounds: Rectangle) -> f32 {
        if self.synced { bounds.y + bounds.height * ANCHOR } else { bounds.y + PADDING }
    }

    /// Space between lines: more when each has something under it.
    fn spacing(&self) -> f32 {
        self.size * if self.below.iter().any(Option::is_some) { 0.95 } else { 0.7 }
    }

    fn line_under<P>(&self, state: &State<P>, bounds: Rectangle, cursor: mouse::Cursor) -> Option<usize> {
        if !self.synced {
            return None;
        }
        let y = cursor.position_over(bounds)?.y - self.origin(bounds) + state.scroll;
        let gap = self.spacing() / 2.0;
        (0..state.tops.len()).find(|&i| y >= state.tops[i] - gap && y < state.tops[i] + state.heights[i] + gap)
    }

    /// The song position the lyrics are matched against.
    fn position(&self) -> Duration {
        shift(self.clock.position(), -self.offset)
    }
}

/// iced 0.14 leaves a single right-to-left line at the far end of its box when
/// it has an alignment, out of sight. A box the size of the text brings it back.
fn snug<P: text::Paragraph>(mut p: P, content: &str) -> P {
    if crate::lang::right_to_left(content) {
        p.resize(p.min_bounds());
    }
    p
}

/// One lyric line, laid out.
#[derive(Default)]
struct Laid<P> {
    /// What it was laid out from, to skip redoing it.
    key: u64,
    base: P,
    /// (index of the piece in `base`, its reading).
    readings: Vec<(usize, P)>,
    below: Vec<P>,
}

#[derive(Default)]
struct State<P> {
    lines: Vec<Laid<P>>,
    /// Top and height of each line, relative to the first line.
    tops: Vec<f32>,
    heights: Vec<f32>,
    /// Identifies the lyrics on screen, to start over when the song changes.
    fingerprint: u64,
    /// 0‥1 brightness of each line; eases towards 1 for the current line.
    glow: Vec<f32>,
    /// The lines being sung: one, or several sharing a timestamp.
    active: Option<std::ops::Range<usize>>,
    hovered: Option<usize>,
    scroll: f32,
    target: f32,
    /// While set, the user is looking around and the view does not follow.
    hold_until: Option<Instant>,
    last_frame: Option<Instant>,
}

impl<P> State<P> {
    fn centre_of(&self, line: usize) -> f32 {
        self.tops.get(line).map_or(0.0, |top| top + self.heights[line] / 2.0)
    }

    fn content_height(&self) -> f32 {
        self.tops.last().map_or(0.0, |top| top + self.heights[self.heights.len() - 1])
    }
}

impl<'a, Theme, Renderer> Widget<Message, Theme, Renderer> for LyricsView<'a>
where
    Renderer: text::Renderer<Font = Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let size = limits.resolve(Length::Fill, Length::Fill, Size::ZERO);
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();

        let mut hasher = DefaultHasher::new();
        (self.lines, self.synced).hash(&mut hasher);
        let fingerprint = hasher.finish();
        if fingerprint != state.fingerprint {
            *state = State { fingerprint, ..State::default() };
        }

        let bounds = Size::new((size.width - 2.0 * PADDING).max(1.0), f32::INFINITY);
        let align_x = self.align();
        let font = icons::lyrics(self.lang.unwrap_or(""), self.weight);
        state.lines.resize_with(self.lines.len(), Default::default);
        state.glow.resize(self.lines.len(), 0.0);
        state.tops.clear();
        state.heights.clear();
        let gap = self.size * 0.12;
        let mut y = 0.0;
        for (i, (line, laid)) in self.lines.iter().zip(&mut state.lines).enumerate() {
            let pieces = self.ruby.and_then(|r| r.get(i)).filter(|p| p.iter().any(|x| x.reading.is_some()));
            let content = display_text(line, self.synced);
            let below = self.below.map(|b| b.and_then(|b| b.get(i)).map(String::as_str).filter(|s| !s.is_empty()));

            let mut hasher = DefaultHasher::new();
            (content, pieces, below, bounds.width.to_bits(), self.size.to_bits(), self.centered, font).hash(&mut hasher);
            let key = hasher.finish() | 1;
            if laid.key != key {
                let paragraph = |content: &str, font: Font, scale: f32, bounds: Size, wrapping| {
                    let p = Renderer::Paragraph::with_text(text::Text {
                        content,
                        bounds,
                        size: Pixels(self.size * scale),
                        line_height: text::LineHeight::Relative(if wrapping == text::Wrapping::None { 1.0 } else { 1.3 }),
                        font,
                        align_x: if wrapping == text::Wrapping::None { text::Alignment::Left } else { align_x },
                        align_y: alignment::Vertical::Top,
                        shaping: text::Shaping::Auto,
                        wrapping,
                    });
                    snug(p, content)
                };
                let spans: Vec<text::Span<'_, (), Font>> = match pieces {
                    Some(p) => p.iter().map(|x| text::Span::new(x.text.as_str())).collect(),
                    None => vec![text::Span::new(content)],
                };
                let base = Renderer::Paragraph::with_spans(text::Text {
                    content: &spans[..],
                    bounds,
                    size: Pixels(self.size),
                    // Rows with readings are taller: they sit in the extra
                    // room above the text.
                    line_height: text::LineHeight::Relative(if pieces.is_some() { RUBY_LINE_HEIGHT } else { 1.3 }),
                    font,
                    align_x,
                    align_y: alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::WordOrGlyph,
                });
                laid.base = snug(base, content);
                let small = icons::cjk(self.lang.unwrap_or(""), Weight::Normal);
                let ruby_scale = if self.lang == Some("zh") { PINYIN_SCALE } else { RUBY_SCALE };
                laid.readings = pieces
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(j, piece)| Some((j, paragraph(piece.reading.as_deref()?, small, ruby_scale, Size::INFINITE, text::Wrapping::None))))
                    .collect();
                laid.below = below
                    .into_iter()
                    .flatten()
                    .map(|s| paragraph(s, icons::font_for(s, Weight::Medium), 0.68, bounds, text::Wrapping::WordOrGlyph))
                    .collect();
                laid.key = key;
            }
            let height = laid.base.min_bounds().height + laid.below.iter().map(|p| p.min_bounds().height + gap).sum::<f32>();
            state.tops.push(y);
            state.heights.push(height);
            y += height + self.spacing();
        }
        layout::Node::new(size)
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _renderer: &Renderer, _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, _viewport: &Rectangle) {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();
        let bounds = layout.bounds();

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let now = *now;
                let first_frame = state.last_frame.is_none();
                let dt = state.last_frame.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.05));
                state.last_frame = Some(now);

                if state.hold_until.is_some_and(|t| now >= t) {
                    state.hold_until = None;
                }
                let position = self.position();
                if self.synced {
                    state.active = active_lines(self.lines, position);
                    if state.hold_until.is_none() {
                        state.target = match &state.active {
                            Some(r) => (state.centre_of(r.start) + state.centre_of(r.end - 1)) / 2.0,
                            None => state.centre_of(0),
                        };
                    }
                }
                if first_frame {
                    // A new song, or the panel just opened: start in place
                    // rather than gliding in from the top.
                    state.scroll = state.target;
                }

                let at_once = if self.still { 1000.0 } else { 1.0 };
                let mut moving = ease(&mut state.scroll, state.target, GLIDE * at_once, dt, 0.5);
                for (i, glow) in state.glow.iter_mut().enumerate() {
                    let want = if state.active.as_ref().is_some_and(|r| r.contains(&i)) { 1.0 } else { 0.0 };
                    moving |= ease(glow, want, GLOW * at_once, dt, 0.01);
                }
                state.hovered = self.line_under(state, bounds, cursor);

                if moving {
                    shell.request_redraw();
                    return;
                }
                // Asleep until the next line, or until the view goes back.
                if let Some(t) = state.hold_until {
                    shell.request_redraw_at(t);
                }
                if self.synced && self.clock.is_playing() {
                    if let Some(next) = self.lines.iter().map(|l| l.time).find(|t| *t > position) {
                        shell.request_redraw_at(now + next - position + Duration::from_millis(5));
                    }
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * 60.0,
                    mouse::ScrollDelta::Pixels { y, .. } => *y,
                };
                let max = if self.synced { state.content_height() } else { (state.content_height() + 2.0 * PADDING - bounds.height).max(0.0) };
                state.target = (state.target - dy).clamp(0.0, max);
                if self.synced {
                    state.hold_until = Some(Instant::now() + HOLD);
                }
                shell.request_redraw();
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let hovered = self.line_under(state, bounds, cursor);
                if hovered != state.hovered {
                    state.hovered = hovered;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(button @ (mouse::Button::Left | mouse::Button::Right))) => {
                let Some(i) = self.line_under(state, bounds, cursor) else { return };
                shell.publish(match button {
                    mouse::Button::Left => Message::Seek(shift(self.lines[i].time, self.offset)),
                    _ => Message::OpenMenu(Menu::Words { line: i, heard: self.clock.position() }),
                });
                state.hold_until = None;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, viewport: &Rectangle) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else { return };
        let origin = self.origin(bounds);
        let fade = bounds.height * EDGE_FADE;
        let (anchor, left_part) = self.anchor(bounds);
        let gap = self.size * 0.12;

        for (i, laid) in state.lines.iter().enumerate() {
            let (Some(&top), Some(&height)) = (state.tops.get(i), state.heights.get(i)) else { break };
            let y = origin + top - state.scroll;
            if y + height < bounds.y || y > bounds.y + bounds.height {
                continue;
            }
            let alpha = if self.synced {
                let rest = if state.hovered == Some(i) { HOVER } else { DIM };
                let glow = state.glow.get(i).copied().unwrap_or(0.0);
                let centre = y + height / 2.0;
                let edge = (centre - bounds.y).min(bounds.y + bounds.height - centre);
                (rest + (1.0 - rest) * glow) * (edge / fade).clamp(0.0, 1.0)
            } else {
                0.92
            };
            if alpha <= 0.01 {
                continue;
            }
            let color = theme::with_alpha(self.color, alpha);
            let left_of = |p: &Renderer::Paragraph| anchor - p.min_bounds().width * left_part;
            let left = left_of(&laid.base);
            renderer.fill_paragraph(&laid.base, Point::new(left, y), color, clip);

            // Each reading centred over its characters, just above them;
            // readings that would overlap a neighbour are shifted apart.
            let placed: Vec<(f32, f32, f32, &Renderer::Paragraph)> = laid
                .readings
                .iter()
                .filter_map(|(piece, reading)| {
                    let under = laid.base.span_bounds(*piece).into_iter().next()?;
                    let size = reading.min_bounds();
                    let glyph_top = under.y + (under.height - self.size) / 2.0;
                    Some((left + under.x + (under.width - size.width) / 2.0, y + glyph_top - size.height, size.width, reading))
                })
                .collect();
            for row in placed.chunk_by(|a, b| (a.1 - b.1).abs() < 1.0) {
                let items: Vec<(f32, f32)> = row.iter().map(|r| (r.0, r.2)).collect();
                let (from, to) = (bounds.x + PADDING / 2.0, bounds.x + bounds.width - PADDING / 2.0);
                for (r, x) in row.iter().zip(place_readings(&items, from, to)) {
                    renderer.fill_paragraph(r.3, Point::new(x, r.1), color, clip);
                }
            }

            let mut y = y + laid.base.min_bounds().height + gap;
            for p in &laid.below {
                renderer.fill_paragraph(p, Point::new(left_of(p), y), theme::with_alpha(self.color, alpha * 0.72), clip);
                y += p.min_bounds().height + gap;
            }
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        if self.line_under(state, layout.bounds(), cursor).is_some() { mouse::Interaction::Pointer } else { mouse::Interaction::None }
    }
}

impl<'a, Theme: 'a, Renderer: text::Renderer<Font = Font> + 'a> From<LyricsView<'a>> for Element<'a, Message, Theme, Renderer> {
    fn from(view: LyricsView<'a>) -> Self {
        Element::new(view)
    }
}

/// The line being sung at `position`: the last one that has started.
fn active_line(lines: &[LyricLine], position: Duration) -> Option<usize> {
    lines.partition_point(|l| l.time <= position).checked_sub(1)
}

/// The active line together with any lines sharing its timestamp. Some
/// uploads put a translation (or a romaji line) right before or after each
/// sung line at the same time; lighting only the last of them would light
/// the translation for some songs and the words for others.
fn active_lines(lines: &[LyricLine], position: Duration) -> Option<std::ops::Range<usize>> {
    let last = active_line(lines, position)?;
    let time = lines[last].time;
    let first = lines[..last].iter().rposition(|l| l.time != time).map_or(0, |i| i + 1);
    Some(first..last + 1)
}

/// `t` moved by `secs`, stopping at zero.
fn shift(t: Duration, secs: f32) -> Duration {
    Duration::from_secs_f64((t.as_secs_f64() + secs as f64).max(0.0))
}

fn display_text(line: &LyricLine, synced: bool) -> &str {
    match line.text.as_str() {
        // An empty timed line marks an instrumental break.
        "" if synced => "♪",
        // A blank line between stanzas still needs height.
        "" => " ",
        text => text,
    }
}

/// Moves `value` towards `target` with exponential smoothing.
/// Returns whether it is still on its way.
fn ease(value: &mut f32, target: f32, rate: f32, dt: f32, epsilon: f32) -> bool {
    *value += (target - *value) * (1.0 - (-rate * dt).exp());
    if (target - *value).abs() <= epsilon {
        *value = target;
        false
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(secs: u64) -> LyricLine {
        LyricLine { time: Duration::from_secs(secs), text: String::new() }
    }

    #[test]
    fn active_line_is_the_last_one_started() {
        let lines = [line(5), line(10), line(10), line(20)];
        assert_eq!(active_line(&lines, Duration::from_secs(0)), None);
        assert_eq!(active_line(&lines, Duration::from_secs(5)), Some(0));
        assert_eq!(active_line(&lines, Duration::from_millis(9_999)), Some(0));
        assert_eq!(active_line(&lines, Duration::from_secs(10)), Some(2));
        assert_eq!(active_line(&lines, Duration::from_secs(99)), Some(3));
        assert_eq!(active_line(&[], Duration::from_secs(1)), None);
        // Lines sharing a timestamp light up together.
        assert_eq!(active_lines(&lines, Duration::from_secs(12)), Some(1..3));
        assert_eq!(active_lines(&lines, Duration::from_secs(6)), Some(0..1));
        assert_eq!(active_lines(&lines, Duration::from_secs(0)), None);
    }

    #[test]
    fn offset_shifts_and_clamps_at_zero() {
        let s = Duration::from_secs;
        assert_eq!(shift(s(10), 2.5), Duration::from_millis(12_500));
        assert_eq!(shift(s(10), -2.5), Duration::from_millis(7_500));
        assert_eq!(shift(s(1), -5.0), Duration::ZERO);
        // Lyrics delayed by 12 s: at 0:20 the line timed 0:08 is the one sung.
        let lines = [line(5), line(8), line(15)];
        assert_eq!(active_line(&lines, shift(s(20), -12.0)), Some(1));
    }

    #[test]
    fn readings_never_overlap() {
        // Two readings that would touch are pushed apart.
        assert_eq!(place_readings(&[(10.0, 20.0), (20.0, 20.0)], 0.0, 200.0), vec![10.0, 30.0 + RUBY_GAP]);
        // Readings with room around them stay centred over their kanji.
        assert_eq!(place_readings(&[(0.0, 10.0), (50.0, 10.0)], 0.0, 200.0), vec![0.0, 50.0]);
        // A row running past the right edge is pulled back inside it.
        let xs = place_readings(&[(80.0, 20.0), (90.0, 20.0)], 0.0, 100.0);
        assert_eq!(xs, vec![60.0 - RUBY_GAP, 80.0]);
        assert!(xs[0] + 20.0 + RUBY_GAP <= xs[1]);
        // One reading sticking out at the right is clamped to the line.
        assert_eq!(place_readings(&[(95.0, 20.0)], 0.0, 100.0), vec![80.0]);
        assert!(place_readings(&[], 0.0, 100.0).is_empty());
    }

    #[test]
    fn easing_settles_on_target() {
        let mut v = 0.0;
        let mut frames = 0;
        while ease(&mut v, 100.0, GLIDE, 1.0 / 60.0, 0.5) {
            frames += 1;
            assert!(frames < 120, "should settle within two seconds");
        }
        assert_eq!(v, 100.0);
    }

    /// Left edge and width of every character of a line.
    fn glyphs(content: &str, lang: &str, align_x: text::Alignment) -> Vec<(f32, f32)> {
        let laid = <iced::advanced::graphics::text::Paragraph as text::Paragraph>::with_text(text::Text {
            content,
            bounds: Size::new(400.0, f32::INFINITY),
            size: Pixels(20.0),
            line_height: text::LineHeight::Relative(1.0),
            font: icons::cjk(lang, Weight::Bold),
            align_x,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::WordOrGlyph,
        });
        snug(laid, content).buffer().layout_runs().flat_map(|r| r.glyphs.iter().map(|g| (g.x, g.w))).collect()
    }

    /// See `[patch.crates-io]` in Cargo.toml.
    #[test]
    fn every_character_takes_up_room() {
        for word in ["大胆不敵に", "胸", "背", "胃", "胡", "胜"] {
            let glyphs = glyphs(word, "ja", text::Alignment::Left);
            assert!(!glyphs.is_empty() && glyphs.iter().all(|(_, w)| *w > 0.0), "{word}: {glyphs:?}");
        }
    }

    #[test]
    fn right_to_left_lines_stay_in_view() {
        for align in [text::Alignment::Left, text::Alignment::Center, text::Alignment::Right] {
            let glyphs = glyphs("שיר חדש", "he", align);
            assert!(!glyphs.is_empty() && glyphs.iter().all(|(x, w)| *x > -1.0 && x + w < 150.0), "{glyphs:?}");
        }
    }
}

//! The window's parts: the sidebar, the page and the side panel, with the
//! search bar above them and the player bar over or under it all; or Now
//! Playing instead of the library. Where each goes follows from an
//! [`Arrangement`], also halfway between two.
//!
//! See-through panels crossing each other would be a mess, so what changes
//! sides leaves at one edge while it comes in at the other.

use iced::{Element, Fill, Point, Rectangle, Size};

use super::placed::{Place, Placed};
use crate::app::Message;
use crate::ui::glide::Arrangement;
use crate::ui::theme::GAP;

const TOP_BAR: f32 = 40.0;

pub struct Panes<'a> {
    pub sidebar: Element<'a, Message>,
    /// The gap beside it, for dragging it wider or narrower.
    pub sidebar_handle: Element<'a, Message>,
    pub page: Element<'a, Message>,
    pub panel_handle: Element<'a, Message>,
    pub panel: Element<'a, Message>,
    pub top_bar: Element<'a, Message>,
    pub player_bar: Element<'a, Message>,
    pub now_playing: Element<'a, Message>,
}

impl<'a> Panes<'a> {
    /// `panel_width`: beside the page, or none to cover it. While `moving`,
    /// every part keeps strictly to its place. `full`: only Now Playing.
    pub fn arranged(self, at: Arrangement, panel_width: Option<f32>, moving: bool, full: bool) -> Element<'a, Message> {
        let Panes { sidebar, sidebar_handle, page, panel_handle, panel, top_bar, player_bar, now_playing } = self;
        // The search bar comes first: a click that another part takes for
        // itself has to reach it too, for it to let go of the keyboard.
        let parts = vec![top_bar, sidebar, sidebar_handle, page, panel_handle, panel, player_bar, now_playing];
        let places = move |window| {
            let mut places = places(&at, panel_width, moving, window);
            if full {
                places.iter_mut().for_each(|p| *p = Place::hidden(p.at));
                places[7] = Place { at: Rectangle::with_size(window), ..Place::default() };
            }
            places
        };
        Placed::new(parts, Fill, places).into()
    }
}

fn places(at: &Arrangement, panel_width: Option<f32>, moving: bool, window: Size) -> Vec<Place> {
    // Whole pixels: text between two of them would be drawn anew each time.
    let area = |left: f32, top: f32, right: f32, bottom: f32| {
        let (from, to) = (Point::new(left.round(), top.round()), Point::new(right.round(), bottom.round()));
        Rectangle::new(from, Size::new((to.x - from.x).max(0.0), (to.y - from.y).max(0.0)))
    };
    let bar = at.bar_height();
    // Everything goes down as far as the bar comes in at the top.
    let down = at.bar_top * (bar + GAP);
    // The library leaves at the top, and Now Playing comes in from below.
    let height = window.height - GAP - bar;
    let up = (at.now_playing * height).round();
    let top = 2.0 * GAP + TOP_BAR + down - up;
    let bottom = height - GAP + down - up;
    let left = GAP + at.sidebar * (at.sidebar_width + GAP);
    let right = window.width - GAP;

    // Without room for both, the panel pushes the whole page aside.
    let (width, side) = match panel_width {
        Some(w) => (w, at.panel_left),
        None => (right - left, 0.0),
    };
    let step = width + GAP;
    let (from_right, from_left) = (at.panel * (1.0 - side) * step, at.panel * side * step);
    let page = match panel_width {
        Some(_) => area(left + from_left, top, right - from_right, bottom),
        None => area(left - from_right, top, right - from_right, bottom),
    };
    let on_right = area(right + step - width - from_right, top, right + step - from_right, bottom);
    let on_left = area(left - step + from_left, top, left - GAP + from_left, bottom);
    let (panel, other_side) = if side < 0.5 { (on_right, on_left) } else { (on_left, on_right) };
    let handle = if side < 0.5 { page.x + page.width } else { page.x - GAP };

    let at_bottom = area(GAP, height + down, right, height + down + bar);
    let at_top = area(GAP, down - bar, right, down);
    let (player, other_end) = if at.bar_top < 0.5 { (at_bottom, at_top) } else { (at_top, at_bottom) };

    let rest = Some(area(0.0, down, window.width, height + down));
    // Page and panel come out from behind the sidebar's edge.
    let beside = area(left - GAP, down, window.width, height + down);
    let place = |at: Rectangle, within: Option<Rectangle>| match within.and_then(|w| at.intersection(&w)) {
        Some(_) => Place { at, within: within.filter(|_| moving), again: None },
        None => Place::hidden(at),
    };
    let mut places = vec![
        place(area(GAP, GAP + down - up, right, GAP + down - up + TOP_BAR), rest),
        place(area(left - GAP - at.sidebar_width, top, left - GAP, bottom), rest),
        place(area(left - GAP, top, left, bottom), rest),
        place(page, page.intersection(&beside)),
        place(area(handle, top, handle + GAP, bottom), rest),
        place(panel, Some(beside)),
        place(player, Some(Rectangle::with_size(window))),
        place(area(GAP, GAP + down - up + height, right, height - GAP + down - up + height), rest),
    ];
    let halfway = |x: f32| x > 0.0 && x < 1.0;
    places[5].again = halfway(side).then(|| other_side.position() - panel.position());
    places[6].again = halfway(at.bar_top).then(|| other_end.position() - player.position());
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: usize = 0;
    const SIDEBAR: usize = 1;
    const PAGE: usize = 3;
    const PANEL: usize = 5;
    const PLAYER_BAR: usize = 6;
    const NOW_PLAYING: usize = 7;
    const WINDOW: Size = Size::new(1912.0, 1048.0);
    const REST: Arrangement = Arrangement { sidebar: 1.0, sidebar_width: 232.0, panel: 1.0, panel_width: 459.0, panel_left: 0.0, bar_top: 0.0, edge: 0.0, now_playing: 0.0, now_panel: 1.0 };

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle { x, y, width, height }
    }

    #[test]
    fn at_rest_everything_is_in_its_place() {
        let rest = |at: &Arrangement, panel, window| -> Vec<Rectangle> {
            let places = places(at, panel, false, window);
            assert!(places.iter().all(|p| p.within.is_none() == p.is_seen() && p.again.is_none()));
            places.into_iter().map(|p| if p.is_seen() { p.at } else { Rectangle::default() }).collect()
        };
        let p = rest(&REST, Some(459.0), WINDOW);
        assert_eq!(p[SIDEBAR], rect(8.0, 56.0, 232.0, 888.0));
        assert_eq!(p[PAGE], rect(248.0, 56.0, 1189.0, 888.0));
        assert_eq!(p[PANEL], rect(1445.0, 56.0, 459.0, 888.0));
        assert_eq!(p[TOP], rect(8.0, 8.0, 1896.0, 40.0));
        assert_eq!(p[PLAYER_BAR], rect(8.0, 952.0, 1896.0, 88.0));
        assert_eq!(p[NOW_PLAYING].width, 0.0);

        let p = rest(&Arrangement { now_playing: 1.0, ..REST }, Some(459.0), WINDOW);
        assert_eq!(p[NOW_PLAYING], rect(8.0, 8.0, 1896.0, 936.0));
        assert_eq!(p[PLAYER_BAR], rect(8.0, 952.0, 1896.0, 88.0));
        assert!(p[..PLAYER_BAR].iter().all(|p| p.width == 0.0));

        let p = rest(&Arrangement { panel_left: 1.0, bar_top: 1.0, edge: 1.0, ..REST }, Some(459.0), WINDOW);
        assert_eq!(p[PLAYER_BAR], rect(8.0, 8.0, 1896.0, 72.0));
        assert_eq!(p[TOP], rect(8.0, 88.0, 1896.0, 40.0));
        assert_eq!(p[SIDEBAR], rect(8.0, 136.0, 232.0, 904.0));
        assert_eq!(p[PANEL], rect(248.0, 136.0, 459.0, 904.0));
        assert_eq!(p[PAGE], rect(715.0, 136.0, 1189.0, 904.0));

        // Hidden and closed: the page has it all.
        let p = rest(&Arrangement { sidebar: 0.0, panel: 0.0, ..REST }, Some(459.0), WINDOW);
        assert_eq!(p[PAGE], rect(8.0, 56.0, 1896.0, 888.0));
        assert_eq!((p[SIDEBAR].width, p[PANEL].width), (0.0, 0.0));

        // Too narrow for both: the panel is where the page was.
        let narrow = Size::new(700.0, 600.0);
        let icons = Arrangement { sidebar_width: 60.0, ..REST };
        let p = rest(&icons, None, narrow);
        assert_eq!(p[PANEL], rest(&Arrangement { panel: 0.0, ..icons }, None, narrow)[PAGE]);
        assert_eq!(p[PAGE].width, 0.0);
    }

    /// Everything that is drawn, copies included.
    fn drawn(at: &Arrangement, panel: Option<f32>) -> Vec<Rectangle> {
        let parts = places(at, panel, true, WINDOW).into_iter().enumerate().filter(|(i, _)| ![2, 4].contains(i)).map(|(_, p)| p);
        parts.flat_map(|p| [Some(p.at), p.again.map(|by| p.at + by)].into_iter().flatten().filter_map(move |r| r.intersection(&p.within?))).collect()
    }

    #[test]
    fn nothing_ever_covers_anything_else() {
        let steps = [0.0, 0.13, 0.5, 0.77, 1.0];
        for i in 0..5usize.pow(6) {
            let s = |n: u32| steps[i / 5usize.pow(n) % 5];
            let at = Arrangement { sidebar: s(0), panel: s(1), panel_left: s(2), bar_top: s(3), edge: s(4), now_playing: s(5), ..REST };
            for panel in [Some(459.0), None] {
                let all = drawn(&at, panel);
                for (n, a) in all.iter().enumerate() {
                    assert!(all[n + 1..].iter().all(|b| a.intersection(b).is_none()), "{at:?} {panel:?}: {all:?}");
                }
            }
        }
    }

    #[test]
    fn nothing_jumps_on_the_way() {
        let ends = [
            Arrangement { sidebar: 0.0, ..REST },
            Arrangement { sidebar_width: 60.0, ..REST },
            Arrangement { panel: 0.0, ..REST },
            Arrangement { panel_left: 1.0, ..REST },
            Arrangement { bar_top: 1.0, ..REST },
            Arrangement { edge: 1.0, ..REST },
            Arrangement { now_playing: 1.0, ..REST },
        ];
        for end in ends {
            // What is on the screen, a hundredth of the way at a time.
            let covered = |t: f32| -> Vec<bool> {
                let mix = |a: f32, b: f32| a + (b - a) * t;
                let at = Arrangement {
                    sidebar: mix(REST.sidebar, end.sidebar),
                    sidebar_width: mix(REST.sidebar_width, end.sidebar_width),
                    panel: mix(REST.panel, end.panel),
                    panel_left: mix(REST.panel_left, end.panel_left),
                    bar_top: mix(REST.bar_top, end.bar_top),
                    edge: mix(REST.edge, end.edge),
                    now_playing: mix(REST.now_playing, end.now_playing),
                    ..REST
                };
                let all = drawn(&at, Some(459.0));
                (0..105 * 192).map(|i| Point::new((i % 192) as f32 * 10.0, (i / 192) as f32 * 10.0)).map(|p| all.iter().any(|r| r.contains(p))).collect()
            };
            let mut last = covered(0.0);
            for step in 1..=100 {
                let now = covered(step as f32 / 100.0);
                let changed = now.iter().zip(&last).filter(|(a, b)| a != b).count();
                // (Where all of it moves, all the gaps go by.)
                let limit = now.len() / if end.now_playing > 0.0 { 20 } else { 50 };
                assert!(changed < limit, "{end:?} at {step}%: {changed} of {}", now.len());
                last = now;
            }
        }
    }
}

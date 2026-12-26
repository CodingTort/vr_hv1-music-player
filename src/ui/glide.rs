//! How the window's parts lie, and how that changes: not at once, but
//! gliding through everything in between.

use std::time::{Duration, Instant};

const TIME: Duration = Duration::from_millis(320);

/// Which parts there are and where, as numbers that can be halfway.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Arrangement {
    /// 0 hidden, 1 shown.
    pub sidebar: f32,
    pub sidebar_width: f32,
    /// The side panel: 0 closed, 1 open.
    pub panel: f32,
    pub panel_width: f32,
    /// 0 on the right of the page, 1 on its left.
    pub panel_left: f32,
    /// The player bar: 0 at the bottom, 1 at the top.
    pub bar_top: f32,
    /// The song's progress: 0 under the buttons, 1 along the bar's edge.
    pub edge: f32,
    /// The Now Playing page: 0 away, 1 there instead of the library, which is
    /// the sidebar, the page and the side panel.
    pub now_playing: f32,
    /// Its own side panel: 0 closed, 1 open.
    pub now_panel: f32,
}

impl Arrangement {
    /// The bar is lower without a line under the buttons.
    pub fn bar_height(&self) -> f32 {
        88.0 - 16.0 * self.edge
    }

    fn between(a: &Self, b: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| if t >= 1.0 { b } else { a + (b - a) * t };
        Arrangement {
            sidebar: mix(a.sidebar, b.sidebar),
            sidebar_width: mix(a.sidebar_width, b.sidebar_width),
            panel: mix(a.panel, b.panel),
            panel_width: mix(a.panel_width, b.panel_width),
            panel_left: mix(a.panel_left, b.panel_left),
            bar_top: mix(a.bar_top, b.bar_top),
            edge: mix(a.edge, b.edge),
            now_playing: mix(a.now_playing, b.now_playing),
            now_panel: mix(a.now_panel, b.now_panel),
        }
    }

    /// The same, but with the library as in the `other`.
    fn with_library_of(self, other: &Self) -> Self {
        Arrangement { bar_top: self.bar_top, edge: self.edge, now_playing: self.now_playing, now_panel: self.now_panel, ..*other }
    }
}

pub struct Glide {
    from: Arrangement,
    pub to: Arrangement,
    since: Option<Instant>,
    done: f32,
    /// What to draw.
    pub now: Arrangement,
}

impl Glide {
    pub fn new(at: Arrangement) -> Self {
        Glide { from: at, to: at, since: None, done: 1.0, now: at }
    }

    pub fn is_moving(&self) -> bool {
        self.since.is_some()
    }

    /// Where it came from, and how much of the way is done (1: all).
    pub fn progress(&self) -> (&Arrangement, f32) {
        (&self.from, if self.is_moving() { self.done } else { 1.0 })
    }

    /// Brings `now` up to `time`, on the way to `to`, or there at once.
    /// Whether that is a new way.
    pub fn follow(&mut self, mut to: Arrangement, at_once: bool, time: Instant) -> bool {
        self.advance(time);
        // What can't be seen has no place to glide from or to.
        if self.now.now_playing == 1.0 {
            self.now = self.now.with_library_of(&to);
        } else if to.now_playing == 1.0 {
            to = to.with_library_of(&self.to);
        }
        if self.now.now_playing == 0.0 {
            self.now.now_panel = to.now_panel;
        }
        if self.now.sidebar == 0.0 {
            self.now.sidebar_width = to.sidebar_width;
        } else if to.sidebar == 0.0 {
            to.sidebar_width = self.to.sidebar_width;
        }
        if self.now.panel == 0.0 {
            (self.now.panel_width, self.now.panel_left) = (to.panel_width, to.panel_left);
        }
        if at_once || to == self.now {
            *self = Glide::new(to);
        } else if to != self.to {
            (self.from, self.to, self.since, self.done) = (self.now, to, Some(time), 0.0);
            return true;
        }
        false
    }

    fn advance(&mut self, time: Instant) {
        let Some(since) = self.since else { return };
        let t = time.saturating_duration_since(since).as_secs_f32() / TIME.as_secs_f32();
        // Off quickly, then slower and slower.
        self.done = 1.0 - (1.0 - t.min(1.0)).powi(3);
        self.now = Arrangement::between(&self.from, &self.to, self.done);
        if t >= 1.0 {
            self.since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: Arrangement = Arrangement { sidebar: 1.0, sidebar_width: 232.0, panel: 1.0, panel_width: 400.0, panel_left: 0.0, bar_top: 0.0, edge: 0.0, now_playing: 0.0, now_panel: 1.0 };

    #[test]
    fn glides_there_and_stops() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let top = Arrangement { bar_top: 1.0, ..REST };
        let mut g = Glide::new(REST);
        g.follow(REST, false, at(0));
        assert!(!g.is_moving());
        let mut last = 0.0;
        for ms in (0..320).step_by(16) {
            g.follow(top, false, at(ms));
            assert!(g.is_moving() && g.now.bar_top >= last && g.now.bar_top < 1.0);
            last = g.now.bar_top;
        }
        g.follow(top, false, at(320));
        assert!(!g.is_moving() && g.now == top);
    }

    #[test]
    fn turns_round_from_where_it_is() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let icons = Arrangement { sidebar_width: 60.0, ..REST };
        let mut g = Glide::new(REST);
        g.follow(icons, false, at(0));
        g.follow(icons, false, at(100));
        let halfway = g.now;
        assert!(halfway.sidebar_width > 60.0 && halfway.sidebar_width < 232.0);
        g.follow(REST, false, at(100));
        assert_eq!(g.now, halfway);
        g.follow(REST, false, at(420));
        assert!(!g.is_moving() && g.now == REST);
        // While a border is dragged it stays under the pointer.
        g.follow(Arrangement { sidebar_width: 300.0, ..REST }, true, at(500));
        assert!(!g.is_moving() && g.now.sidebar_width == 300.0);
    }

    #[test]
    fn what_was_out_of_sight_comes_in_as_it_will_be() {
        let now = Instant::now();
        let away = Arrangement { sidebar: 0.0, panel: 0.0, ..REST };
        let mut g = Glide::new(away);
        g.follow(Arrangement { sidebar_width: 60.0, panel_left: 1.0, panel_width: 300.0, ..REST }, false, now);
        assert_eq!((g.now.sidebar, g.now.sidebar_width, g.now.panel, g.now.panel_left, g.now.panel_width), (0.0, 60.0, 0.0, 1.0, 300.0));
        // The icons leave as icons.
        let mut g = Glide::new(Arrangement { sidebar_width: 60.0, ..REST });
        g.follow(away, false, now);
        g.follow(away, false, now + Duration::from_millis(100));
        assert_eq!(g.now.sidebar_width, 60.0);
    }

    #[test]
    fn the_library_leaves_and_comes_back_as_a_whole() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        // Now Playing opens the side panel, but not that of the library on its way out.
        let library = Arrangement { panel: 0.0, now_panel: 0.0, ..REST };
        let now_playing = Arrangement { now_playing: 1.0, now_panel: 1.0, ..REST };
        let mut g = Glide::new(library);
        g.follow(now_playing, false, at(0));
        assert_eq!((g.now.panel, g.now.now_panel), (0.0, 1.0));
        g.follow(now_playing, false, at(100));
        assert!(g.is_moving() && g.now.now_playing > 0.0);
        assert_eq!((g.now.panel, g.to.panel, g.now.now_panel), (0.0, 0.0, 1.0));
        g.follow(now_playing, false, at(320));
        assert!(!g.is_moving() && g.now == now_playing);
        // Closed there, it glides; the library's is simply gone.
        let closed = Arrangement { now_playing: 1.0, ..library };
        g.follow(closed, false, at(400));
        g.follow(closed, false, at(500));
        assert!(g.now.now_panel > 0.0 && g.now.now_panel < 1.0 && g.now.panel == 0.0);
        g.follow(closed, false, at(720));
        g.follow(library, false, at(800));
        g.follow(library, false, at(900));
        assert!(g.now.now_playing > 0.0 && g.now.now_playing < 1.0);
        assert_eq!(Arrangement { now_playing: 0.0, ..g.now }, library);
    }
}

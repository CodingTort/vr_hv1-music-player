//! Where playback is right now, readable from any thread.
//!
//! The progress bar, the lyrics and the video read this every time they
//! draw. Following the song this way needs no messages through the app, each
//! of which would rebuild the whole window.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How far the position is carried on between two reports from the audio
/// thread (they come every ~30 ms). If the sound stalls, so does the clock.
const MAX_CARRY: Duration = Duration::from_millis(250);

struct Inner {
    base: Duration,
    at: Instant,
    playing: bool,
    duration: Duration,
    epoch: u64,
}

impl Inner {
    fn now(&self, now: Instant) -> Duration {
        if self.playing {
            self.base + now.saturating_duration_since(self.at).min(MAX_CARRY)
        } else {
            self.base
        }
    }
}

pub struct Clock(Mutex<Inner>);

impl Default for Clock {
    fn default() -> Self {
        Clock(Mutex::new(Inner { base: Duration::ZERO, at: Instant::now(), playing: false, duration: Duration::ZERO, epoch: 0 }))
    }
}

impl Clock {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    /// The position being heard.
    pub fn position(&self) -> Duration {
        self.with(|c| c.now(Instant::now()))
    }

    /// The file's own length; zero while unknown.
    pub fn duration(&self) -> Duration {
        self.with(|c| c.duration)
    }

    pub fn is_playing(&self) -> bool {
        self.with(|c| c.playing)
    }

    /// Changes on every seek and song change, so a follower knows to start over.
    pub fn epoch(&self) -> u64 {
        self.with(|c| c.epoch)
    }

    pub fn start(&self) {
        self.jump(Duration::ZERO);
        self.with(|c| {
            c.playing = true;
            c.duration = Duration::ZERO;
        });
    }

    pub fn jump(&self, to: Duration) {
        self.with(|c| {
            c.base = to;
            c.at = Instant::now();
            c.epoch += 1;
        });
    }

    pub fn set_playing(&self, playing: bool) {
        self.with(|c| {
            let now = Instant::now();
            c.base = c.now(now);
            c.at = now;
            c.playing = playing;
        });
    }

    /// What the audio thread hears for the song or seek `epoch` began. Sound
    /// is handed to the device in blocks, so reports are uneven by a few
    /// milliseconds: small differences are blended in, to keep video smooth.
    pub fn report(&self, epoch: u64, heard: Duration, duration: Duration) {
        self.with(|c| {
            if c.epoch != epoch {
                return; // from before the last seek
            }
            let now = Instant::now();
            let guess = c.now(now).as_secs_f64();
            let off = heard.as_secs_f64() - guess;
            c.base = if c.playing && off.abs() < 0.08 { Duration::from_secs_f64((guess + off * 0.1).max(0.0)) } else { heard };
            c.at = now;
            c.duration = duration;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_reports_and_ignores_stale_ones() {
        let c = Clock::default();
        c.start();
        let song = c.epoch();
        c.report(song, Duration::from_secs(10), Duration::from_secs(200));
        assert!(c.position() >= Duration::from_secs(10) && c.position() < Duration::from_millis(10_200));
        assert_eq!(c.duration(), Duration::from_secs(200));
        c.jump(Duration::from_secs(60));
        // A late report from before the seek must not pull the clock back.
        c.report(song, Duration::from_millis(10_050), Duration::from_secs(200));
        assert!(c.position() >= Duration::from_secs(60));
        assert_ne!(c.epoch(), song);
    }

    #[test]
    fn stands_still_while_paused_and_when_the_sound_stalls() {
        let c = Clock::default();
        c.start();
        c.report(c.epoch(), Duration::from_secs(5), Duration::ZERO);
        c.set_playing(false);
        let held = c.position();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(c.position(), held);
        c.set_playing(true);
        std::thread::sleep(Duration::from_millis(400));
        assert!(c.position() <= held + MAX_CARRY, "no report for 400 ms: the clock waits");
    }
}

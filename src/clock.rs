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
    /// How much of the song the sound device had been handed `at` that time.
    base: Duration,
    at: Instant,
    playing: bool,
    duration: Duration,
    epoch: u64,
    /// Where the song or the last seek started: nothing before it is heard.
    from: Duration,
    /// From being handed over to being heard: the device's queue, the way to
    /// a Bluetooth headset.
    delay: Duration,
    /// Seconds of the song per second.
    speed: f64,
}

impl Inner {
    fn handed_over(&self, now: Instant) -> Duration {
        if self.playing {
            self.base + now.saturating_duration_since(self.at).min(MAX_CARRY).mul_f64(self.speed)
        } else {
            self.base
        }
    }
}

pub struct Clock(Mutex<Inner>);

impl Default for Clock {
    fn default() -> Self {
        Clock(Mutex::new(Inner {
            base: Duration::ZERO,
            at: Instant::now(),
            playing: false,
            duration: Duration::ZERO,
            epoch: 0,
            from: Duration::ZERO,
            delay: Duration::ZERO,
            speed: 1.0,
        }))
    }
}

impl Clock {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    /// The position being heard.
    pub fn position(&self) -> Duration {
        self.with(|c| c.handed_over(Instant::now()).saturating_sub(c.delay.mul_f64(c.speed)).max(c.from))
    }

    pub fn delay(&self) -> Duration {
        self.with(|c| c.delay)
    }

    pub fn set_delay(&self, delay: Duration) {
        self.with(|c| c.delay = delay);
    }

    pub fn set_speed(&self, speed: f32) {
        self.with(|c| c.speed = speed as f64);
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

    /// The next song has begun by itself; its epoch.
    pub fn advance(&self) -> u64 {
        self.jump(Duration::ZERO);
        self.epoch()
    }

    pub fn jump(&self, to: Duration) {
        self.with(|c| {
            c.base = to;
            c.from = to;
            c.at = Instant::now();
            c.epoch += 1;
        });
    }

    pub fn set_playing(&self, playing: bool) {
        self.with(|c| {
            let now = Instant::now();
            c.base = c.handed_over(now);
            c.at = now;
            c.playing = playing;
        });
    }

    /// How much of the song or seek `epoch` began has been handed to the
    /// device. That happens in blocks, so reports are uneven by a few
    /// milliseconds: small differences are blended in, to keep video smooth.
    pub fn report(&self, epoch: u64, handed: Duration, duration: Duration) {
        self.with(|c| {
            if c.epoch != epoch {
                return; // from before the last seek
            }
            let now = Instant::now();
            let guess = c.handed_over(now).as_secs_f64();
            let off = handed.as_secs_f64() - guess;
            c.base = if c.playing && off.abs() < 0.08 { Duration::from_secs_f64((guess + off * 0.1).max(0.0)) } else { handed };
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

    #[test]
    fn tells_what_is_heard_not_what_was_handed_over() {
        let ms = Duration::from_millis;
        let c = Clock::default();
        c.set_delay(ms(200));
        c.start();
        // The song's first moment is on its way: the song hasn't begun yet.
        c.report(c.epoch(), ms(120), Duration::ZERO);
        assert_eq!(c.position(), Duration::ZERO);
        c.report(c.epoch(), ms(10_000), Duration::ZERO);
        assert!(c.position() >= ms(9_800) && c.position() < ms(9_900));
        // A pause and going on again don't move it.
        c.set_playing(false);
        let held = c.position();
        c.set_playing(true);
        assert!(c.position() - held < ms(20));
        // A seek shows at once where it goes, and never less than that.
        c.jump(ms(60_000));
        assert_eq!(c.position(), ms(60_000));
        c.report(c.epoch(), ms(60_050), Duration::ZERO);
        assert_eq!(c.position(), ms(60_000));
        // Backwards too, and while paused.
        c.set_playing(false);
        c.jump(ms(5_000));
        assert_eq!(c.position(), ms(5_000));
    }
}

//! What the sound device plays: the song, the one after it when they overlap,
//! and one that has just been left, with everything done to the sound on the
//! way out. Knows nothing of devices or files, so tests can listen to it.

use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;

use super::dsp::{Equaliser, Limiter, BANDS, RATE};
use super::spectrum::Live;
use super::AudioEvent;
use crate::clock::Clock;

const fn frames(ms: u64) -> u64 {
    ms * RATE as u64 / 1000
}

/// Pausing, skipping and stopping take this long: a cut would click.
const SOFTLY: u64 = frames(180);
/// A jump within the song.
const JUMP: u64 = frames(40);

/// A song's sound on its way from the decoder to the mixer.
pub struct Deck {
    pub path: PathBuf,
    /// Where in the song its sound begins, and how fast it runs.
    pub from: Duration,
    pub speed: f32,
    sound: Mutex<VecDeque<f32>>,
    /// Everything has been decoded.
    ended: AtomicBool,
    duration_ms: AtomicU64,
    /// The gain that makes songs equally loud (as bits of an f32).
    level: AtomicU32,
    failed: Mutex<Option<String>>,
}

impl Deck {
    pub fn new(path: PathBuf, from: Duration, speed: f32) -> Arc<Deck> {
        Arc::new(Deck {
            path,
            from,
            speed,
            sound: Mutex::default(),
            ended: AtomicBool::new(false),
            duration_ms: AtomicU64::new(0),
            level: AtomicU32::new(1.0f32.to_bits()),
            failed: Mutex::default(),
        })
    }

    pub fn set_duration(&self, d: Duration) {
        self.duration_ms.store(d.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.duration_ms.load(Ordering::Relaxed))
    }

    pub fn set_level(&self, level: f32) {
        self.level.store(level.to_bits(), Ordering::Relaxed);
    }

    /// Frames waiting to be played.
    pub fn waiting(&self) -> u64 {
        self.sound.lock().unwrap().len() as u64 / 2
    }

    pub fn add(&self, sound: &[f32]) {
        self.sound.lock().unwrap().extend(sound);
    }

    pub fn end(&self) {
        self.ended.store(true, Ordering::Release);
    }

    pub fn fail(&self, why: String) {
        *self.failed.lock().unwrap() = Some(why);
        self.end();
    }

    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
}

/// A deck that is being played.
struct Voice {
    deck: Arc<Deck>,
    epoch: u64,
    /// Frames handed to the device.
    played: u64,
    level: f32,
    /// Coming or going: how far it is, and how long that takes in all.
    fade: Option<(bool, u64, u64)>,
}

impl Voice {
    fn new(deck: Arc<Deck>, epoch: u64, fade_in: u64) -> Voice {
        let level = f32::from_bits(deck.level.load(Ordering::Relaxed));
        Voice { deck, epoch, played: 0, level, fade: (fade_in > 0).then_some((true, 0, fade_in)) }
    }

    /// Lets it fade out from where it is.
    fn leave(mut self, over: u64) -> Voice {
        let gone = match self.fade {
            // Halfway in, it is halfway out.
            Some((true, at, all)) => over - (over * at / all.max(1)).min(over),
            Some((false, at, all)) => over * at / all.max(1),
            None => 0,
        };
        self.fade = Some((false, gone, over.max(1)));
        self
    }

    fn is_gone(&self) -> bool {
        matches!(self.fade, Some((false, at, all)) if at >= all) || self.deck.has_ended() && self.deck.waiting() == 0
    }

    /// Frames until its end; `None` while it isn't decoded to the end.
    fn left(&self) -> Option<u64> {
        self.deck.has_ended().then(|| self.deck.waiting())
    }

    /// Adds its sound to `out`; how many frames there were.
    fn mix(&mut self, out: &mut [f32]) -> usize {
        let target = f32::from_bits(self.deck.level.load(Ordering::Relaxed));
        let mut sound = self.deck.sound.lock().unwrap();
        let n = (sound.len().min(out.len())) / 2;
        let mut samples = sound.drain(..n * 2);
        for frame in out[..n * 2].chunks_exact_mut(2) {
            // Known late, the right loudness is glided to.
            self.level += (target - self.level) * 0.00003;
            let gain = match &mut self.fade {
                Some((coming, at, all)) => {
                    // Both parts of a crossfade together stay as loud.
                    let part = *at as f32 / *all as f32;
                    *at += 1;
                    let gain = if *coming { (part * FRAC_PI_2).sin() } else { (part.min(1.0) * FRAC_PI_2).cos() };
                    if *coming && *at >= *all {
                        self.fade = None;
                    }
                    gain
                }
                None => 1.0,
            };
            for s in frame {
                *s += samples.next().unwrap_or(0.0) * gain * self.level;
            }
        }
        self.played += n as u64;
        n
    }

    fn position(&self) -> Duration {
        self.deck.from + Duration::from_secs_f64(self.played as f64 / RATE as f64 * self.deck.speed as f64)
    }
}

#[derive(Default)]
struct Voices {
    now: Option<Voice>,
    next: Option<Arc<Deck>>,
    /// Overlap with the next song, in frames.
    overlap: u64,
    leaving: Vec<Voice>,
}

/// The player's half: what is to be heard.
pub struct Mixer {
    voices: Mutex<Voices>,
    paused: AtomicBool,
    /// Frames a pause takes.
    pause_over: AtomicU64,
    /// Nothing is heard: the pause has been reached.
    silent: AtomicBool,
    /// Go to `paused` at once, without fading.
    at_once: AtomicBool,
    volume: AtomicU32,
    equaliser: Mutex<[f32; BANDS]>,
    clock: Arc<Clock>,
    events: UnboundedSender<AudioEvent>,
}

impl Mixer {
    pub fn new(clock: Arc<Clock>, events: UnboundedSender<AudioEvent>) -> Arc<Mixer> {
        Arc::new(Mixer {
            voices: Mutex::default(),
            paused: AtomicBool::new(false),
            pause_over: AtomicU64::new(SOFTLY),
            silent: AtomicBool::new(false),
            at_once: AtomicBool::new(false),
            volume: AtomicU32::new(0.8f32.to_bits()),
            equaliser: Mutex::default(),
            clock,
            events,
        })
    }

    /// Plays this now. `jump`: it is the same song, somewhere else.
    pub fn play(&self, deck: Arc<Deck>, epoch: u64, jump: bool) {
        let mut v = self.voices.lock().unwrap();
        // While paused nothing is heard, so nothing has to fade.
        let silent = self.silent.load(Ordering::SeqCst);
        let over = if silent { 0 } else if jump { JUMP } else { SOFTLY };
        if let Some(old) = v.now.take().filter(|_| over > 0) {
            v.leaving.push(old.leave(over));
        }
        v.now = Some(Voice::new(deck, epoch, if jump { JUMP } else { 0 }));
        if !jump {
            v.next = None;
            // A new song isn't faded in.
            self.at_once.store(silent, Ordering::SeqCst);
            self.resume();
        }
    }

    /// Gets this ready, paused.
    pub fn load(&self, deck: Arc<Deck>, epoch: u64) {
        self.pause(None);
        self.at_once.store(true, Ordering::SeqCst);
        self.voices.lock().unwrap().now = Some(Voice::new(deck, epoch, 0));
    }

    /// The song after this one, or none; overlapping by this much.
    pub fn follow(&self, next: Option<Arc<Deck>>, overlap: Duration) {
        let mut v = self.voices.lock().unwrap();
        v.next = next;
        v.overlap = frames(overlap.as_millis() as u64);
    }

    pub fn stop(&self) {
        let mut v = self.voices.lock().unwrap();
        if let Some(old) = v.now.take().filter(|_| !self.silent.load(Ordering::SeqCst)) {
            v.leaving.push(old.leave(SOFTLY));
        }
        v.next = None;
    }

    pub fn pause(&self, over: Option<Duration>) {
        self.pause_over.store(over.map_or(SOFTLY, |d| frames(d.as_millis() as u64)).max(1), Ordering::Relaxed);
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.pause_over.store(SOFTLY, Ordering::Relaxed);
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_equaliser(&self, db: [f32; BANDS]) {
        *self.equaliser.lock().unwrap() = db;
    }

    /// The song being played has this deck.
    pub fn now(&self) -> Option<Arc<Deck>> {
        self.voices.lock().unwrap().now.as_ref().map(|v| v.deck.clone())
    }

    pub fn next(&self) -> Option<Arc<Deck>> {
        self.voices.lock().unwrap().next.clone()
    }
}

/// The device's half: fills its buffers.
pub struct Playing {
    mixer: Arc<Mixer>,
    live: Arc<Live>,
    equaliser: Equaliser,
    limiter: Limiter,
    volume: Option<f32>,
    /// 1 while playing, 0 while paused, and in between on the way.
    running: f32,
}

impl Playing {
    pub fn new(mixer: Arc<Mixer>, live: Arc<Live>) -> Playing {
        Playing { mixer, live, equaliser: Equaliser::default(), limiter: Limiter::default(), volume: None, running: 1.0 }
    }

    /// The next moment of sound, in stereo.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let paused = self.mixer.paused.load(Ordering::SeqCst);
        if self.mixer.at_once.swap(false, Ordering::SeqCst) {
            self.running = if paused { 0.0 } else { 1.0 };
        }
        let was_silent = self.mixer.silent.swap(paused && self.running == 0.0, Ordering::SeqCst);
        if paused && self.running == 0.0 {
            if !was_silent {
                let _ = self.mixer.events.send(AudioEvent::Silent);
            }
            self.live.hand_over(Instant::now(), out.chunks_exact(2).map(|_| 0.0));
            return;
        }
        self.mix(out);
        // Pausing.
        let step = 1.0 / self.mixer.pause_over.load(Ordering::Relaxed) as f32;
        if paused || self.running < 1.0 {
            for frame in out.chunks_exact_mut(2) {
                self.running = if paused { (self.running - step).max(0.0) } else { (self.running + step).min(1.0) };
                let gain = (self.running * FRAC_PI_2).sin();
                frame.iter_mut().for_each(|s| *s *= gain);
            }
        }
        if let Ok(db) = self.mixer.equaliser.try_lock() {
            self.equaliser.set(*db);
        }
        self.equaliser.run(out);
        self.limiter.run(out);
        self.live.hand_over(Instant::now(), out.chunks_exact(2).map(|c| (c[0] + c[1]) * 0.5));
        // The volume comes last: the slider answers at once.
        let target = f32::from_bits(self.mixer.volume.load(Ordering::Relaxed));
        let mut volume = self.volume.unwrap_or(target);
        for frame in out.chunks_exact_mut(2) {
            volume += (target - volume) * 0.002;
            frame.iter_mut().for_each(|s| *s *= volume);
        }
        self.volume = Some(volume);
    }

    fn mix(&mut self, out: &mut [f32]) {
        let all = out.len() / 2;
        let mut voices = self.mixer.voices.lock().unwrap();
        let v = &mut *voices;
        for old in &mut v.leaving {
            old.mix(out);
        }
        v.leaving.retain(|old| !old.is_gone());
        let mut at = 0;
        while at < all {
            let Some(now) = &mut v.now else { break };
            let left = now.left();
            // Short songs, and what is left after a jump, aren't mostly fade.
            let overlap = left.filter(|_| v.next.is_some()).map_or(0, |l| v.overlap.min((now.played + l) / 4));
            if let Some(left) = left.filter(|l| *l <= overlap) {
                // Time for the next song, exactly here.
                let Some(old) = v.now.take() else { break };
                if let Some(e) = old.deck.failed.lock().unwrap().take() {
                    let _ = self.mixer.events.send(AudioEvent::Failed(e));
                    break;
                }
                let Some(next) = v.next.take() else {
                    let _ = self.mixer.events.send(AudioEvent::TrackEnded);
                    break;
                };
                let _ = self.mixer.events.send(AudioEvent::Advanced(next.path.clone()));
                v.now = Some(Voice::new(next, self.mixer.clock.advance(), left));
                if left > 0 {
                    let mut old = old.leave(left);
                    old.mix(&mut out[at * 2..]);
                    v.leaving.push(old);
                }
                continue;
            }
            let until = left.map_or(all, |l| (at as u64 + l - overlap).min(all as u64) as usize);
            let n = now.mix(&mut out[at * 2..until * 2]);
            at += n;
            if at < until {
                break; // the decoder is behind
            }
        }
        if let Some(now) = &v.now {
            self.mixer.clock.report(now.epoch, now.position(), now.deck.duration());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    fn player() -> (Arc<Mixer>, Playing, Arc<Clock>, UnboundedReceiver<AudioEvent>) {
        let (tx, rx) = unbounded_channel();
        let clock = Arc::new(Clock::default());
        let mixer = Mixer::new(clock.clone(), tx);
        mixer.set_volume(1.0);
        (mixer.clone(), Playing::new(mixer, Arc::new(Live::new(clock.clone()))), clock, rx)
    }

    /// A deck with this sound, decoded to the end.
    fn deck(name: &str, sound: impl Iterator<Item = f32>) -> Arc<Deck> {
        let d = Deck::new(name.into(), Duration::ZERO, 1.0);
        d.add(&sound.flat_map(|s| [s, s]).collect::<Vec<_>>());
        d.end();
        d
    }

    fn listen(p: &mut Playing, frames: usize) -> Vec<f32> {
        let mut out = Vec::new();
        while out.len() < frames {
            // Blocks of an odd size, as devices ask for.
            let mut block = vec![0.0; 2 * 701.min(frames - out.len())];
            p.fill(&mut block);
            out.extend(block.chunks_exact(2).map(|f| f[0]));
        }
        out
    }

    fn sine(range: std::ops::Range<usize>, loud: f32) -> impl Iterator<Item = f32> {
        range.map(move |i| (i as f32 * 0.05).sin() * loud)
    }

    #[test]
    fn songs_that_belong_together_are_joined_without_a_gap() {
        let (mixer, mut p, clock, mut events) = player();
        clock.start();
        mixer.play(deck("one", sine(0..10_000, 0.5)), clock.epoch(), false);
        mixer.follow(Some(deck("two", sine(10_000..20_000, 0.5))), Duration::ZERO);
        let heard = listen(&mut p, 21_000);
        let want: Vec<f32> = sine(0..20_000, 0.5).collect();
        // (5 ms late, from the limiter's look ahead.)
        let start = heard.iter().position(|s| *s != 0.0).unwrap() - 1;
        for (i, w) in want.iter().enumerate() {
            assert!((heard[start + i] - w).abs() < 1e-4, "sample {i}: {} instead of {w}", heard[start + i]);
        }
        assert!(matches!(events.try_recv(), Ok(AudioEvent::Advanced(p)) if p == std::path::Path::new("two")));
        // The clock went over to the second song when it began.
        assert!(matches!(events.try_recv(), Ok(AudioEvent::TrackEnded)));
        assert!(mixer.now().is_none());
        assert!(events.try_recv().is_err(), "said once");
    }

    #[test]
    fn a_crossfade_starts_in_time_and_stays_as_loud() {
        let (mixer, mut p, clock, mut events) = player();
        let mut noise = 1u32;
        let mut hiss = move || {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            (noise >> 16) as f32 / 65536.0 - 0.5
        };
        clock.start();
        let first = clock.epoch();
        mixer.play(deck("one", (0..RATE as usize * 8).map(|_| hiss()).collect::<Vec<_>>().into_iter()), first, false);
        let mut other = 77u32;
        let second = (0..RATE as usize * 8).map(|_| {
            other = other.wrapping_mul(22695477).wrapping_add(1);
            (other >> 16) as f32 / 65536.0 - 0.5
        });
        mixer.follow(Some(deck("two", second.collect::<Vec<_>>().into_iter())), Duration::from_secs(2));
        let heard = listen(&mut p, RATE as usize * 5);
        assert!(events.try_recv().is_err(), "more than two seconds are left");
        let mid = listen(&mut p, RATE as usize * 3);
        assert!(matches!(events.try_recv(), Ok(AudioEvent::Advanced(_))));
        assert_ne!(clock.epoch(), first);
        let loud = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
        let usual = loud(&heard[RATE as usize..]);
        for part in mid.chunks(RATE as usize / 4) {
            assert!((loud(part) / usual - 1.0).abs() < 0.06, "{} against {usual}", loud(part));
        }
        // Two seconds in when the first song is over. (The clock takes its time
        // with differences below 80 ms.)
        assert!(clock.position() >= Duration::from_millis(1900) && clock.position() < Duration::from_millis(2300), "{:?}", clock.position());
    }

    #[test]
    fn pausing_and_skipping_dont_click() {
        let (mixer, mut p, clock, _events) = player();
        let step = |s: &[f32]| s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let song = || deck("a", sine(0..200_000, 0.9));
        mixer.play(song(), clock.epoch(), false);
        let mut heard = listen(&mut p, 5_000);
        let usual = step(&heard);
        mixer.pause(None);
        heard.extend(listen(&mut p, 20_000));
        assert!(heard[24_000..].iter().all(|s| *s == 0.0), "it is quiet");
        let waiting = mixer.now().unwrap().waiting();
        listen(&mut p, 5_000);
        assert_eq!(mixer.now().unwrap().waiting(), waiting, "and waits");
        mixer.resume();
        heard.extend(listen(&mut p, 20_000));
        mixer.play(song(), clock.epoch(), false);
        heard.extend(listen(&mut p, 20_000));
        mixer.play(song(), clock.epoch(), true);
        heard.extend(listen(&mut p, 20_000));
        mixer.stop();
        heard.extend(listen(&mut p, 20_000));
        assert!(step(&heard) < usual * 2.2, "a jump of {} where {usual} is usual", step(&heard));
        assert_eq!(heard.last(), Some(&0.0));
    }

    #[test]
    fn a_song_that_cant_be_read_says_so_and_a_slow_one_is_waited_for() {
        let (mixer, mut p, clock, mut events) = player();
        let bad = Deck::new("bad".into(), Duration::ZERO, 1.0);
        bad.fail("no good".into());
        mixer.play(bad, clock.epoch(), false);
        listen(&mut p, 2_000);
        assert!(matches!(events.try_recv(), Ok(AudioEvent::Failed(e)) if e == "no good"));
        let slow = Deck::new("slow".into(), Duration::ZERO, 1.0);
        mixer.play(slow.clone(), clock.epoch(), false);
        listen(&mut p, 5_000);
        assert!(events.try_recv().is_err());
        slow.add(&[0.5; 2_000]);
        slow.end();
        assert!(listen(&mut p, 2_000).contains(&0.5));
        assert!(matches!(events.try_recv(), Ok(AudioEvent::TrackEnded)));
    }

    #[test]
    fn a_song_is_heard_as_loud_as_it_should_be() {
        let (mixer, mut p, clock, _events) = player();
        let d = deck("a", std::iter::repeat_n(0.5, 900_000));
        d.set_level(0.4);
        mixer.play(d.clone(), clock.epoch(), false);
        assert!((listen(&mut p, 5_000)[4_000] - 0.2).abs() < 0.001);
        // Found out while it plays: it gets there without a jump.
        d.set_level(0.8);
        let on_the_way = listen(&mut p, 300_000);
        assert!((on_the_way[2_000] - 0.2).abs() < 0.02 && (on_the_way[299_000] - 0.4).abs() < 0.001);
    }
}

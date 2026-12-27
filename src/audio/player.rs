//! The player's engine: a thread of its own that takes orders, has the next
//! song decoded in time, and keeps a sound device open.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::decode::Decoder;
use super::dsp::{BANDS, RATE};
use super::loudness;
use super::mixer::{Deck, Mixer, Playing};
use super::output::{self, Output};
use super::spectrum::Live;
use crate::clock::Clock;
use crate::config::Config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone)]
pub enum AudioCommand {
    Play(PathBuf),
    /// Gets a song ready at some moment, paused.
    Load(PathBuf, Duration),
    Pause,
    Resume,
    Stop,
    Seek(Duration),
    SetVolume(f32),
    /// Fades out over this long; `AudioEvent::Silent` says when it's done.
    FadeOut(Duration),
    /// The song after this one, so that it follows without a gap. `joined`:
    /// the two are one piece on their album and don't fade into each other.
    Next { path: Option<PathBuf>, joined: bool },
    Tune(Tuning),
    /// A song's loudness is known now.
    Measured,
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    /// The song's end was reached and the next one (by its path) has begun.
    Advanced(PathBuf),
    /// The song's end was reached and nothing follows.
    TrackEnded,
    /// This song can't be played.
    Failed(String),
    /// A pause or a fade to it is complete.
    Silent,
    /// No sound device can be opened.
    Error(String),
}

/// What the settings do to the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Tuning {
    pub crossfade: Duration,
    pub equaliser: [f32; BANDS],
    /// Play every song this loud (in LUFS).
    pub loudness: Option<f32>,
    pub speed: f32,
    /// The sound output; empty: the system's usual one.
    pub output: String,
}

impl From<&Config> for Tuning {
    fn from(cfg: &Config) -> Tuning {
        let mut equaliser = [0.0; BANDS];
        if cfg.equalizer {
            equaliser.iter_mut().zip(&cfg.equalizer_bands).for_each(|(b, db)| *b = db.clamp(-12.0, 12.0));
        }
        Tuning {
            crossfade: Duration::from_secs_f32(cfg.crossfade.clamp(0.0, 12.0)),
            equaliser,
            loudness: match cfg.loudness.as_str() {
                "quiet" => Some(-19.0),
                "normal" => Some(-14.0),
                "loud" => Some(-11.0),
                _ => None,
            },
            speed: cfg.speed.clamp(0.5, 2.0),
            output: cfg.output.clone(),
        }
    }
}

pub struct AudioPlayer {
    orders: UnboundedSender<(AudioCommand, u64)>,
    /// The visualiser's bars.
    pub live: Arc<Live>,
    /// The position being heard, for anything that follows the song.
    pub clock: Arc<Clock>,
    event_rx: Option<UnboundedReceiver<AudioEvent>>,
}

impl AudioPlayer {
    pub fn spawn(tuning: Tuning) -> Self {
        let (orders, order_rx) = unbounded_channel();
        let (events, event_rx) = unbounded_channel();
        let clock = Arc::new(Clock::default());
        clock.set_speed(tuning.speed);
        let live = Arc::new(Live::new(clock.clone()));
        let sink = Arc::new(Mutex::new(tuning.output.clone()));

        let mixer = Mixer::new(clock.clone(), events.clone());
        mixer.set_equaliser(tuning.equaliser);
        let engine = Engine { mixer, live: live.clone(), clock: clock.clone(), events, orders: orders.clone(), tuning, next: None, output: None, looked: None, complained: false, sink: sink.clone() };
        std::thread::spawn(move || engine.run(order_rx));
        let time = clock.clone();
        std::thread::spawn(move || output::watch_delay(&time, &sink));
        AudioPlayer { orders, live, clock, event_rx: Some(event_rx) }
    }

    pub fn send(&self, cmd: AudioCommand) {
        // The clock moves at once, so nothing that follows it lags behind.
        match &cmd {
            AudioCommand::Play(_) => self.clock.start(),
            AudioCommand::Load(_, at) => {
                self.clock.start();
                self.clock.set_playing(false);
                self.clock.jump(*at);
            }
            AudioCommand::Seek(to) => self.clock.jump(*to),
            AudioCommand::Pause => self.clock.set_playing(false),
            AudioCommand::Resume => self.clock.set_playing(true),
            AudioCommand::Stop => {
                self.clock.start();
                self.clock.set_playing(false);
            }
            AudioCommand::Tune(t) => self.clock.set_speed(t.speed),
            _ => {}
        }
        let _ = self.orders.send((cmd, self.clock.epoch()));
    }

    /// The events, once: for whoever handles them.
    pub fn take_events(&mut self) -> UnboundedReceiver<AudioEvent> {
        self.event_rx.take().expect("event receiver already taken")
    }
}

/// Sound kept ready ahead of the ear.
const AHEAD: Duration = Duration::from_secs(2);
/// The next song is opened this long before it is needed.
const IN_TIME: Duration = Duration::from_secs(15);

struct Engine {
    mixer: Arc<Mixer>,
    live: Arc<Live>,
    clock: Arc<Clock>,
    events: UnboundedSender<AudioEvent>,
    orders: UnboundedSender<(AudioCommand, u64)>,
    tuning: Tuning,
    /// The next song, until the mixer has it.
    next: Option<(PathBuf, bool)>,
    output: Option<Output>,
    /// When the device was last looked at.
    looked: Option<Instant>,
    /// It was said that no device can be opened.
    complained: bool,
    sink: Arc<Mutex<String>>,
}

impl Engine {
    fn run(mut self, mut orders: UnboundedReceiver<(AudioCommand, u64)>) {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async {
            self.keep_open(true);
            loop {
                // While nothing plays there is nothing to look after.
                let order = if self.clock.is_playing() {
                    tokio::time::timeout(Duration::from_millis(500), orders.recv()).await.ok()
                } else {
                    Some(orders.recv().await)
                };
                match order {
                    Some(Some((cmd, epoch))) => self.take(cmd, epoch),
                    Some(None) => break,
                    None => {}
                }
                self.keep_open(false);
                self.look_ahead();
            }
        });
    }

    fn take(&mut self, cmd: AudioCommand, epoch: u64) {
        match cmd {
            AudioCommand::Play(path) => {
                self.next = None;
                self.mixer.play(self.deck(path, Duration::ZERO), epoch, false);
            }
            AudioCommand::Load(path, at) => {
                self.next = None;
                self.mixer.load(self.deck(path, at), epoch);
            }
            AudioCommand::Seek(to) => self.jump(to, epoch),
            AudioCommand::Pause => self.mixer.pause(None),
            AudioCommand::FadeOut(over) => self.mixer.pause(Some(over)),
            AudioCommand::Resume => self.mixer.resume(),
            AudioCommand::Stop => {
                self.next = None;
                self.mixer.stop();
            }
            AudioCommand::SetVolume(v) => self.mixer.set_volume(v),
            AudioCommand::Next { path, joined } => {
                self.next = path.map(|p| (p, joined));
                self.mixer.follow(None, Duration::ZERO);
            }
            AudioCommand::Tune(new) => {
                let old = std::mem::replace(&mut self.tuning, new);
                self.mixer.set_equaliser(self.tuning.equaliser);
                if old.loudness != self.tuning.loudness {
                    self.set_levels();
                }
                if old.output != self.tuning.output {
                    self.sink.lock().unwrap().clone_from(&self.tuning.output);
                    if cfg!(target_os = "linux") {
                        self.choose_sink();
                    } else {
                        self.keep_open(true);
                    }
                }
                if old.speed != self.tuning.speed {
                    // From here on at the other speed.
                    let at = self.clock.position();
                    self.clock.jump(at);
                    self.jump(at, self.clock.epoch());
                    self.requeue();
                }
                if old.crossfade != self.tuning.crossfade {
                    self.requeue();
                }
            }
            AudioCommand::Measured => self.set_levels(),
        }
    }

    fn jump(&mut self, to: Duration, epoch: u64) {
        if let Some(now) = self.mixer.now() {
            self.mixer.play(self.deck(now.path.clone(), to), epoch, true);
        }
    }

    /// Has the next song prepared again, with the present settings.
    fn requeue(&mut self) {
        if let Some(next) = self.mixer.next() {
            self.next = Some((next.path.clone(), false));
            self.mixer.follow(None, Duration::ZERO);
        }
    }

    /// Starts decoding a song from some moment on.
    fn deck(&self, path: PathBuf, from: Duration) -> Arc<Deck> {
        let deck = Deck::new(path, from, self.tuning.speed);
        self.set_level(&deck);
        let ahead = ((AHEAD + self.tuning.crossfade).as_secs_f32() * RATE as f32) as u64;
        let work = deck.clone();
        std::thread::spawn(move || decode(&work, ahead));
        deck
    }

    /// Makes a song as loud as the settings want it.
    fn set_level(&self, deck: &Deck) {
        let Some(target) = self.tuning.loudness else { return deck.set_level(1.0) };
        let (gain, measured) = loudness::gain(&deck.path, target);
        deck.set_level(gain);
        if !measured {
            let orders = self.orders.clone();
            loudness::measure(&deck.path, move || {
                let _ = orders.send((AudioCommand::Measured, 0));
            });
        }
    }

    fn set_levels(&self) {
        self.mixer.now().iter().chain(&self.mixer.next()).for_each(|d| self.set_level(d));
    }

    /// Opens the next song when its turn is near.
    fn look_ahead(&mut self) {
        let Some(now) = self.mixer.now().filter(|_| self.next.is_some()) else { return };
        let left = match now.duration() {
            _ if now.has_ended() => Duration::from_secs(now.waiting() / RATE as u64),
            // It will be known once the file has been read to its end.
            Duration::ZERO => return,
            all => all.saturating_sub(self.clock.position()).div_f32(self.tuning.speed),
        };
        let joined = self.next.as_ref().is_some_and(|(_, joined)| *joined);
        let overlap = if joined { Duration::ZERO } else { self.tuning.crossfade };
        if left < IN_TIME + overlap {
            if let Some((path, _)) = self.next.take() {
                self.mixer.follow(Some(self.deck(path, Duration::ZERO)), overlap);
            }
        }
    }

    // ── The device ───────────────────────────────────────────────────────────

    /// Opens the sound device if there is none, or if it has gone.
    fn keep_open(&mut self, again: bool) {
        if !again {
            if self.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                return;
            }
            self.looked = Some(Instant::now());
            if self.output.as_ref().is_some_and(|o| !o.is_stale(&self.tuning.output)) {
                return;
            }
        }
        self.output = None;
        match Output::open(&self.tuning.output, || Playing::new(self.mixer.clone(), self.live.clone())) {
            Ok(o) => {
                self.output = Some(o);
                self.complained = false;
                if !self.tuning.output.is_empty() {
                    self.choose_sink();
                }
            }
            Err(e) if !self.complained => {
                self.complained = true;
                let _ = self.events.send(AudioEvent::Error(e));
            }
            Err(_) => {}
        }
    }

    fn choose_sink(&self) {
        if cfg!(target_os = "linux") {
            let sink = self.tuning.output.clone();
            std::thread::spawn(move || output::move_to(&sink));
        }
    }
}

fn decode(deck: &Arc<Deck>, ahead: u64) {
    let mut decoder = match Decoder::open(&deck.path, deck.from, deck.speed) {
        Ok(d) => d,
        Err(e) => return deck.fail(e.to_string()),
    };
    deck.set_duration(decoder.duration());
    // If only this thread still has it, nobody wants to hear it any more.
    while Arc::strong_count(deck) > 1 {
        if deck.waiting() >= ahead {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        match decoder.next() {
            Ok(Some(piece)) => deck.add(&piece),
            Ok(None) => return deck.end(),
            Err(e) => return deck.fail(e.to_string()),
        }
    }
}

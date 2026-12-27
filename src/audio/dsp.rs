//! The arithmetic of sound: equaliser, limiter, loudness, changes of rate.
//! Everything in here is stereo, left and right in turn, at `RATE`.

use std::collections::VecDeque;
use std::f64::consts::{PI, SQRT_2};
use std::sync::{Arc, Mutex};

/// Inside the player all sound has this rate.
pub const RATE: u32 = 48000;

pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

// ── Filters ──────────────────────────────────────────────────────────────────

/// A second-order filter, for both channels.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    kept: [[f64; 2]; 2],
}

impl Biquad {
    /// Raises or lowers what lies around `freq` by an octave (the "audio EQ
    /// cookbook" by Robert Bristow-Johnson).
    fn band(freq: f64, db: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * PI * freq / RATE as f64;
        let alpha = w.sin() / (2.0 * SQRT_2);
        let a0 = 1.0 + alpha / a;
        Biquad {
            b: [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0],
            ..Default::default()
        }
    }

    fn run(&mut self, channel: usize, x: f64) -> f64 {
        let k = &mut self.kept[channel];
        let y = self.b[0] * x + k[0];
        k[0] = self.b[1] * x - self.a[0] * y + k[1];
        k[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

// ── Equaliser ────────────────────────────────────────────────────────────────

pub const BANDS: usize = 10;
/// The middle of each band, an octave apart.
pub const BAND_HZ: [f64; BANDS] = [31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

/// Names for some settings of the equaliser, in dB.
pub const PRESETS: [(&str, [f32; BANDS]); 9] = [
    ("Flat", [0.0; BANDS]),
    ("More bass", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Less bass", [-6.0, -5.0, -4.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("More treble", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
    ("Voices", [-3.0, -2.0, -1.0, 1.0, 3.0, 4.0, 4.0, 3.0, 1.0, 0.0]),
    ("Rock", [4.0, 3.0, 2.0, 0.0, -1.0, 0.0, 1.0, 3.0, 4.0, 4.0]),
    ("Electronic", [5.0, 4.0, 2.0, 0.0, -2.0, 1.0, 0.0, 2.0, 4.0, 5.0]),
    ("Late night", [-5.0, -3.0, 0.0, 1.0, 2.0, 2.0, 2.0, 1.0, 0.0, -2.0]),
    ("Small speakers", [-6.0, 0.0, 4.0, 3.0, 1.0, 0.0, 0.0, 1.0, 2.0, 2.0]),
];

pub fn preset_name(bands: &[f32]) -> &'static str {
    PRESETS.iter().find(|(_, all)| all[..] == *bands).map_or("My own", |(name, _)| name)
}

#[derive(Default)]
pub struct Equaliser {
    db: [f32; BANDS],
    filters: Vec<(usize, Biquad)>,
}

impl Equaliser {
    /// In dB per band. The filters go on where they were: no click.
    pub fn set(&mut self, db: [f32; BANDS]) {
        if db == self.db {
            return;
        }
        self.db = db;
        let old = std::mem::take(&mut self.filters);
        for (i, db) in db.into_iter().enumerate().filter(|(_, db)| *db != 0.0) {
            let kept = old.iter().find(|(o, _)| *o == i).map_or(Default::default(), |(_, f)| f.kept);
            self.filters.push((i, Biquad { kept, ..Biquad::band(BAND_HZ[i], db as f64) }));
        }
    }

    pub fn run(&mut self, sound: &mut [f32]) {
        if self.filters.is_empty() {
            return;
        }
        for frame in sound.chunks_exact_mut(2) {
            for (channel, s) in frame.iter_mut().enumerate() {
                let mut x = *s as f64;
                for (_, f) in &mut self.filters {
                    x = f.run(channel, x);
                }
                *s = x as f32;
            }
        }
    }
}

// ── Limiter ──────────────────────────────────────────────────────────────────

/// Keeps sound that was made louder from clipping. It looks 5 ms ahead and
/// turns down in time for a peak, so nothing is ever cut off.
pub struct Limiter {
    waiting: VecDeque<[f32; 2]>,
    /// The smallest gains needed by what is waiting, each with its position.
    needed: VecDeque<(u64, f32)>,
    /// What the last `AHEAD` positions asked for, and the sum of it.
    asked: VecDeque<f32>,
    sum: f64,
    at: u64,
    held: f32,
}

const AHEAD: usize = 240;
/// How fast it lets go again: by two thirds in 80 ms.
const LET_GO: f32 = 1.0 / (0.08 * RATE as f32);

impl Default for Limiter {
    fn default() -> Self {
        Limiter { waiting: VecDeque::from([[0.0; 2]; AHEAD - 1]), needed: VecDeque::new(), asked: VecDeque::from([1.0; AHEAD]), sum: AHEAD as f64, at: 0, held: 1.0 }
    }
}

impl Limiter {
    pub fn run(&mut self, sound: &mut [f32]) {
        for frame in sound.chunks_exact_mut(2) {
            let peak = frame[0].abs().max(frame[1].abs());
            let gain = if peak > 1.0 { 1.0 / peak } else { 1.0 };
            // The smallest gain needed by any frame within the window…
            while self.needed.back().is_some_and(|(_, g)| *g >= gain) {
                self.needed.pop_back();
            }
            self.needed.push_back((self.at, gain));
            if self.needed.front().is_some_and(|(at, _)| at + (AHEAD as u64) <= self.at) {
                self.needed.pop_front();
            }
            self.at += 1;
            // …let go of slowly…
            self.held = self.needed[0].1.min(self.held + (1.0 - self.held) * LET_GO);
            if self.held > 0.99999 && self.needed[0].1 == 1.0 {
                self.held = 1.0;
            }
            // …and averaged over the window. Every frame's own need is in all
            // the gains averaged when its turn comes: it can't clip.
            self.sum += self.held as f64 - self.asked.pop_front().unwrap_or(1.0) as f64;
            self.asked.push_back(self.held);
            self.waiting.push_back([frame[0], frame[1]]);
            let out = self.waiting.pop_front().unwrap_or_default();
            let gain = if self.sum > AHEAD as f64 - 1e-6 { 1.0 } else { (self.sum / AHEAD as f64) as f32 };
            for (o, s) in frame.iter_mut().zip(out) {
                *o = (s * gain).clamp(-1.0, 1.0);
            }
        }
    }
}

// ── Loudness ─────────────────────────────────────────────────────────────────

/// Measures how loud a song is to the ear, as radio stations do (ITU-R
/// BS.1770): bass counts less, and quiet passages don't count.
pub struct Loudness {
    weight: [Biquad; 2],
    /// Energy of each tenth of a second.
    tenths: Vec<f64>,
    sum: f64,
    counted: u32,
    per_tenth: u32,
    pub peak: f32,
}

impl Loudness {
    pub fn new(rate: u32) -> Loudness {
        // The standard gives numbers for 48 kHz; these are the filters behind
        // them, for any rate.
        let k = (PI * 1681.974450955533 / rate as f64).tan();
        let (high, q) = (10f64.powf(3.999843853973347 / 20.0), 0.7071752369554196);
        let band = high.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Biquad {
            b: [(high + band * k / q + k * k) / a0, 2.0 * (k * k - high) / a0, (high - band * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            ..Default::default()
        };
        let k = (PI * 38.13547087602444 / rate as f64).tan();
        let q = 0.5003270373238773;
        let a0 = 1.0 + k / q + k * k;
        let rumble = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], ..Default::default() };
        Loudness { weight: [shelf, rumble], tenths: Vec::new(), sum: 0.0, counted: 0, per_tenth: rate / 10, peak: 0.0 }
    }

    pub fn add(&mut self, sound: &[f32]) {
        for frame in sound.chunks_exact(2) {
            for (channel, s) in frame.iter().enumerate() {
                self.peak = self.peak.max(s.abs());
                let x = self.weight[0].run(channel, *s as f64);
                let x = self.weight[1].run(channel, x);
                self.sum += x * x;
            }
            self.counted += 1;
            if self.counted == self.per_tenth {
                self.tenths.push(self.sum / self.per_tenth as f64);
                (self.sum, self.counted) = (0.0, 0);
            }
        }
    }

    /// In LUFS; `None` for silence and for less than 0.4 s.
    pub fn result(&self) -> Option<f32> {
        let lufs = |energy: f64| -0.691 + 10.0 * energy.log10();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let blocks: Vec<f64> = self.tenths.windows(4).map(mean).filter(|e| lufs(*e) > -70.0).collect();
        if blocks.is_empty() {
            return None;
        }
        let gate = lufs(mean(&blocks)) - 10.0;
        let loud: Vec<f64> = blocks.into_iter().filter(|e| lufs(*e) > gate).collect();
        Some(lufs(mean(&loud)) as f32)
    }
}

// ── Change of rate ───────────────────────────────────────────────────────────

/// Neighbours on each side that a new sample is made of (at the lower rate).
const REACH: f64 = 32.0;
/// The weights are worked out for this many places between two samples.
const PLACES: usize = 512;

/// The weights for one ratio of rates, `PLACES + 1` rows of `width`.
struct Weights {
    width: usize,
    rows: Vec<f32>,
}

impl Weights {
    fn new(step: f64) -> Weights {
        // Going to a lower rate, what it can't hold has to go.
        let cut = (1.0 / step).min(1.0);
        let half = (REACH / cut).ceil() as usize;
        let width = half * 2;
        let bessel = |x: f64| {
            let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
            while term > sum * 1e-12 {
                term *= (x / (2.0 * k)).powi(2);
                sum += term;
                k += 1.0;
            }
            sum
        };
        const BETA: f64 = 9.0;
        let mut rows = Vec::with_capacity((PLACES + 1) * width);
        for place in 0..=PLACES {
            let from = place as f64 / PLACES as f64 + half as f64 - 1.0;
            let row: Vec<f64> = (0..width)
                .map(|i| {
                    let x = i as f64 - from;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { (PI * x * cut).sin() / (PI * x * cut) };
                    let edge = x / half as f64;
                    sinc * bessel(BETA * (1.0 - edge * edge).max(0.0).sqrt())
                })
                .collect();
            // Each row adds up to one: a held note stays as loud as it was.
            let sum: f64 = row.iter().sum();
            rows.extend(row.into_iter().map(|w| (w / sum) as f32));
        }
        Weights { width, rows }
    }

    /// Nearly every song has the same rate: worked out once.
    fn get(step: f64) -> Arc<Weights> {
        static LAST: Mutex<Option<(u64, Arc<Weights>)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        match &*last {
            Some((s, w)) if *s == step.to_bits() => w.clone(),
            _ => last.insert((step.to_bits(), Arc::new(Weights::new(step)))).1.clone(),
        }
    }
}

/// Turns sound of one rate into another, piece by piece.
pub struct Resampler {
    weights: Arc<Weights>,
    /// How far each new sample lies from the one before, in old ones.
    step: f64,
    /// Where the next one lies, counted from the start of `kept`.
    at: f64,
    kept: Vec<f32>,
}

impl Resampler {
    /// `step`: old samples per new one.
    pub fn new(step: f64) -> Resampler {
        let weights = Weights::get(step);
        // Silence before the first sample, to start right on it.
        let before = weights.width / 2 - 1;
        Resampler { kept: vec![0.0; before * 2], at: before as f64, step, weights }
    }

    pub fn run(&mut self, sound: &[f32]) -> Vec<f32> {
        self.kept.extend_from_slice(sound);
        let width = self.weights.width;
        let before = width / 2 - 1;
        let frames = self.kept.len() / 2;
        let mut out = Vec::with_capacity((sound.len() as f64 / self.step) as usize + 4);
        while (self.at as usize) + width / 2 < frames {
            let first = self.at as usize - before;
            let place = self.at.fract() * PLACES as f64;
            let (row, part) = (place as usize, place.fract() as f32);
            let weights = &self.weights.rows[row * width..(row + 2) * width];
            let (a, b) = weights.split_at(width);
            let near = &self.kept[first * 2..(first + width) * 2];
            let (mut l, mut r) = (0.0, 0.0);
            for ((s, a), b) in near.chunks_exact(2).zip(a).zip(b) {
                let w = a + (b - a) * part;
                l += s[0] * w;
                r += s[1] * w;
            }
            out.extend([l, r]);
            self.at += self.step;
        }
        let done = (self.at as usize - before).min(frames);
        self.kept.drain(..done * 2);
        self.at -= done as f64;
        out
    }

    /// What is left at the end.
    pub fn finish(&mut self) -> Vec<f32> {
        self.run(&vec![0.0; self.weights.width])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, secs: f64, loud: f32) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize).flat_map(|i| [(2.0 * PI * hz * i as f64 / rate as f64).sin() as f32 * loud; 2]).collect()
    }

    fn level(sound: &[f32]) -> f32 {
        (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt()
    }

    #[test]
    fn another_rate_sounds_the_same() {
        for (from, hz) in [(44100, 440.0), (44100, 15000.0), (96000, 1000.0), (22050, 5000.0), (32000, 9000.0)] {
            let mut r = Resampler::new(from as f64 / RATE as f64);
            // In uneven pieces, as files give them.
            let sound = tone(hz, from, 0.5, 0.5);
            let mut out = Vec::new();
            for piece in sound.chunks(1154) {
                out.extend(r.run(piece));
            }
            out.extend(r.finish());
            let want = tone(hz, RATE, 0.5, 0.5);
            assert!(out.len() >= want.len(), "{from}: nothing is missing at the end");
            // (The edges ring a little: the tone starts and ends out of nothing.)
            let inner = 2000..want.len() - 2000;
            let off: Vec<f32> = out[inner.clone()].iter().zip(&want[inner]).map(|(a, b)| a - b).collect();
            let error = 20.0 * (level(&off) / 0.35).log10();
            assert!(error < -80.0, "{from} Hz file, {hz} Hz tone: {error} dB off");
        }
    }

    #[test]
    fn what_a_lower_rate_cant_hold_is_gone() {
        let mut r = Resampler::new(2.0);
        let out = r.run(&tone(30000.0, 96000, 0.3, 0.5));
        assert!(level(&out[2000..]) < 0.0005, "30 kHz would come back as 18 kHz");
    }

    #[test]
    fn a_flat_equaliser_changes_nothing_and_a_band_raises_its_own() {
        let sound = tone(1000.0, RATE, 0.2, 0.25);
        let mut eq = Equaliser::default();
        let mut out = sound.clone();
        eq.set([0.0; BANDS]);
        eq.run(&mut out);
        assert_eq!(out, sound);
        let mut up = [0.0; BANDS];
        up[5] = 6.0;
        eq.set(up);
        eq.run(&mut out);
        let gain = 20.0 * (level(&out[9600..]) / level(&sound[9600..])).log10();
        assert!((gain - 6.0).abs() < 0.1, "{gain} dB at 1 kHz");
        let mut far = tone(62.5, RATE, 0.5, 0.25);
        let before = level(&far[24000..]);
        eq.run(&mut far);
        assert!((20.0 * (level(&far[24000..]) / before).log10()).abs() < 0.2, "the bass stays");
    }

    #[test]
    fn the_limiter_stops_every_peak_and_leaves_the_rest_alone() {
        let mut l = Limiter::default();
        // As it is, only 5 ms later.
        let quiet = tone(300.0, RATE, 0.1, 1.0);
        let mut out = quiet.clone();
        l.run(&mut out);
        assert_eq!(out[(AHEAD - 1) * 2..], quiet[..quiet.len() - (AHEAD - 1) * 2]);
        // Far too loud, with sudden hits.
        let mut loud = tone(110.0, RATE, 0.5, 2.5);
        for i in (0..loud.len()).step_by(7001) {
            loud[i] = 9.0;
        }
        l.run(&mut loud);
        assert!(loud.iter().all(|s| s.abs() <= 1.0));
        // And it lets go.
        let mut after = tone(300.0, RATE, 1.5, 0.5);
        l.run(&mut after);
        assert!((level(&after[RATE as usize * 2..]) - 0.3535).abs() < 0.001);
    }

    #[test]
    fn loudness_as_the_standard_says() {
        // EBU Tech 3341: a 1 kHz tone at −23 dBFS on both channels is −23 LUFS.
        for rate in [44100, 48000] {
            let mut m = Loudness::new(rate);
            m.add(&tone(1000.0, rate, 5.0, from_db(-23.0)));
            assert!((m.result().unwrap() + 23.0).abs() < 0.1, "{:?} at {rate}", m.result());
            // Silence doesn't make a song quieter.
            m.add(&vec![0.0; rate as usize * 20]);
            assert!((m.result().unwrap() + 23.0).abs() < 0.2, "{:?}", m.result());
            assert!((m.peak - from_db(-23.0)).abs() < 0.001);
        }
        assert_eq!(Loudness::new(48000).result(), None);
    }
}

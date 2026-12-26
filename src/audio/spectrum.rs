//! The visualiser's bars: how loud each part of the sound is, from the lowest
//! notes to the highest, at the moment it is heard.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

use crate::clock::Clock;

pub const NUM_BARS: usize = 64;
const FFT_SIZE: usize = 4096;
const SAMPLE_RATE: f32 = 48000.0;
/// A second of sound: the delay of a Bluetooth headset and room to spare.
const KEPT: usize = 48000;

/// Worked out when a view asks for them, so nothing runs while nobody looks.
pub struct Live {
    clock: Arc<Clock>,
    handed: Mutex<Handed>,
    analyzer: Mutex<Analyzer>,
}

/// The sound last handed to the device, and when that was. It is heard a
/// little later: `Clock::delay`.
struct Handed {
    samples: VecDeque<f32>,
    at: Instant,
}

impl Live {
    pub fn new(clock: Arc<Clock>) -> Self {
        let handed = Handed { samples: VecDeque::with_capacity(KEPT + FFT_SIZE), at: Instant::now() };
        Live { clock, handed: Mutex::new(handed), analyzer: Mutex::new(Analyzer::new()) }
    }

    /// From the sound device's callback, with every block, silence too.
    pub fn hand_over(&self, now: Instant, mono: impl Iterator<Item = f32>) {
        // Never wait here: a missed block isn't visible, a gap is audible.
        let Ok(mut h) = self.handed.try_lock() else { return };
        h.samples.extend(mono);
        let extra = h.samples.len().saturating_sub(KEPT);
        h.samples.drain(..extra);
        h.at = now;
    }

    /// The bars at `now`, from the lowest notes to the highest, each 0‥1.
    pub fn bars(&self, now: Instant) -> Vec<f32> {
        let window = self.heard(now);
        self.analyzer.lock().unwrap().frame(&window, now)
    }

    /// The sound around the moment that is heard at `now`.
    fn heard(&self, now: Instant) -> Vec<f32> {
        let mut window = vec![0.0; FFT_SIZE];
        let h = self.handed.lock().unwrap();
        // How much of it is still on its way to the ear.
        let coming = self.clock.delay().as_secs_f32() - now.saturating_duration_since(h.at).as_secs_f32();
        if coming >= 0.0 {
            // The window reaches into what comes next. Where that isn't there
            // yet it ends with the newest sound: filled up with silence, the
            // bars would flicker with every block.
            let middle = h.samples.len() as isize - (coming * SAMPLE_RATE) as isize;
            let end = (middle + FFT_SIZE as isize / 2).clamp(0, h.samples.len() as isize) as usize;
            let start = end.saturating_sub(FFT_SIZE);
            for (w, s) in window[FFT_SIZE - (end - start)..].iter_mut().zip(h.samples.range(start..end)) {
                *w = *s;
            }
        }
        window
    }
}

/// `n` heights to draw next to each other: from the lowest notes to the
/// highest, or mirrored, with the lowest in the middle.
pub fn arrange(bars: &[f32], n: usize, mirrored: bool) -> Vec<f32> {
    let last = bars.len() - 1;
    (0..n)
        .map(|i| {
            let from_left = (i as f32 + 0.5) / n as f32;
            let at = if mirrored { (from_left * 2.0 - 1.0).abs() } else { from_left };
            let x = (at * bars.len() as f32 - 0.5).clamp(0.0, last as f32);
            let (low, part) = (x as usize, x.fract());
            bars[low] + (bars[(low + 1).min(last)] - bars[low]) * part
        })
        .collect()
}

/// Turns sound into bar heights.
///
/// Heights are in decibels, not raw amplitude: music's highs are 30–40 dB
/// below its bass, so on a linear scale only the lowest bars ever moved. A
/// tilt of a few dB per octave evens out that natural slope.
///
/// Each bar is measured against the loudest recent moment, and against its
/// own recent average: a held note or a constant hiss sinks back, a hit
/// stands out. That is what makes the row move with the beat.
struct Analyzer {
    fft: Arc<dyn rustfft::Fft<f32>>,
    scratch: Vec<Complex<f32>>,
    hann: Vec<f32>,
    /// Each bar's FFT bins and its tilt in dB.
    bands: Vec<(usize, usize, f32)>,
    /// The loudest recent moment, in dB: rises at once, sinks slowly.
    ceiling: f32,
    average: Vec<f32>,
    /// As last shown: bars jump up with a hit and fall back slowly.
    shown: Vec<f32>,
    last: Option<Instant>,
}

// Tuned on ten real songs, by how well the row's rises match the music's own
// hits at the moment they are heard: 0.75 (1 would be perfect), against 0.12
// for the bars of version 2.0.0.
/// Bars show this many dB below the ceiling.
const RANGE_DB: f32 = 45.0;
/// dB per octave added above 1 kHz (and taken off below).
const TILT_DB: f32 = 2.5;
/// How fast the ceiling sinks, in dB per second.
const SINK_DB: f32 = 2.4;
/// Below this the ceiling doesn't sink, so silence stays flat instead of
/// the scale chasing the noise floor up.
const SILENCE_DB: f32 = -50.0;
/// How much of its recent average is taken off a bar.
const SETTLE: f32 = 0.75;
/// > 1 spreads loud and quiet further apart.
const CONTRAST: f32 = 1.3;
/// How fast bars fall: by two thirds in this time.
const FALL_SECS: f32 = 0.103;

impl Analyzer {
    fn new() -> Self {
        let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        let scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        let hann = (0..FFT_SIZE).map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos())).collect();
        // Evenly spaced to the ear, but each bar has at least one bin to
        // itself: with less, neighbouring low bars would move as a block.
        let (low, high) = (40.0f32, 16000.0f32);
        let bin = |i: usize| (low * (high / low).powf(i as f32 / NUM_BARS as f32) * FFT_SIZE as f32 / SAMPLE_RATE).round() as usize;
        let mut first = bin(0);
        let bands = (0..NUM_BARS)
            .map(|i| {
                let start = first;
                first = bin(i + 1).max(start + 1);
                let centre = ((start * first) as f32).sqrt() * SAMPLE_RATE / FFT_SIZE as f32;
                (start, first, TILT_DB * (centre / 1000.0).log2())
            })
            .collect();
        Analyzer { fft, scratch, hann, bands, ceiling: SILENCE_DB, average: vec![0.0; NUM_BARS], shown: vec![0.0; NUM_BARS], last: None }
    }

    fn frame(&mut self, window: &[f32], now: Instant) -> Vec<f32> {
        let secs = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.last = Some(now);
        let mut buf: Vec<Complex<f32>> = window.iter().zip(&self.hann).map(|(&s, &w)| Complex { re: s * w, im: 0.0 }).collect();
        self.fft.process_with_scratch(&mut buf, &mut self.scratch);
        let full = FFT_SIZE as f32 / 4.0;
        let db: Vec<f32> = self
            .bands
            .iter()
            .map(|&(start, end, tilt)| {
                let power = buf[start..end].iter().map(|c| c.norm_sqr()).sum::<f32>() / (end - start) as f32 / (full * full);
                10.0 * power.max(1e-18).log10() + tilt
            })
            .collect();

        // The three loudest, not the one: a single spike would push all the
        // others down.
        let mut sorted = db.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let loudest = sorted[..3].iter().sum::<f32>() / 3.0;
        self.ceiling = loudest.max(self.ceiling - SINK_DB * secs).max(SILENCE_DB);

        let settling = 1.0 - (-secs).exp();
        let heights: Vec<f32> = db
            .iter()
            .zip(&mut self.average)
            .map(|(&d, average)| {
                let h = ((d - self.ceiling) / RANGE_DB + 1.0).clamp(0.0, 1.0);
                *average += (h - *average) * settling;
                let usual = SETTLE * *average;
                ((h - usual) / (1.0 - usual)).max(0.0).powf(CONTRAST)
            })
            .collect();

        let falling = 1.0 - (-secs / FALL_SECS).exp();
        for (i, shown) in self.shown.iter_mut().enumerate() {
            // Softened with its neighbours: a wave, not single sticks.
            let next = heights.get(i + 1).unwrap_or(&heights[i]);
            let h = heights[i] * 0.5 + (heights[i.saturating_sub(1)] + next) * 0.25;
            *shown = if h > *shown { h } else { *shown + (h - *shown) * falling };
        }
        self.shown.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn secs(s: f32) -> Duration {
        Duration::from_secs_f32(s)
    }

    /// Hands `sound` over in the device's blocks while a view draws 30 times a
    /// second. Returns the bars of every frame, and which second of the sound
    /// is heard at that moment.
    fn watch(sound: &[f32], block: usize, delay: f32) -> Vec<(f32, Vec<f32>)> {
        let clock = Arc::new(Clock::default());
        clock.set_delay(secs(delay));
        let live = Live::new(clock);
        let start = Instant::now();
        let block_secs = block as f32 / SAMPLE_RATE;
        let mut frames = Vec::new();
        let mut next_frame = 0.007;
        for (i, part) in sound.chunks(block).enumerate() {
            let at = i as f32 * block_secs;
            live.hand_over(start + secs(at), part.iter().copied());
            while next_frame < at + block_secs {
                frames.push((next_frame + block_secs - delay, live.bars(start + secs(next_frame))));
                next_frame += 1.0 / 30.0;
            }
        }
        frames
    }

    /// The block sizes seen with PipeWire, and the delay with a cable and with Bluetooth.
    const DEVICES: [(usize, f32); 4] = [(1536, 0.105), (2048, 0.121), (1024, 0.32), (2048, 0.40)];

    #[test]
    fn a_steady_tone_stands_still() {
        let tone: Vec<f32> = (0..4 * 48000).map(|i| 0.3 * (2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE).sin()).collect();
        for (block, delay) in DEVICES {
            let frames = watch(&tone, block, delay);
            let settled: Vec<_> = frames.iter().filter(|(heard, _)| *heard > 0.5).collect();
            let bars = |i: usize| settled.iter().map(move |(_, b)| b[i]);
            let own = (0..NUM_BARS).max_by(|&a, &b| settled[0].1[a].total_cmp(&settled[0].1[b])).unwrap();
            let (low, high) = (bars(own).fold(1.0, f32::min), bars(own).fold(0.0, f32::max));
            assert!(low > 0.5 && high - low < 0.03, "blocks of {block}: {low} to {high}");
            // Notes far from it show nothing.
            assert!(bars(5).chain(bars(NUM_BARS - 5)).all(|b| b < 0.05));
        }
    }

    #[test]
    fn a_drum_shows_when_it_is_heard() {
        // Two drums a second over a soft held note.
        let sound: Vec<f32> = (0..5 * 48000)
            .map(|i| {
                let (t, beat) = (i as f32 / SAMPLE_RATE, (i % 24000) as f32 / SAMPLE_RATE);
                0.6 * (2.0 * PI * 60.0 * beat).sin() * (-beat * 18.0).exp() + 0.05 * (2.0 * PI * 440.0 * t).sin()
            })
            .collect();
        for (block, delay) in DEVICES {
            let low = |bars: &[f32]| bars[..8].iter().sum::<f32>() / 8.0;
            let frames: Vec<(f32, f32)> = watch(&sound, block, delay).iter().map(|(heard, b)| (*heard, low(b))).collect();
            for beat in 3..8 {
                let beat = beat as f32 * 0.5;
                let near = |from: f32, to: f32| frames.iter().filter(move |(t, _)| *t >= beat + from && *t < beat + to);
                let peak = near(-0.2, 0.3).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                assert!((-0.02..0.05).contains(&(peak.0 - beat)), "blocks of {block}: the drum at {beat} s shows at {} s", peak.0);
                let before = near(-0.12, -0.05).map(|f| f.1).fold(1.0, f32::min);
                assert!(peak.1 > before + 0.3, "a drum stands out: {before} to {}", peak.1);
            }
        }
    }

    #[test]
    fn silence_is_flat_and_the_end_is_silence() {
        assert!(watch(&vec![0.0; 48000], 1536, 0.1).iter().all(|(_, bars)| bars.iter().all(|b| *b == 0.0)));
        // The device stops asking for sound: the bars fall, they don't freeze.
        let clock = Arc::new(Clock::default());
        clock.set_delay(secs(0.1));
        let live = Live::new(clock);
        let start = Instant::now();
        live.hand_over(start, (0..24000).map(|i| 0.5 * (i as f32 * 0.1).sin()));
        assert!(live.bars(start).iter().any(|b| *b > 0.5));
        assert!(live.bars(start + secs(1.5)).iter().all(|b| *b < 0.01));
    }

    #[test]
    fn arranges_low_to_high_or_from_the_middle() {
        let bars = [0.9, 0.6, 0.3, 0.0];
        assert_eq!(arrange(&bars, 4, false), bars);
        assert_eq!(arrange(&bars, 8, true), [0.0, 0.3, 0.6, 0.9, 0.9, 0.6, 0.3, 0.0]);
        // More room than bars: evenly in between.
        let wide = arrange(&bars, 9, false);
        assert!(wide.windows(2).all(|w| w[0] >= w[1]) && wide.len() == 9);
        assert_eq!(arrange(&bars, 1, true).len(), 1);
    }
}

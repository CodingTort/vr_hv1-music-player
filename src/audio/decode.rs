//! From a file to sound.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder as Codec, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use super::dsp::{Resampler, RATE};

/// A file, read piece by piece in stereo at the file's own rate.
pub struct Reader {
    source: Source,
    pub rate: u32,
    /// The song's length; zero if the file doesn't say.
    pub duration: Duration,
}

enum Source {
    Own { format: Box<dyn FormatReader>, codec: Box<dyn Codec>, track: u32, skip_to: u64, base: Option<TimeBase> },
    /// For formats the player can't read itself (Opus, WMA, …).
    Ffmpeg(Child),
}

impl Reader {
    pub fn open(path: &Path, start: Duration) -> Result<Reader> {
        match Self::own(path, start) {
            Ok(reader) => Ok(reader),
            Err(e) if path.is_file() => Self::ffmpeg(path, start).map_err(|_| e),
            Err(e) => Err(e),
        }
    }

    fn own(path: &Path, start: Duration) -> Result<Reader> {
        let file = std::fs::File::open(path)?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let options = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut format = symphonia::default::get_probe()
            .format(&hint, stream, &options, &MetadataOptions::default())
            .map_err(|e| anyhow!("unknown kind of file ({e})"))?
            .format;
        let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or_else(|| anyhow!("there is no sound in this file"))?;
        let (id, params) = (track.id, track.codec_params.clone());
        let codec = symphonia::default::get_codecs().make(&params, &DecoderOptions::default()).map_err(|e| anyhow!("unknown kind of sound ({e})"))?;
        // Some files don't say how long they are (a FLAC written to a pipe).
        let duration = match (params.time_base, params.n_frames) {
            (Some(tb), Some(n)) => Duration::from_secs_f64(n as f64 * tb.numer as f64 / tb.denom as f64),
            _ => Duration::ZERO,
        };
        let mut skip_to = 0;
        if !start.is_zero() {
            let time = Time { seconds: start.as_secs(), frac: start.subsec_nanos() as f64 / 1e9 };
            // It lands on the packet before the wished moment.
            if let Ok(to) = format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(id) }) {
                skip_to = to.required_ts;
            }
        }
        let rate = params.sample_rate.unwrap_or(44100);
        Ok(Reader { source: Source::Own { format, codec, track: id, skip_to, base: params.time_base }, rate, duration })
    }

    fn ffmpeg(path: &Path, start: Duration) -> Result<Reader> {
        let mut child = crate::system::command("ffmpeg")
            .args(["-v", "error", "-nostdin", "-ss", &format!("{:.3}", start.as_secs_f64()), "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-f", "f32le", "-ac", "2", "-ar", &RATE.to_string(), "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        // Something must come out, or the file is no good to it either.
        let mut first = [0; 8];
        if child.stdout.as_mut().is_none_or(|out| out.read_exact(&mut first).is_err()) {
            let _ = child.wait();
            bail!("ffmpeg can't read it");
        }
        Ok(Reader { source: Source::Ffmpeg(child), rate: RATE, duration: Duration::ZERO })
    }

    /// The next piece; `None` at the end.
    pub fn next(&mut self) -> Result<Option<Vec<f32>>> {
        match &mut self.source {
            Source::Own { format, codec, track, skip_to, base } => loop {
                let packet = match format.next_packet() {
                    Ok(p) => p,
                    Err(SymphoniaError::IoError(_)) => return Ok(None),
                    Err(SymphoniaError::ResetRequired) => {
                        codec.reset();
                        continue;
                    }
                    Err(e) => bail!("the file is damaged ({e})"),
                };
                if packet.track_id() != *track {
                    continue;
                }
                let sound = match codec.decode(&packet) {
                    Ok(s) => s,
                    Err(SymphoniaError::DecodeError(_)) => continue,
                    Err(e) => bail!("the file is damaged ({e})"),
                };
                let spec = *sound.spec();
                let mut samples = SampleBuffer::<f32>::new(sound.capacity() as u64, spec);
                samples.copy_interleaved_ref(sound);
                let mut stereo = stereo(samples.samples(), spec.channels.count());
                if packet.ts() < *skip_to {
                    let secs = |ts: u64| base.map_or(ts as f64 / spec.rate as f64, |b| ts as f64 * b.numer as f64 / b.denom as f64);
                    let early = ((secs(*skip_to) - secs(packet.ts())) * spec.rate as f64).round() as usize;
                    stereo.drain(..(early * 2).min(stereo.len()));
                }
                if !stereo.is_empty() {
                    return Ok(Some(stereo));
                }
            },
            Source::Ffmpeg(child) => {
                let Some(out) = &mut child.stdout else { return Ok(None) };
                let mut bytes = Vec::with_capacity(1 << 15);
                out.take(1 << 15).read_to_end(&mut bytes)?;
                let samples: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                Ok((!samples.is_empty()).then_some(samples))
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Source::Ffmpeg(child) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples.to_vec(),
        // Front left and right come first; centre and back go to both.
        n => samples
            .chunks_exact(n)
            .flat_map(|c| {
                let rest = |own: usize| match n {
                    3 => c[2],
                    4 => c[2 + own],
                    5 => c[2] + c[3 + own],
                    // (The fourth of six or more is the subwoofer's.)
                    _ => c[2] + c[4 + own],
                };
                [0, 1].map(|own| (c[own] + rest(own) * 0.7) * 0.6)
            })
            .collect(),
    }
}

/// The same at the player's own rate, faster or slower if asked to.
pub struct Decoder {
    reader: Reader,
    resampler: Option<Resampler>,
}

impl Decoder {
    pub fn open(path: &Path, start: Duration, speed: f32) -> Result<Decoder> {
        let reader = Reader::open(path, start)?;
        let step = reader.rate as f64 * speed as f64 / RATE as f64;
        Ok(Decoder { resampler: (step != 1.0).then(|| Resampler::new(step)), reader })
    }

    pub fn duration(&self) -> Duration {
        self.reader.duration
    }

    pub fn next(&mut self) -> Result<Option<Vec<f32>>> {
        Ok(match (self.reader.next()?, &mut self.resampler) {
            (Some(piece), Some(r)) => Some(r.run(&piece)),
            (None, Some(_)) => self.resampler.take().map(|mut r| r.finish()),
            (piece, None) => piece,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sound that says where in the file it is: a new note every half second.
    fn file(dir: &Path, name: &str, args: &[&str]) -> Option<std::path::PathBuf> {
        let path = dir.join(name);
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc='0.4*sin(2*PI*(300+200*floor(t*2))*t)':s=44100:d=6", "-ac", "2"])
            .args(args)
            .arg(&path)
            .status();
        made.is_ok_and(|s| s.success()).then_some(path)
    }

    fn all(path: &Path, start: Duration) -> Vec<f32> {
        let mut d = Decoder::open(path, start, 1.0).unwrap();
        let mut out = Vec::new();
        while let Some(piece) = d.next().unwrap() {
            out.extend(piece);
        }
        out
    }

    #[test]
    fn files_are_read_whole_and_from_the_right_moment() {
        let dir = std::env::temp_dir().join(format!("player-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kinds: [(&str, &[&str]); 5] = [("a.mp3", &["-b:a", "192k"]), ("a.flac", &[]), ("a.m4a", &["-c:a", "aac"]), ("a.ogg", &["-c:a", "libvorbis"]), ("a.opus", &["-c:a", "libopus"])];
        for (name, args) in kinds {
            // (Skipped where there is no ffmpeg to make them with.)
            let Some(path) = file(&dir, name, args) else { continue };
            let whole = all(&path, Duration::ZERO);
            let secs = whole.len() as f64 / 2.0 / RATE as f64;
            assert!((secs - 6.0).abs() < 0.08, "{name}: {secs} s");
            // From 2.3 s on it is the same sound as there in the whole file.
            let late = all(&path, Duration::from_millis(2300));
            let at = (2.3 * RATE as f64) as usize * 2;
            let near = |shift: isize| -> f32 {
                let part = &whole[(at as isize + 9600 + shift * 2) as usize..][..9600];
                part.iter().zip(&late[9600..19200]).map(|(a, b)| (a - b).abs()).sum::<f32>() / 9600.0
            };
            let best = (-2500..2500).min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap();
            assert!(best.abs() < 1500, "{name}: {best} samples off");
            assert!(near(best) < 0.05, "{name}: not the same sound ({})", near(best));
        }
        assert!(Reader::open(&dir.join("none.mp3"), Duration::ZERO).is_err());
        std::fs::write(dir.join("text.mp3"), "no music").unwrap();
        assert!(Reader::open(&dir.join("text.mp3"), Duration::ZERO).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn surround_keeps_every_speaker() {
        let six = [0.5, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(stereo(&six, 6), [0.3, 0.0]);
        let voice = stereo(&[0.0, 0.0, 0.5, 0.0, 0.0, 0.0], 6);
        assert!(voice[0] > 0.2 && voice[0] == voice[1]);
        assert_eq!(stereo(&[0.2], 1), [0.2, 0.2]);
    }
}

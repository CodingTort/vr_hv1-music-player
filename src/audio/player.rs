use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SampleRate, StreamConfig};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time as SymphoniaTime;
use tokio::sync::mpsc;

use super::spectrum::Live;
use crate::clock::Clock;

const OUTPUT_RATE: u32 = 48000;
const OUTPUT_CHANNELS: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug)]
pub enum AudioCommand {
    Play(PathBuf),
    Pause,
    Resume,
    Stop,
    Seek(Duration),
    SetVolume(f32),
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    Playing,
    Paused,
    Stopped,
    Progress {
        position: Duration,
        duration: Duration,
    },
    Error(String),
    TrackEnded,
}

pub struct AudioPlayer {
    pub cmd_tx: mpsc::UnboundedSender<AudioCommand>,
    /// The visualiser's bars.
    pub live: Arc<Live>,
    /// The position being heard, for anything that follows the song.
    pub clock: Arc<Clock>,
    event_rx: Option<mpsc::UnboundedReceiver<AudioEvent>>,
}

impl AudioPlayer {
    pub fn spawn() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let clock = Arc::new(Clock::default());
        clock.set_delay(QUEUED);
        let live = Arc::new(Live::new(clock.clone()));

        let (viz, time) = (live.clone(), clock.clone());
        std::thread::spawn(move || audio_thread(cmd_rx, event_tx, viz, time));
        let time = clock.clone();
        std::thread::spawn(move || watch_delay(&time));

        AudioPlayer {
            cmd_tx,
            live,
            clock,
            event_rx: Some(event_rx),
        }
    }

    pub fn send(&self, cmd: AudioCommand) {
        // The clock moves at once, so nothing that follows it lags behind.
        match &cmd {
            AudioCommand::Play(_) => self.clock.start(),
            AudioCommand::Seek(to) => self.clock.jump(*to),
            AudioCommand::Pause => self.clock.set_playing(false),
            AudioCommand::Resume => self.clock.set_playing(true),
            AudioCommand::Stop => {
                self.clock.set_playing(false);
                self.clock.jump(Duration::ZERO);
            }
            AudioCommand::SetVolume(_) => {}
        }
        let _ = self.cmd_tx.send(cmd);
    }

    /// Entrega o receptor de eventos uma única vez, para ser consumido pela
    /// subscription dirigida por canal.
    pub fn take_events(&mut self) -> mpsc::UnboundedReceiver<AudioEvent> {
        self.event_rx.take().expect("event receiver already taken")
    }
}

// ── Thread de áudio ──────────────────────────────────────────────────────────

fn audio_thread(
    mut cmd_rx: mpsc::UnboundedReceiver<AudioCommand>,
    event_tx: mpsc::UnboundedSender<AudioEvent>,
    live: Arc<Live>,
    clock: Arc<Clock>,
) {
    let host = cpal::default_host();
    let device = match host.default_output_device() {
        Some(d) => d,
        None => {
            let _ = event_tx.send(AudioEvent::Error("No audio device found".into()));
            return;
        }
    };

    let sample_format = device
        .default_output_config()
        .map(|c| c.sample_format())
        .unwrap_or(SampleFormat::F32);

    let stream_config = StreamConfig {
        channels: OUTPUT_CHANNELS,
        sample_rate: SampleRate(OUTPUT_RATE),
        buffer_size: cpal::BufferSize::Default,
    };

    let pcm: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(
        OUTPUT_RATE as usize * 2,
    )));

    // Compartilhados entre fill_output e o loop de comandos
    let paused: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let shared_vol: Arc<AtomicU32> = Arc::new(AtomicU32::new(0.8f32.to_bits()));
    let mut output = Output { pcm: pcm.clone(), paused: paused.clone(), volume: shared_vol.clone(), gain: None, live };

    let err_fn = |e| eprintln!("Erro stream: {e}");

    let stream = match sample_format {
        SampleFormat::I16 => {
            device.build_output_stream(
                &stream_config,
                move |data: &mut [i16], _| {
                    let mut tmp = vec![0f32; data.len()];
                    output.fill(&mut tmp);
                    for (d, s) in data.iter_mut().zip(tmp.iter()) {
                        *d = cpal::Sample::from_sample(*s);
                    }
                },
                err_fn,
                None,
            )
        }
        _ => device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _| output.fill(data),
            err_fn,
            None,
        ),
    };

    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            let _ = event_tx.send(AudioEvent::Error(format!("Build stream: {e}")));
            return;
        }
    };

    if let Err(e) = stream.play() {
        let _ = event_tx.send(AudioEvent::Error(format!("Stream play: {e}")));
        return;
    }

    let mut cancel: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let mut current_path: Option<PathBuf> = None;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        loop {
            match cmd_rx.recv().await {
                None => break,

                Some(AudioCommand::Stop) => {
                    cancel.store(true, Ordering::SeqCst);
                    paused.store(false, Ordering::SeqCst);
                    pcm.lock().unwrap().clear();
                    current_path = None;
                    let _ = event_tx.send(AudioEvent::Stopped);
                }

                Some(AudioCommand::Pause) => {
                    paused.store(true, Ordering::SeqCst);
                    let _ = event_tx.send(AudioEvent::Paused);
                }

                Some(AudioCommand::Resume) => {
                    paused.store(false, Ordering::SeqCst);
                    if current_path.is_some() {
                        let _ = event_tx.send(AudioEvent::Playing);
                    }
                }

                Some(AudioCommand::SetVolume(v)) => {
                    shared_vol.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
                }

                Some(AudioCommand::Seek(pos)) => {
                    if let Some(path) = current_path.clone() {
                        cancel.store(true, Ordering::SeqCst);
                        // A paused song stays paused at its new position.
                        pcm.lock().unwrap().clear();

                        let new_cancel = Arc::new(AtomicBool::new(false));
                        cancel = new_cancel.clone();

                        let pcm2 = pcm.clone();
                        let tx = event_tx.clone();
                        let flag = new_cancel;
                        let time = clock.clone();

                        tokio::task::spawn_blocking(move || {
                            match decode_file(&path, pcm2, tx.clone(), flag, &time, Some(pos)) {
                                Ok(true) => {
                                    let _ = tx.send(AudioEvent::TrackEnded);
                                }
                                Ok(false) => {}
                                Err(e) => {
                                    let _ = tx.send(AudioEvent::Error(e.to_string()));
                                }
                            }
                        });
                    }
                }

                Some(AudioCommand::Play(path)) => {
                    cancel.store(true, Ordering::SeqCst);
                    paused.store(false, Ordering::SeqCst);
                    pcm.lock().unwrap().clear();

                    let new_cancel = Arc::new(AtomicBool::new(false));
                    cancel = new_cancel.clone();
                    current_path = Some(path.clone());

                    let _ = event_tx.send(AudioEvent::Playing);

                    let pcm2 = pcm.clone();
                    let tx = event_tx.clone();
                    let flag = new_cancel;
                    let time = clock.clone();

                    tokio::task::spawn_blocking(move || {
                        match decode_file(&path, pcm2, tx.clone(), flag, &time, None) {
                            Ok(true) => {
                                let _ = tx.send(AudioEvent::TrackEnded);
                            }
                            Ok(false) => {}
                            Err(e) => {
                                let _ = tx.send(AudioEvent::Error(e.to_string()));
                            }
                        }
                    });
                }
            }
        }
    });
}

/// What the sound device pulls from. Volume is applied here, not a second
/// earlier when the samples are decoded: the slider answers at once.
struct Output {
    pcm: Arc<Mutex<VecDeque<f32>>>,
    paused: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    /// Glides to `volume`, so changing it doesn't click.
    gain: Option<f32>,
    live: Arc<Live>,
}

impl Output {
    fn fill(&mut self, output: &mut [f32]) {
        if self.paused.load(Ordering::SeqCst) {
            output.fill(0.0);
            self.live.hand_over(Instant::now(), output.chunks(OUTPUT_CHANNELS as usize).map(|_| 0.0));
            return;
        }
        let n = {
            let mut buf = self.pcm.lock().unwrap();
            let n = buf.len().min(output.len());
            for (o, s) in output.iter_mut().zip(buf.drain(..n)) {
                *o = s;
            }
            n
        };
        output[n..].fill(0.0);
        self.live.hand_over(Instant::now(), output.chunks(OUTPUT_CHANNELS as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32));
        let target = f32::from_bits(self.volume.load(Ordering::Relaxed));
        let mut gain = self.gain.unwrap_or(target);
        for frame in output.chunks_mut(OUTPUT_CHANNELS as usize) {
            gain += (target - gain) * 0.002;
            for s in frame {
                *s *= gain;
            }
        }
        self.gain = Some(gain);
    }
}

// ── From here to the ear ─────────────────────────────────────────────────────

/// cpal keeps this much sound waiting in the device's buffer.
const QUEUED: Duration = Duration::from_millis(100);

/// Keeps the clock's delay right, also when another output takes over.
fn watch_delay(clock: &Clock) {
    loop {
        clock.set_delay(QUEUED + output_delay().unwrap_or_default());
        std::thread::sleep(Duration::from_secs(5));
        while !clock.is_playing() {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// What the sound output itself takes, as PipeWire knows it: some 20 ms for a
/// cable, 200 ms for Bluetooth.
fn output_delay() -> Option<Duration> {
    let run = |program: &str, arg: &str| std::process::Command::new(program).arg(arg).stderr(std::process::Stdio::null()).output().ok().map(|o| o.stdout);
    let sink = String::from_utf8(run("pactl", "get-default-sink")?).ok()?;
    parse_delay(&run("pw-dump", sink.trim())?)
}

fn parse_delay(dump: &[u8]) -> Option<Duration> {
    let nodes: Vec<serde_json::Value> = serde_json::from_slice(dump).ok()?;
    let latency = nodes.iter().find_map(|n| n["info"]["params"]["Latency"].as_array()?.iter().find(|l| l["direction"] == "Input"))?;
    let part = |name: &str| latency[name].as_f64().unwrap_or(0.0);
    // Counted in PipeWire's cycles (normally 1024 samples), samples and time.
    let secs = (part("minQuantum") * 1024.0 + part("minRate")) / OUTPUT_RATE as f64 + part("minNs") / 1e9;
    // (No output is a second behind; more would be nonsense.)
    Some(Duration::from_secs_f64(secs.clamp(0.0, 0.8)))
}

// ── Decode ───────────────────────────────────────────────────────────────────

/// Retorna Ok(true) se a faixa terminou normalmente, Ok(false) se foi cancelada.
fn decode_file(
    path: &PathBuf,
    pcm: Arc<Mutex<VecDeque<f32>>>,
    event_tx: mpsc::UnboundedSender<AudioEvent>,
    cancel: Arc<AtomicBool>,
    clock: &Clock,
    seek_to: Option<Duration>,
) -> Result<bool> {
    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let fmt_opts = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
        .map_err(|e| anyhow!("Formato não suportado: {e}"))?;

    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("Nenhuma faixa de áudio"))?;

    let track_id = track.id;
    let time_base = track.codec_params.time_base;
    let n_frames = track.codec_params.n_frames;
    let file_rate = track.codec_params.sample_rate.unwrap_or(44100);

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Decoder: {e}"))?;

    // Total length, when the file states it. Some don't (e.g. a FLAC written
    // to a pipe): Progress then carries a zero duration and the app falls
    // back to the length from the tags.
    let duration = match (time_base, n_frames) {
        (Some(tb), Some(nf)) => {
            Duration::from_secs_f64(nf as f64 * tb.numer as f64 / tb.denom as f64)
        }
        _ => Duration::ZERO,
    };

    // Reports what the device has been given, not what has been decoded: up to
    // a second of audio waits in `pcm` (`pending` frames). The event carries
    // the position being heard, at most every 100 ms: fine-grained enough for
    // synced lyrics to switch lines on time, without one event per packet
    // (~38/s for MP3).
    let epoch = clock.epoch();
    let mut next_emit = Duration::ZERO;
    let mut report = |decoded: u64, pending: u64| {
        let handed = Duration::from_secs_f64(decoded.saturating_sub(pending) as f64 / OUTPUT_RATE as f64);
        clock.report(epoch, handed, duration);
        if handed >= next_emit {
            let _ = event_tx.send(AudioEvent::Progress { position: clock.position(), duration });
            next_emit = handed + Duration::from_millis(100);
        }
    };

    let mut sample_count = if let Some(pos) = seek_to {
        let seek_time = SymphoniaTime {
            seconds: pos.as_secs(),
            frac: pos.subsec_nanos() as f64 / 1_000_000_000.0,
        };
        format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: seek_time,
                    track_id: None,
                },
            )
            .ok();
        decoder.reset();
        (pos.as_secs_f64() * OUTPUT_RATE as f64) as u64
    } else {
        0u64
    };

    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(_)) => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(anyhow!("Packet: {e}")),
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(anyhow!("Decode: {e}")),
        };

        let spec = *decoded.spec();
        let n_channels = spec.channels.count();

        let mut conv = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        conv.copy_interleaved_ref(decoded);
        let raw = conv.samples();

        let stereo: Vec<f32> = match n_channels {
            1 => raw.iter().flat_map(|&s| [s, s]).collect(),
            2 => raw.to_vec(),
            n => raw
                .chunks(n)
                .flat_map(|ch| {
                    let l = ch.first().copied().unwrap_or(0.0);
                    let r = ch.get(1).copied().unwrap_or(0.0);
                    [l, r]
                })
                .collect(),
        };

        let samples = if file_rate != OUTPUT_RATE {
            resample_stereo(&stereo, file_rate, OUTPUT_RATE)
        } else {
            stereo
        };

        sample_count += samples.len() as u64 / 2;
        // This packet is counted but not queued yet.
        report(sample_count, (pcm.lock().unwrap().len() + samples.len()) as u64 / 2);

        loop {
            if cancel.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let pending = pcm.lock().unwrap().len();
            if pending < OUTPUT_RATE as usize * 2 {
                break;
            }
            report(sample_count, (pending + samples.len()) as u64 / 2);
            std::thread::sleep(Duration::from_millis(10));
        }

        pcm.lock().unwrap().extend(samples);
    }

    // Let the buffered tail play out before reporting the end: the next
    // track's Play clears `pcm`, which used to cut off the last second.
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let pending = pcm.lock().unwrap().len() as u64 / 2;
        report(sample_count, pending);
        if pending == 0 {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn resample_stereo(input: &[f32], in_rate: u32, out_rate: u32) -> Vec<f32> {
    let ratio = in_rate as f64 / out_rate as f64;
    let in_frames = input.len() / 2;
    let out_frames = (in_frames as f64 / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(out_frames * 2);

    for i in 0..out_frames {
        let src = i as f64 * ratio;
        let idx = src as usize;
        let frac = (src - idx as f64) as f32;

        let l0 = input.get(idx * 2).copied().unwrap_or(0.0);
        let l1 = input.get(idx * 2 + 2).copied().unwrap_or(l0);
        let r0 = input.get(idx * 2 + 1).copied().unwrap_or(0.0);
        let r1 = input.get(idx * 2 + 3).copied().unwrap_or(r0);

        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::parse_delay;
    use std::time::Duration;

    #[test]
    fn reads_how_long_an_output_takes() {
        let node = |latency: &str| format!(r#"[{{"id": 5, "info": {{"params": {{"Latency": [{{"direction": "Output", "minNs": 9}}, {latency}]}}}}}}]"#);
        let usb = node(r#"{"direction": "Input", "minQuantum": 1.0, "minRate": 512, "minNs": 0}"#);
        assert_eq!(parse_delay(usb.as_bytes()), Some(Duration::from_millis(32)));
        let bluetooth = node(r#"{"direction": "Input", "minQuantum": 0.0, "minRate": 0, "minNs": 200000000}"#);
        assert_eq!(parse_delay(bluetooth.as_bytes()), Some(Duration::from_millis(200)));
        // No such device, or no PipeWire.
        assert_eq!(parse_delay(b"[]"), None);
        assert_eq!(parse_delay(b""), None);
    }
}

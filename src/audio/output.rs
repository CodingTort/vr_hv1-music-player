//! The sound device: opening it, choosing it, and how late it is.

use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, SampleFormat, SizedSample, StreamConfig};

use super::dsp::{Resampler, RATE};
use super::mixer::Playing;
use crate::clock::Clock;

pub struct Output {
    _stream: cpal::Stream,
    broken: Arc<AtomicBool>,
    /// Which device it is, to notice when another becomes the usual one.
    device: Option<String>,
}

/// Sound waiting in the device's buffer.
const QUEUED: Duration = Duration::from_millis(100);

impl Output {
    /// Opens the device of this name, or the system's usual one.
    pub fn open(wanted: &str, playing: impl Fn() -> Playing) -> Result<Output, String> {
        let host = cpal::default_host();
        let named = |d: &cpal::Device| !wanted.is_empty() && d.description().is_ok_and(|n| n.name() == wanted);
        let chosen = if cfg!(target_os = "linux") { None } else { host.output_devices().ok().and_then(|mut all| all.find(named)) };
        let device = chosen.or_else(|| host.default_output_device()).ok_or("no sound output was found")?;
        let id = id_of(&device);
        // As the player has it, if the device can take that; else its own way.
        let usual = StreamConfig { channels: 2, sample_rate: RATE, buffer_size: BufferSize::Fixed(QUEUED.as_millis() as u32 * RATE / 1000 / if cfg!(target_os = "linux") { 2 } else { 1 }) };
        let plain = StreamConfig { buffer_size: BufferSize::Default, ..usual };
        let broken = Arc::new(AtomicBool::new(false));
        let mut error = String::new();
        let own = device.default_output_config().ok().map(|c| (c.config(), c.sample_format()));
        let ways = [Some((usual, SampleFormat::F32)), Some((plain, SampleFormat::F32)), Some((usual, SampleFormat::I16)), own];
        for (config, format) in ways.into_iter().flatten() {
            let feed = Feed::new(playing(), config);
            let built = match format {
                SampleFormat::F32 => build::<f32>(&device, config, feed, &broken),
                SampleFormat::I32 => build::<i32>(&device, config, feed, &broken),
                SampleFormat::I16 => build::<i16>(&device, config, feed, &broken),
                SampleFormat::U16 => build::<u16>(&device, config, feed, &broken),
                _ => continue,
            };
            match built.and_then(|s| s.play().map(|_| s)) {
                Ok(stream) => return Ok(Output { _stream: stream, broken, device: id }),
                Err(e) => error = e.to_string(),
            }
        }
        Err(error)
    }

    /// The device is gone, or the system has another usual one now.
    pub fn is_stale(&self, wanted: &str) -> bool {
        if self.broken.load(Ordering::Relaxed) {
            return true;
        }
        // On Linux the sound server moves the player over by itself.
        !cfg!(target_os = "linux") && {
            let host = cpal::default_host();
            let device = match wanted {
                "" => host.default_output_device(),
                name => host.output_devices().ok().and_then(|mut all| all.find(|d| d.description().is_ok_and(|n| n.name() == name))),
            };
            device.is_some_and(|d| id_of(&d) != self.device)
        }
    }
}

fn id_of(device: &cpal::Device) -> Option<String> {
    device.id().ok().map(|id| id.to_string())
}

fn build<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: StreamConfig, mut feed: Feed, broken: &Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error> {
    let broken = broken.clone();
    let on_error = move |e: cpal::Error| {
        use cpal::ErrorKind::*;
        if matches!(e.kind(), DeviceNotAvailable | StreamInvalidated | DeviceChanged | HostUnavailable | BackendError) {
            broken.store(true, Ordering::Relaxed);
        }
    };
    device.build_output_stream(config, move |out: &mut [T], _| feed.fill(out), on_error, None)
}

/// Brings the player's sound into the form the device wants.
struct Feed {
    playing: Playing,
    channels: usize,
    resampler: Option<Resampler>,
    block: Vec<f32>,
    /// Resampled sound for the next time.
    ready: Vec<f32>,
}

impl Feed {
    fn new(playing: Playing, config: StreamConfig) -> Feed {
        let step = RATE as f64 / config.sample_rate as f64;
        Feed { playing, channels: config.channels.max(1) as usize, resampler: (step != 1.0).then(|| Resampler::new(step)), block: Vec::new(), ready: Vec::new() }
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T]) {
        let frames = out.len() / self.channels;
        match &mut self.resampler {
            None => {
                self.ready.resize(frames * 2, 0.0);
                self.playing.fill(&mut self.ready);
            }
            Some(r) => {
                while self.ready.len() < frames * 2 {
                    self.block.resize(1024, 0.0);
                    self.playing.fill(&mut self.block);
                    self.ready.extend(r.run(&self.block));
                }
            }
        }
        for (o, s) in out.chunks_exact_mut(self.channels).zip(self.ready.chunks_exact(2)) {
            match o {
                [mono] => *mono = T::from_sample((s[0] + s[1]) * 0.5),
                [l, r, others @ ..] => {
                    (*l, *r) = (T::from_sample(s[0]), T::from_sample(s[1]));
                    others.fill(T::EQUILIBRIUM);
                }
                [] => {}
            }
        }
        self.ready.drain(..frames * 2);
    }
}

// ── Choosing ─────────────────────────────────────────────────────────────────

/// The sound outputs there are: what to keep in the settings, and its name.
/// (Takes a moment: not for the window's thread.)
pub fn outputs() -> Vec<(String, String)> {
    if cfg!(target_os = "linux") {
        return sinks();
    }
    let all = cpal::default_host().output_devices().map(|all| all.filter_map(|d| Some(d.description().ok()?.name().to_string())).collect()).unwrap_or_else(|_| Vec::new());
    all.into_iter().map(|n: String| (n.clone(), n)).collect()
}

/// What a program prints, or `None` if it isn't there or fails.
fn said(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let out = crate::system::command(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then_some(out.stdout)
}

fn sinks() -> Vec<(String, String)> {
    let Some(list) = said("pactl", &["-f", "json", "list", "sinks"]).and_then(|o| serde_json::from_slice::<Vec<serde_json::Value>>(&o).ok()) else { return Vec::new() };
    let text = |v: &serde_json::Value, key: &str| v[key].as_str().unwrap_or_default().to_string();
    list.iter().map(|s| (text(s, "name"), text(s, "description"))).filter(|(name, _)| !name.is_empty()).collect()
}

/// Sends the player's sound to this output (Linux: the sound server does it).
/// Empty: back to the usual one.
pub fn move_to(sink: &str) {
    let list = |what| said("pactl", &["-f", "json", "list", what]).and_then(|o| serde_json::from_slice::<Vec<serde_json::Value>>(&o).ok());
    let me = std::process::id().to_string();
    let is_mine = |v: &serde_json::Value| v["properties"]["application.process.id"].as_str() == Some(&me);
    // (The server hears of a new stream a moment after it was opened.)
    for _ in 0..10 {
        // Either the stream itself says whose it is, or its client does.
        let (Some(streams), Some(clients)) = (list("sink-inputs"), list("clients")) else { return };
        let my_clients: Vec<String> = clients.iter().filter(|c| is_mine(c)).map(|c| c["index"].to_string()).collect();
        let mine = |v: &&serde_json::Value| is_mine(v) || v["client"].as_str().is_some_and(|c| my_clients.iter().any(|m| m == c));
        if let Some(index) = streams.iter().find(mine).and_then(|v| v["index"].as_u64()) {
            said("pactl", &["move-sink-input", &index.to_string(), if sink.is_empty() { "@DEFAULT_SINK@" } else { sink }]);
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

// ── How late it is ───────────────────────────────────────────────────────────

/// Keeps the clock's delay right, also when another output takes over.
pub fn watch_delay(clock: &Clock, sink: &std::sync::Mutex<String>) {
    loop {
        let chosen = sink.lock().unwrap().clone();
        clock.set_delay(QUEUED + output_delay(&chosen).unwrap_or_default());
        std::thread::sleep(Duration::from_secs(5));
        while !clock.is_playing() {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// What the sound output itself takes, as PipeWire knows it: some 20 ms for a
/// cable, 200 ms for Bluetooth.
fn output_delay(chosen: &str) -> Option<Duration> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let sink = match chosen {
        "" => String::from_utf8(said("pactl", &["get-default-sink"])?).ok()?,
        name => name.to_string(),
    };
    parse_delay(&said("pw-dump", &[sink.trim()])?)
}

fn parse_delay(dump: &[u8]) -> Option<Duration> {
    let nodes: Vec<serde_json::Value> = serde_json::from_slice(dump).ok()?;
    let latency = nodes.iter().find_map(|n| n["info"]["params"]["Latency"].as_array()?.iter().find(|l| l["direction"] == "Input"))?;
    let part = |name: &str| latency[name].as_f64().unwrap_or(0.0);
    // Counted in PipeWire's cycles (normally 1024 samples), samples and time.
    let secs = (part("minQuantum") * 1024.0 + part("minRate")) / RATE as f64 + part("minNs") / 1e9;
    // (No output is a second behind; more would be nonsense.)
    Some(Duration::from_secs_f64(secs.clamp(0.0, 0.8)))
}

#[cfg(test)]
mod tests {
    use super::*;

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

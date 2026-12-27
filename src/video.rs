//! The music video of the song that is playing.
//!
//! The sound always comes from the song's own file: only the picture is
//! streamed, and each frame is shown when the playback clock reaches it. So
//! switching between song and video never interrupts the music, and nothing
//! is saved to disk. yt-dlp finds the streams, ffmpeg decodes them.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::clock::Clock;

// ── What can be streamed ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Format {
    /// As YouTube names it: 1080 for "1080p".
    pub quality: u32,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub url: String,
    headers: String,
    /// YouTube refuses some links until this moment (seconds since 1970).
    opens: u64,
    /// In bytes; 0 if unknown.
    size: u64,
}

impl Format {
    pub fn label(&self) -> String {
        let name = match self.quality {
            4320 => "8K",
            2160 => "4K",
            _ => "",
        };
        let fps = if self.fps > 31.0 { format!("{:.0}", self.fps) } else { String::new() };
        if name.is_empty() { format!("{}p{fps}", self.quality) } else { format!("{name}{}{fps}", if fps.is_empty() { "" } else { " " }) }
    }

    /// The same video for a terminal: tiny, and no more than 30 pictures a
    /// second.
    pub fn scaled(&self, width: u32, height: u32) -> Format {
        Format { width: width.max(2) & !1, height: height.max(2) & !1, fps: self.fps.min(30.0), ..self.clone() }
    }
}

#[derive(Deserialize, Default)]
struct RawVideo {
    #[serde(default)]
    formats: Vec<RawFormat>,
    #[serde(default)]
    subtitles: HashMap<String, Vec<RawCaption>>,
    language: Option<String>,
}

#[derive(Deserialize)]
struct RawCaption {
    ext: Option<String>,
    url: Option<String>,
}

/// What yt-dlp says about a video.
#[derive(Debug, Default)]
pub struct Info {
    /// Best first.
    pub formats: Vec<Format>,
    /// Subtitles people wrote (no automatic ones): (language, link).
    pub captions: Vec<(String, String)>,
    pub language: Option<String>,
}

#[derive(Deserialize)]
struct RawFormat {
    url: Option<String>,
    protocol: Option<String>,
    vcodec: Option<String>,
    acodec: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f32>,
    format_note: Option<String>,
    dynamic_range: Option<String>,
    available_at: Option<f64>,
    filesize: Option<u64>,
    #[serde(default)]
    http_headers: HashMap<String, String>,
}

/// One stream per quality, best first: the codec that is lightest to decode
/// (H.264 up to 1080p, VP9 above; AV1 costs about twice as much).
fn choose(formats: Vec<RawFormat>) -> Vec<Format> {
    let mut best: HashMap<u32, (u8, Format)> = HashMap::new();
    for f in formats {
        let codec = f.vcodec.as_deref().unwrap_or("none");
        if codec == "none" || f.acodec.as_deref().is_some_and(|a| a != "none") || f.protocol.as_deref() != Some("https") {
            continue;
        }
        if f.dynamic_range.as_deref().is_some_and(|d| d != "SDR") {
            continue; // HDR needs tone mapping to look right
        }
        let (Some(url), Some(width), Some(height)) = (f.url, f.width, f.height) else { continue };
        let note: String = f.format_note.unwrap_or_default().chars().take_while(char::is_ascii_digit).collect();
        let quality = note.parse().unwrap_or(width.min(height));
        let rank = match (codec.get(..4).unwrap_or(codec), quality <= 1080) {
            ("avc1", true) => 0,
            ("vp9" | "vp09", _) => 1,
            ("avc1", false) => 2,
            _ => 3,
        };
        let headers = f.http_headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        let format = Format { quality, width: width & !1, height: height & !1, fps: f.fps.unwrap_or(30.0).clamp(1.0, 120.0), url, headers, opens: f.available_at.unwrap_or(0.0) as u64, size: f.filesize.unwrap_or(0) };
        match best.get(&quality) {
            Some((r, _)) if *r <= rank => {}
            _ => {
                best.insert(quality, (rank, format));
            }
        }
    }
    let mut list: Vec<Format> = best.into_values().map(|(_, f)| f).collect();
    list.sort_by_key(|f| std::cmp::Reverse(f.quality));
    list
}

/// The stream for a chosen quality: that one or the next best below it. 0
/// picks the smallest that fills `needed` pixels of height.
pub fn pick(formats: &[Format], quality: u32, needed: f32) -> Option<&Format> {
    if quality == 0 {
        let enough = |f: &&Format| f.height as f32 >= needed * 0.9 && f.quality <= 2160;
        return formats.iter().rev().find(enough).or_else(|| formats.iter().find(|f| f.quality <= 2160)).or(formats.first());
    }
    formats.iter().find(|f| f.quality <= quality).or(formats.last())
}

type Found = (Instant, Arc<Info>);
/// Videos looked up this session. Their links work for about six hours.
static KNOWN: Mutex<Option<HashMap<String, Found>>> = Mutex::new(None);
const LINKS_LAST: Duration = Duration::from_secs(5 * 60 * 60);

/// How often new links are asked for before a video counts as failed: YouTube
/// refuses some of those it has just given out.
pub const TRIES: u8 = 3;

pub fn forget(id: &str) {
    if let Some(k) = KNOWN.lock().unwrap().as_mut() {
        k.remove(id);
    }
}

/// What yt-dlp knows about a video.
async fn ask(id: &str, how: &[&str]) -> Result<RawVideo, String> {
    let cfg = crate::config::get();
    let run = crate::system::async_command(&cfg.yt_dlp_path)
        .args(["--no-warnings", "--ignore-config", "--no-playlist", "-J"])
        .args(how)
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(30), run)
        .await
        .map_err(|_| "YouTube took too long to answer".to_string())?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "Videos need yt-dlp, which this computer doesn't have yet".to_string(),
            _ => format!("could not run yt-dlp: {e}"),
        })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("yt-dlp failed");
        return Err(crate::youtube::plain_error(last));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("could not read yt-dlp's answer: {e}"))
}

/// Looks up a YouTube video; at once if it was looked up before.
pub async fn info(id: &str) -> Result<Arc<Info>, String> {
    // Lyrics and video may ask at the same time: one of them does the work.
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    if let Some((at, f)) = KNOWN.lock().unwrap().get_or_insert_default().get(id) {
        if at.elapsed() < LINKS_LAST {
            return Ok(f.clone());
        }
    }
    // Two ways at once. Asking the way an Apple headset does takes half the
    // time, but YouTube refuses some of its links after the first megabyte.
    // Then yt-dlp's own choice of ways counts.
    let quick = async {
        let found = read(ask(id, &["--extractor-args", "youtube:player_client=visionos;skip=hls,dash,translated_subs"]).await.ok()?);
        let largest = found.formats.iter().max_by_key(|f| f.size)?;
        opens_to_the_end(largest).await.then_some(found)
    };
    let info = Arc::new(tokio::select! {
        Some(found) = quick => found,
        raw = ask(id, &[]) => read(raw?),
    });
    KNOWN.lock().unwrap().get_or_insert_default().insert(id.to_string(), (Instant::now(), info.clone()));
    Ok(info)
}

async fn opens_to_the_end(f: &Format) -> bool {
    let last = f.size.saturating_sub(1);
    let mut curl = crate::system::async_command("curl");
    curl.args(["-s", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }, "-w", "%{http_code}", "--max-time", "4", "-r", &format!("{last}-{last}")]);
    for h in f.headers.lines() {
        curl.args(["-H", h]);
    }
    let out = curl.arg(&f.url).stdin(Stdio::null()).kill_on_drop(true).output().await;
    out.is_ok_and(|o| o.stdout == b"206")
}

fn read(raw: RawVideo) -> Info {
    let mut captions: Vec<(String, String)> = raw
        .subtitles
        .into_iter()
        .filter(|(lang, _)| lang != "live_chat")
        .filter_map(|(lang, files)| Some((lang, files.into_iter().find(|f| f.ext.as_deref() == Some("json3"))?.url?)))
        .collect();
    captions.sort();
    Info { formats: choose(raw.formats), captions, language: raw.language }
}

// ── Decoding ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pixels {
    /// Full brightness plane, then half-size colour pairs: what the GPU gets.
    Nv12,
    #[allow(dead_code)] // only the terminal client uses it
    Rgb,
}

impl Pixels {
    fn size(self, w: u32, h: u32) -> usize {
        match self {
            Pixels::Nv12 => (w * h * 3 / 2) as usize,
            Pixels::Rgb => (w * h * 3) as usize,
        }
    }
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// When it is due, on the song's clock.
    pub at: Duration,
    pub data: Vec<u8>,
    /// Different for every frame.
    pub serial: u64,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame {}×{} at {:?}", self.width, self.height, self.at)
    }
}

#[derive(Default)]
struct Feed {
    frames: Mutex<VecDeque<Frame>>,
    /// Signalled when a frame is taken, or to stop.
    changed: Condvar,
    stop: AtomicBool,
    ended: AtomicBool,
    error: Mutex<Option<String>>,
    /// Milliseconds from starting to the first frame.
    ready_ms: AtomicU64,
    /// Buffers to use again: a 1080p frame is 3 MB.
    spare: Mutex<Vec<Vec<u8>>>,
}

/// An ffmpeg running from some point of the video. Stops when dropped.
struct Decoder {
    feed: Arc<Feed>,
    child: Arc<Mutex<Option<Child>>>,
}

static SERIAL: AtomicU64 = AtomicU64::new(1);

impl Decoder {
    /// `playing`: the song goes on meanwhile, so a late start skips ahead.
    fn start(source: &Source, from: Duration, playing: bool) -> Decoder {
        let feed = Arc::new(Feed::default());
        let child = Arc::new(Mutex::new(None));
        let (f, c, s) = (feed.clone(), child.clone(), source.clone());
        std::thread::spawn(move || {
            let began = Instant::now();
            let stopped = || f.stop.load(Ordering::SeqCst);
            let attempt = |from| {
                let result = decode(&s, from, &f, &c);
                let child = c.lock().unwrap().take();
                if let Some(mut child) = child {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                result
            };
            let mut result = attempt(from);
            // A new link that isn't open yet: knock again.
            while result.is_err() && !stopped() && unix_now() < s.format.opens + 3 {
                std::thread::sleep(Duration::from_millis(400));
                result = attempt(if playing { from + began.elapsed() } else { from });
            }
            if let (Err(e), false) = (result, stopped()) {
                *f.error.lock().unwrap() = Some(e);
            }
            f.ended.store(true, Ordering::SeqCst);
        });
        Decoder { feed, child }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // Under the lock, or the thread could miss it on its way to sleep.
        let frames = self.feed.frames.lock().unwrap();
        self.feed.stop.store(true, Ordering::SeqCst);
        drop(frames);
        self.feed.changed.notify_all();
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn decode(s: &Source, from: Duration, feed: &Feed, slot: &Mutex<Option<Child>>) -> Result<(), String> {
    let began = Instant::now();
    let f = &s.format;
    // On a frame's own time, or the first one would be shown a little early.
    let from = Duration::from_secs_f64((from.as_secs_f64() * f.fps as f64 - 0.01).ceil().max(0.0) / f.fps as f64);
    let mut cmd = crate::system::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if s.hardware {
        cmd.args(["-hwaccel", "auto"]);
    }
    // A few threads are plenty, and keep latency and memory low.
    cmd.args(["-threads", "4"]);
    if f.url.starts_with("http") {
        cmd.args(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "4", "-headers", &f.headers]);
    }
    let format = match s.pixels {
        Pixels::Nv12 => "nv12",
        Pixels::Rgb => "rgb24",
    };
    cmd.args(["-ss", &format!("{:.3}", from.as_secs_f64()), "-i", &f.url, "-map", "0:v:0", "-an", "-sn"])
        .args(["-vf", &format!("fps={},scale={}:{}:flags=fast_bilinear", f.fps, f.width, f.height)])
        .args(["-pix_fmt", format, "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "Videos need ffmpeg, which this computer doesn't have yet".to_string(),
        _ => format!("could not run ffmpeg: {e}"),
    })?;
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else { return Err("ffmpeg has no output".into()) };
    *slot.lock().unwrap() = Some(child);
    if feed.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    // A bigger pipe: a frame arrives in a few reads instead of fifty.
    // SAFETY: a plain fcntl on a pipe we own; failing changes nothing.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&out), libc::F_SETPIPE_SZ, 1 << 20);
    }

    let size = s.pixels.size(f.width, f.height);
    // About a third of a second ahead, less for very large pictures.
    let ahead = if size > 6_000_000 { 4 } else { 10 };
    let step = 1.0 / f.fps as f64;
    for i in 0u64.. {
        let mut data = feed.spare.lock().unwrap().pop().unwrap_or_default();
        data.resize(size, 0);
        if out.read_exact(&mut data).is_err() {
            let mut text = String::new();
            let _ = err.read_to_string(&mut text);
            let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
            // No picture at all is a failure; otherwise it's the video's end.
            return if i == 0 && !line.is_empty() { Err(line) } else { Ok(()) };
        }
        if i == 0 {
            feed.ready_ms.store(began.elapsed().as_millis() as u64, Ordering::SeqCst);
        }
        let at = from + Duration::from_secs_f64(i as f64 * step);
        let frame = Frame { width: f.width, height: f.height, at, data, serial: SERIAL.fetch_add(1, Ordering::Relaxed) };
        let mut frames = feed.frames.lock().unwrap();
        while frames.len() >= ahead && !feed.stop.load(Ordering::SeqCst) {
            frames = feed.changed.wait(frames).unwrap();
        }
        if feed.stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        frames.push_back(frame);
    }
    Ok(())
}

// ── Following the song ────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub format: Format,
    pub pixels: Pixels,
    pub hardware: bool,
    /// Holds the picture back, for headphones that play late (milliseconds).
    pub delay_ms: i32,
}

/// Keeps the right frame at hand for whoever draws it.
pub struct Screen {
    clock: Arc<Clock>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    source: Option<Source>,
    /// Feeding the picture now.
    live: Option<Decoder>,
    /// Started after a seek or a change of quality; takes over once it has a
    /// picture, so the old one stays up until then.
    next: Option<Decoder>,
    shown: Option<Arc<Frame>>,
    epoch: u64,
    /// How long a decoder takes to deliver, learnt as we go.
    lead: Duration,
    restarted: Option<Instant>,
    error: Option<String>,
}

/// A picture this far behind the sound starts over instead of catching up.
const TOO_LATE: Duration = Duration::from_secs(2);

impl Screen {
    pub fn new(clock: Arc<Clock>) -> Self {
        Screen { clock, state: Mutex::new(State { lead: Duration::from_millis(450), ..State::default() }) }
    }

    /// Starts, or switches to, this video. `None` turns the picture off.
    pub fn play(&self, source: Option<Source>) {
        let mut st = self.state.lock().unwrap();
        if st.source == source {
            return;
        }
        // Another quality of the same picture: keep it up meanwhile.
        st.error = None;
        st.source = source;
        st.next = None;
        if st.source.is_none() {
            st.live = None;
            st.shown = None;
        } else {
            self.restart(&mut st);
        }
    }

    /// Forgets the last picture, so that the next song doesn't start with it.
    pub fn blank(&self) {
        let mut st = self.state.lock().unwrap();
        (st.live, st.next, st.shown, st.source, st.error) = (None, None, None, None, None);
    }

    pub fn shown(&self) -> Option<Arc<Frame>> {
        self.state.lock().unwrap().shown.clone()
    }

    pub fn take_error(&self) -> Option<String> {
        self.state.lock().unwrap().error.take()
    }

    /// The point of the video that belongs to what is being heard.
    fn target(&self, st: &State) -> Duration {
        let delay = st.source.as_ref().map_or(0, |s| s.delay_ms) as i64;
        let ms = self.clock.position().as_micros() as i64 - delay * 1000;
        Duration::from_micros(ms.max(0) as u64)
    }

    fn restart(&self, st: &mut State) {
        let Some(source) = &st.source else { return };
        // Aim for where the song will be once the first frame is ready.
        let lead = if self.clock.is_playing() { st.lead } else { Duration::ZERO };
        st.next = Some(Decoder::start(source, self.target(st) + lead, self.clock.is_playing()));
        st.epoch = self.clock.epoch();
        st.restarted = Some(Instant::now());
    }

    /// Moves on to the frame that is due. Returns how long it stays right, or
    /// `None` when nothing will change by itself (paused).
    pub fn tick(&self) -> Option<Duration> {
        let mut st = self.state.lock().unwrap();
        st.source.as_ref()?;
        if st.epoch != self.clock.epoch() {
            self.restart(&mut st);
        }
        let playing = self.clock.is_playing();
        let target = self.target(&st);

        // Hand over to the new decoder when its first frame is due.
        let first = st.next.as_ref().and_then(|d| d.feed.frames.lock().unwrap().front().map(|f| f.at));
        if let Some(first) = first {
            if first <= target + Duration::from_millis(20) || !playing {
                st.live = st.next.take();
                let took = st.live.as_ref().map_or(0, |d| d.feed.ready_ms.load(Ordering::SeqCst));
                st.lead = (st.lead.mul_f32(0.6) + Duration::from_millis(took).mul_f32(0.4)).clamp(Duration::from_millis(200), Duration::from_secs(4));
            }
        } else if let Some(e) = st.next.as_ref().and_then(|d| d.feed.error.lock().unwrap().take()) {
            (st.error, st.next, st.live, st.source, st.shown) = (Some(e), None, None, None, None);
            return None;
        }

        let mut wait = Duration::from_millis(60);
        let mut late = false;
        let st = &mut *st;
        if let Some(live) = &st.live {
            let mut frames = live.feed.frames.lock().unwrap();
            let had = frames.len();
            let mut newest = None;
            while frames.front().is_some_and(|f| f.at <= target + Duration::from_millis(4) || (!playing && newest.is_none() && st.shown.is_none())) {
                if let Some(old) = newest.replace(frames.pop_front().unwrap()) {
                    live.feed.spare.lock().unwrap().push(old.data);
                }
            }
            let due = frames.front().map(|f| f.at);
            let ended = live.feed.ended.load(Ordering::SeqCst);
            if frames.len() < had {
                live.feed.changed.notify_all();
            }
            drop(frames);
            if let Some(frame) = newest {
                late = frame.at + TOO_LATE < target;
                if let Some(Ok(old)) = st.shown.replace(Arc::new(frame)).map(Arc::try_unwrap) {
                    live.feed.spare.lock().unwrap().push(old.data);
                }
            } else if due.is_none() && !ended {
                // Nothing decoded: is the picture far behind by now?
                late = st.shown.as_ref().is_some_and(|f| f.at + TOO_LATE < target);
            }
            wait = match due {
                Some(at) => at.saturating_sub(target).max(Duration::from_millis(3)),
                None if ended => return None,
                None => Duration::from_millis(15),
            };
        }
        if late && playing && st.next.is_none() && st.restarted.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            st.lead = (st.lead + Duration::from_millis(500)).min(Duration::from_secs(4));
            self.restart(st);
        }
        if !playing && st.next.is_none() && st.shown.is_some() {
            return None;
        }
        Some(wait.min(Duration::from_millis(250)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(quality: u32, fps: f32) -> Format {
        Format { quality, width: quality * 16 / 9, height: quality, fps, url: String::new(), headers: String::new(), opens: 0, size: 0 }
    }

    #[test]
    fn lists_one_light_stream_per_quality() {
        let json = r#"{"formats":[
            {"url":"a","protocol":"https","vcodec":"none","acodec":"opus"},
            {"url":"b","protocol":"m3u8_native","vcodec":"avc1.64","acodec":"none","width":1920,"height":1080,"fps":24,"format_note":"1080p"},
            {"url":"av1","protocol":"https","vcodec":"av01.0","acodec":"none","width":1920,"height":1080,"fps":24,"format_note":"1080p"},
            {"url":"h264","protocol":"https","vcodec":"avc1.64","acodec":"none","width":1920,"height":1080,"fps":24,"format_note":"1080p","http_headers":{"User-Agent":"x"}},
            {"url":"4k-av1","protocol":"https","vcodec":"av01.0","acodec":"none","width":3840,"height":2160,"fps":60,"format_note":"2160p60"},
            {"url":"4k-vp9","protocol":"https","vcodec":"vp9","acodec":"none","width":3840,"height":2160,"fps":60,"format_note":"2160p60"},
            {"url":"hdr","protocol":"https","vcodec":"vp09.02","acodec":"none","width":2560,"height":1440,"fps":60,"format_note":"1440p60 HDR","dynamic_range":"HDR10"},
            {"url":"wide","protocol":"https","vcodec":"avc1","acodec":"none","width":854,"height":357,"fps":25,"format_note":"480p"}]}"#;
        let raw: RawVideo = serde_json::from_str(json).unwrap();
        let list = choose(raw.formats);
        let got: Vec<(u32, &str, String)> = list.iter().map(|f| (f.quality, f.url.as_str(), f.label())).collect();
        assert_eq!(got, [(2160, "4k-vp9", "4K 60".into()), (1080, "h264", "1080p".into()), (480, "wide", "480p".into())]);
        // Odd sizes are made even, which video formats need.
        assert_eq!((list[2].width, list[2].height), (854, 356));
        assert_eq!(list[1].headers, "User-Agent: x\r\n");
    }

    #[test]
    fn picks_the_quality_asked_for_or_the_next_below() {
        let all: Vec<Format> = [2160, 1080, 720, 480, 360].iter().map(|&q| format(q, 30.0)).collect();
        let q = |quality, needed| pick(&all, quality, needed).unwrap().quality;
        assert_eq!(q(1080, 0.0), 1080);
        assert_eq!(q(1440, 0.0), 1080);
        assert_eq!(q(144, 0.0), 360);
        // Automatic: just enough for the size it is shown at.
        assert_eq!(q(0, 390.0), 360); // a tenth larger than it is: not visible
        assert_eq!(q(0, 420.0), 480);
        assert_eq!(q(0, 700.0), 720);
        assert_eq!(q(0, 5000.0), 2160);
        assert!(pick(&[], 0, 100.0).is_none());
    }

    /// Twelve seconds of video whose frame number is written into its
    /// brightness, in a new folder. `None` without ffmpeg.
    fn numbered_clip(name: &str) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let dir = std::env::temp_dir().join(format!("player-video-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mkv");
        let made = crate::system::command("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=s=64x64:r=25:d=12,format=yuv420p,geq=lum='16+mod(N,200)':cb=128:cr=128", "-c:v", "ffv1"])
            .arg(&clip)
            .status();
        if made.is_ok_and(|s| s.success()) {
            return Some((dir, clip));
        }
        eprintln!("skipped: no ffmpeg");
        None
    }

    /// YouTube refuses new links for a moment.
    #[test]
    fn a_link_that_is_not_open_yet_is_tried_again() {
        use std::io::Write;
        let Some((dir, clip)) = numbered_clip("retry") else { return };
        let bytes = std::fs::read(&clip).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/clip.mkv", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, stream) in server.incoming().flatten().enumerate() {
                let mut stream = stream;
                let _ = stream.read(&mut [0; 4096]);
                let _ = match n {
                    0 | 1 => stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                    _ => stream
                        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).as_bytes())
                        .and_then(|()| stream.write_all(&bytes)),
                };
            }
        });
        let format = Format { width: 64, height: 64, url, opens: unix_now(), ..format(64, 25.0) };
        let decoder = Decoder::start(&Source { format, pixels: Pixels::Nv12, hardware: false, delay_ms: 0 }, Duration::ZERO, false);
        let start = Instant::now();
        while decoder.feed.frames.lock().unwrap().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(8), "no picture: {:?}", decoder.feed.error.lock().unwrap());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(decoder);
        // Every ffmpeg that was started is collected again: a process nobody
        // waits for stays in the list as a zombie.
        let zombies = || {
            let me = format!(" Z {} ", std::process::id());
            std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok()).filter(|s| s.contains(&me)).count()
        };
        let start = Instant::now();
        while zombies() > 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "{} left over", zombies());
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Checks that the frame shown is the one belonging to the clock's
    /// position: after starting, seeking, pausing and a change of quality.
    #[test]
    fn the_picture_stays_with_the_sound() {
        let Some((dir, clip)) = numbered_clip("sync") else { return };
        let url = clip.to_string_lossy().to_string();
        let source = |size: u32| Source {
            format: Format { quality: size, width: size, height: size, fps: 25.0, url: url.clone(), headers: String::new(), opens: 0, size: 0 },
            pixels: Pixels::Nv12,
            hardware: false,
            delay_ms: 0,
        };
        let clock = Arc::new(Clock::default());
        let screen = Screen::new(clock.clone());
        // Runs for a while like a window would, with the audio thread's
        // reports; returns the worst error in frames near the end.
        let run = |secs: f64, from: f64| -> f64 {
            let (start, mut worst) = (Instant::now(), 0.0f64);
            while start.elapsed().as_secs_f64() < secs {
                if clock.is_playing() {
                    clock.report(clock.epoch(), Duration::from_secs_f64(from + start.elapsed().as_secs_f64()), Duration::from_secs(12));
                }
                screen.tick();
                if start.elapsed().as_secs_f64() > secs - 0.5 {
                    let frame = screen.shown().expect("a picture");
                    let number = (frame.data[frame.data.len() / 3] as f64) - 16.0;
                    let want = (clock.position().as_secs_f64() * 25.0).floor() % 200.0;
                    let off = (number - want).abs();
                    worst = worst.max(off.min(200.0 - off)); // the count starts over at 200
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            worst
        };
        clock.start();
        screen.play(Some(source(64)));
        assert!(run(2.4, 0.0) <= 1.0, "after starting");
        clock.jump(Duration::from_secs_f64(6.0));
        assert!(run(2.2, 6.0) <= 1.0, "after a seek");
        screen.play(Some(source(32)));
        assert!(run(1.8, 8.2) <= 1.0, "after changing quality");
        assert_eq!(screen.shown().unwrap().width, 32);
        clock.set_playing(false);
        clock.jump(Duration::from_secs_f64(3.0));
        assert!(run(1.0, 0.0) <= 1.0, "after a seek while paused");
        assert_eq!(screen.tick(), None, "paused: nothing to redraw");
        screen.play(None);
        assert!(screen.shown().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

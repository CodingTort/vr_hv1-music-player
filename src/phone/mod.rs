//! The player on a phone, in its browser. This computer serves
//!
//! - `app.html`: an app with the whole library, which plays by itself and can
//!   steer the computer's player, and
//! - `speaker.html`: a page the terminal client plays through (`o`). It
//!   learns what to play over server-sent events and reports its position.
//!
//! The server listens on this computer (for SSH tunnels), on its Tailscale
//! address and, if wanted, in the home network. Every request must carry the
//! secret key from `phone-key` in the settings folder.

mod shelf;

pub use shelf::id;

use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

use crate::library::models::Song;
use crate::lyrics::LyricLine;
use crate::queue::SongRef;
use crate::search::Index;

const APP: &str = include_str!("app.html");
const APP_LOOK: &str = include_str!("app.css");
const APP_CODE: &str = include_str!("app.js");
const WORKER: &str = include_str!("worker.js");
const SPEAKER: &str = include_str!("speaker.html");
const PAIR_PAGE: &str = include_str!("pair.html");
const ICON: &[u8] = include_bytes!("../../assets/tux.png");

/// How long a pairing code works, and how many wrong tries it allows.
const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
const CODE_TRIES: u32 = 5;

/// A short code to type on the phone instead of copying the long link.
struct Pairing {
    code: String,
    expires: Instant,
    tries: u32,
}

/// What the terminal client tells the speaker page to do.
#[allow(dead_code)] // only the terminal client plays through the phone
pub enum Cmd {
    /// Load the current song at `at` seconds, playing or paused.
    Load { at: f64, play: bool },
    Play,
    Pause,
    Seek(f64),
    /// Playback moved back to the laptop.
    Release,
}

/// What the phone tells the player.
#[derive(Debug, Clone)]
pub enum Event {
    // The speaker page.
    Report { id: i64, at: f64, playing: bool },
    /// The page finished `id` and started `next` by itself.
    Ended { id: i64, next: Option<i64> },

    // Both.
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Seek(f64),

    // The app.
    Volume(f32),
    /// To another place in the queue.
    Jump(usize),
    /// In so many minutes; 0 is never, less is after the song.
    Sleep(i32),
    /// To be played on the computer, from this one on.
    Songs { songs: Vec<SongRef>, at: usize, from: Duration, play: bool },
    Enqueue { songs: Vec<SongRef>, next: bool },
    /// It isn't to be played any more, or again.
    Unwanted(SongRef, bool),
    Like(PathBuf, bool),
    Playlist(String, Change),
    /// Heard on the phone, since this time (in seconds since 1970), for so many
    /// seconds.
    Played(SongRef, i64, u32),
    /// A song from YouTube is in the music folder now.
    Added,
}

#[derive(Debug, Clone)]
pub enum Change {
    New(Vec<PathBuf>),
    Add(Vec<PathBuf>),
    Remove(PathBuf),
    Rename(String),
    Delete,
}

/// The player's colours, for the pages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub base: iced::Color,
    pub panel: iced::Color,
    pub text: iced::Color,
    pub dim: iced::Color,
    pub accent: iced::Color,
    pub on_accent: iced::Color,
    pub bad: iced::Color,
}

impl Look {
    /// The colours in use.
    pub fn now() -> Look {
        use crate::theme::*;
        let accent = accent();
        Look { base: base(), panel: lerp_color(base(), text(), 0.07), text: text(), dim: subtext(), accent, on_accent: on(accent), bad: red() }
    }
}

struct Shared {
    // For the app.
    songs: Vec<SongRef>,
    /// Songs by their key: the library, and guests from YouTube.
    known: HashMap<String, SongRef>,
    index: Option<Arc<Index>>,
    look: Look,
    /// Another number whenever the library changes; 0 before it is known.
    shelf: i64,
    /// What the computer plays.
    here: serde_json::Value,
    queue: (Vec<SongRef>, usize),
    /// How often the listener has moved within a song.
    moves: u64,
    /// The last of the changes to likes, playlists and counts it knows of.
    changes: u64,

    // For the speaker page.
    state: serde_json::Value,
    lyrics: serde_json::Value,
    cmd_n: u64,
    cmd: serde_json::Value,

    /// Where the song was, and when.
    position: (f64, Instant),
    version: u64,
}

impl Shared {
    fn position(&self) -> f64 {
        let (at, then) = self.position;
        at + if self.here["playing"] == true { then.elapsed().as_secs_f64() } else { 0.0 }
    }
}

struct Ctx {
    token: String,
    shared: Mutex<Shared>,
    changed: watch::Sender<u64>,
    events: mpsc::UnboundedSender<Event>,
    /// One transcode at a time.
    transcoding: tokio::sync::Mutex<()>,
    pairing: Mutex<Option<Pairing>>,
}

impl Ctx {
    fn new(token: String, look: Look, events: mpsc::UnboundedSender<Event>) -> Ctx {
        Ctx {
            token,
            shared: Mutex::new(Shared {
                songs: Vec::new(),
                known: HashMap::new(),
                index: None,
                look,
                shelf: 0,
                here: json!({ "song": null, "playing": false, "volume": 1.0 }),
                queue: (Vec::new(), 0),
                moves: 0,
                changes: 0,
                state: json!({ "active": false, "track": null, "next": null, "playing": false }),
                lyrics: json!({ "id": null, "synced": false, "lines": [] }),
                cmd_n: 0,
                cmd: json!(null),
                position: (0.0, Instant::now()),
                version: 0,
            }),
            changed: watch::channel(0).0,
            events,
            transcoding: tokio::sync::Mutex::new(()),
            pairing: Mutex::new(None),
        }
    }

    fn song(&self, key: &str) -> Option<SongRef> {
        self.shared.lock().unwrap().known.get(key).cloned()
    }

    fn update(&self, f: impl FnOnce(&mut Shared)) {
        let version = {
            let mut s = self.shared.lock().unwrap();
            f(&mut s);
            s.version += 1;
            s.version
        };
        self.changed.send_replace(version);
    }
}

pub struct Server {
    pub port: u16,
    ctx: Arc<Ctx>,
    /// Its thread goes on as long as the sender is there.
    running: Option<(tokio::sync::oneshot::Sender<()>, std::thread::JoinHandle<()>)>,
}

impl Drop for Server {
    fn drop(&mut self) {
        // The port is free again after this.
        if let Some((sender, thread)) = self.running.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

impl Server {
    /// `wifi`: also in the home network, not only for this computer and its
    /// Tailscale network.
    pub fn start(port: u16, wifi: bool, look: Look, events: mpsc::UnboundedSender<Event>) -> Result<Server, String> {
        let token = load_or_create_token().map_err(|e| format!("Couldn't create the key for the phone: {e}"))?;
        let taken = |e: std::io::Error| format!("Port {port} for the phone is unavailable ({e}): is another player open?");
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(taken)?;
        listener.set_nonblocking(true).map_err(taken)?;

        let ctx = Arc::new(Ctx::new(token, look, events));
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("phone").enable_all().build().map_err(|e| e.to_string())?;
        let shared = ctx.clone();
        let work = move || {
            runtime.block_on(async move {
                if let Ok(here) = TcpListener::from_std(listener) {
                    listen(here, port, wifi, shared, stopped).await;
                }
            });
            runtime.shutdown_background();
        };
        let thread = std::thread::Builder::new().name("phone".into()).spawn(work).map_err(|e| e.to_string())?;
        Ok(Server { port, ctx, running: Some((stop, thread)) })
    }

    /// A new 6-digit pairing code (the old one stops working).
    pub fn new_pairing_code(&self) -> String {
        use rand::Rng;
        let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
        *self.ctx.pairing.lock().unwrap() =
            Some(Pairing { code: code.clone(), expires: Instant::now() + CODE_LIFETIME, tries: 0 });
        code
    }

    /// The end of a link that needs no code.
    pub fn key(&self) -> String {
        format!("/?k={}", self.ctx.token)
    }

    pub fn set_look(&self, look: Look) {
        self.ctx.shared.lock().unwrap().look = look;
    }

    /// The songs of the library, and others that may be played.
    pub fn set_library(&self, songs: &[SongRef], guests: &[SongRef]) {
        self.ctx.update(|s| {
            s.known.retain(|_, song| crate::stream::is_guest(song.path()));
            s.known.extend(songs.iter().chain(guests).map(|t| (shelf::key(t.path()), t.clone())));
            s.songs = songs.to_vec();
            s.shelf = s.shelf.max(chrono::Utc::now().timestamp_millis()) + 1;
        });
    }

    pub fn set_index(&self, index: Arc<Index>) {
        self.ctx.shared.lock().unwrap().index = Some(index);
    }

    /// What this computer plays, and what comes next. To be told often: only
    /// news is passed on.
    pub fn set_here(&self, song: Option<&SongRef>, playing: bool, at: Duration, volume: f32, queue: (&[SongRef], usize)) {
        let at = at.as_secs_f64();
        let here = json!({ "song": song.map(shelf::describe), "playing": playing, "volume": (volume as f64 * 100.0).round() / 100.0 });
        let mut s = self.ctx.shared.lock().unwrap();
        let another = s.here["song"] != here["song"];
        // Somewhere else than where it would be by now.
        let moved = !another && (s.position() - at).abs() > 1.5;
        let same_queue = s.queue.1 == queue.1 && s.queue.0.len() == queue.0.len() && s.queue.0.iter().zip(queue.0).all(|(a, b)| Arc::ptr_eq(a, b));
        let changes = crate::persist::changes();
        let news = moved || s.here != here || !same_queue || s.changes != changes;
        s.position = (at, Instant::now());
        if !news {
            return;
        }
        if !same_queue || another {
            s.known.extend(queue.0.iter().chain(song).map(|t| (shelf::key(t.path()), t.clone())));
            s.queue = (queue.0.to_vec(), queue.1);
        }
        s.here = here;
        s.moves += moved as u64;
        // (Likes, playlists and counts.)
        if s.changes != changes && s.shelf > 0 {
            s.shelf += 1;
        }
        s.changes = changes;
        drop(s);
        self.ctx.update(|_| {});
    }
}

/// A link as a picture for a phone's camera: rows of dark (true) and light
/// squares.
pub fn qr(link: &str) -> Vec<Vec<bool>> {
    let Ok(code) = qrcode::QrCode::with_error_correction_level(link, qrcode::EcLevel::L) else { return Vec::new() };
    code.to_colors().chunks(code.width()).map(|row| row.iter().map(|c| *c == qrcode::Color::Dark).collect()).collect()
}

/// For the page that the terminal client plays through.
#[allow(dead_code)]
impl Server {
    pub fn command(&self, cmd: Cmd) {
        let cmd = match cmd {
            Cmd::Load { at, play } => json!({ "kind": "load", "at": at, "play": play }),
            Cmd::Play => json!({ "kind": "play" }),
            Cmd::Pause => json!({ "kind": "pause" }),
            Cmd::Seek(at) => json!({ "kind": "seek", "at": at }),
            Cmd::Release => json!({ "kind": "release" }),
        };
        self.ctx.update(|s| {
            s.cmd_n += 1;
            s.cmd = cmd;
        });
    }

    /// `next` follows the song when it ends, `skip` is where Next goes
    /// (they differ when repeat is on).
    pub fn set_now(&self, track: Option<&Song>, next: Option<i64>, skip: Option<i64>, playing: bool, active: bool) {
        let track = track.map(|t| {
            json!({
                "id": id(&t.path),
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration": t.duration.as_secs_f64(),
            })
        });
        self.ctx.update(|s| s.state = json!({ "active": active, "track": track, "next": next, "skip": skip, "playing": playing }));
    }

    /// Lyric times are shifted by `offset` here, so the page can match them
    /// against its own clock directly.
    /// Each line comes with what is shown below it (pronunciation, translation).
    pub fn set_lyrics(&self, id: Option<i64>, lines: Option<(Vec<(LyricLine, Vec<String>)>, bool)>, offset: f64) {
        let (lines, synced) = lines.unwrap_or_default();
        let lines: Vec<_> = lines.iter().map(|(l, below)| json!([l.time.as_secs_f64() + offset, l.text, below])).collect();
        self.ctx.update(|s| s.lyrics = json!({ "id": id, "synced": synced, "lines": lines }));
    }
}

async fn serve(listener: TcpListener, ctx: Arc<Ctx>) {
    loop {
        match listener.accept().await {
            Ok((sock, _)) => {
                let ctx = ctx.clone();
                tokio::spawn(async move {
                    let _ = handle(sock, ctx).await;
                });
            }
            // (Too many open files, for one: not to be tried without a pause.)
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
}

/// Listens at this computer's addresses, as they come and go: at that of
/// Tailscale and, with `wifi`, at those in the home network. Never at one
/// that the whole internet can reach.
async fn listen(here: TcpListener, port: u16, wifi: bool, ctx: Arc<Ctx>, mut stopped: tokio::sync::oneshot::Receiver<()>) {
    let mut all = tokio::task::JoinSet::new();
    all.spawn(serve(here, ctx.clone()));
    let mut there: HashMap<Ipv4Addr, tokio::task::AbortHandle> = HashMap::new();
    loop {
        let now = own_addresses(wifi);
        there.retain(|ip, task| now.contains(ip) || {
            task.abort();
            false
        });
        for ip in now {
            if !there.contains_key(&ip) {
                if let Ok(l) = TcpListener::bind((ip, port)).await {
                    there.insert(ip, all.spawn(serve(l, ctx.clone())));
                }
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(20)) => {}
            _ = &mut stopped => break,
        }
    }
    all.shutdown().await;
}

/// This computer's address in the Tailscale network, then those in private
/// networks.
fn own_addresses(wifi: bool) -> Vec<Ipv4Addr> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let all = all.iter().filter_map(|i| if let std::net::IpAddr::V4(ip) = i.ip() { Some((i.name.as_str(), ip)) } else { None });
    let (tailnet, home): (Vec<_>, Vec<_>) = all.filter(|(name, ip)| is_tailnet(name, *ip) || wifi && is_home(name, *ip)).partition(|(name, ip)| is_tailnet(name, *ip));
    tailnet.into_iter().chain(home).map(|(_, ip)| ip).collect()
}

/// (Some providers use the same addresses: the name counts too.)
fn is_tailnet(name: &str, ip: Ipv4Addr) -> bool {
    let name = name.to_lowercase();
    ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64 && (name.starts_with("tailscale") || name.starts_with("utun"))
}

/// In a private network with other devices, not one of containers.
fn is_home(name: &str, ip: Ipv4Addr) -> bool {
    ip.is_private() && !["docker", "br-", "veth", "virbr", "vEthernet", "vmnet"].iter().any(|n| name.starts_with(n))
}

/// Addresses to open on the phone, best first, without the key: Tailscale's
/// (https, if it is set up to serve the player; the short name; the
/// address), and with `wifi` those in the home network.
pub async fn addresses(port: u16, wifi: bool) -> Vec<String> {
    let mut out = Vec::new();
    let own = own_addresses(wifi);
    if !own_addresses(false).is_empty() {
        let (secure, name) = tokio::join!(tailscale_https(port), tailscale_name());
        out.extend(secure);
        // The first label works on every device in the tailnet (MagicDNS).
        out.extend(name.map(|name| format!("http://{}:{port}", name.split('.').next().unwrap_or(&name))));
    }
    out.extend(own.into_iter().map(|ip| format!("http://{ip}:{port}")));
    out
}

async fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let run = crate::system::async_command(cmd).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(3), run).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

async fn tailscale_name() -> Option<String> {
    let out = run("tailscale", &["status", "--json"]).await?;
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    let name = v.get("Self")?.get("DNSName")?.as_str()?.trim_end_matches('.').to_string();
    (!name.is_empty()).then_some(name)
}

/// The https address, if `tailscale serve` passes it on to the player.
async fn tailscale_https(port: u16) -> Option<String> {
    let out = run("tailscale", &["serve", "status", "--json"]).await?;
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    let mut web = v.get("Web")?.as_object()?.iter();
    web.find_map(|(host, site)| {
        let to = site.get("Handlers")?.get("/")?.get("Proxy")?.as_str()?;
        to.trim_end_matches('/').ends_with(&format!(":{port}")).then(|| format!("https://{}", host.trim_end_matches(":443")))
    })
}

/// A random key, made once and kept so a bookmark on the phone keeps working.
fn load_or_create_token() -> std::io::Result<String> {
    let path = crate::config::config_path().with_file_name("phone-key");
    if let Ok(t) = std::fs::read_to_string(&path) {
        let t = t.trim().to_string();
        if t.len() >= 24 && t.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(t);
        }
    }
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let token: String = (0..32).map(|_| char::from_digit(rng.gen_range(0..36), 36).unwrap_or('0')).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, &token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(token)
}

// ── HTTP ─────────────────────────────────────────────────────────────────────

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    range: Option<String>,
    /// The key, as the browser keeps it.
    cookie: Option<String>,
    /// The browser can unpack what is packed.
    gzip: bool,
    body: Vec<u8>,
}

impl Request {
    fn get(&self, name: &str) -> &str {
        self.query.get(name).map_or("", String::as_str)
    }

    fn number<T: std::str::FromStr>(&self, name: &str) -> Option<T> {
        self.query.get(name)?.parse().ok()
    }
}

/// The longest list of songs somebody may send.
const LONGEST_BODY: usize = 2 * 1024 * 1024;

async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(10), sock.read(&mut chunk)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        match req.parse(&buf) {
            Ok(httparse::Status::Complete(head)) => {
                let target = req.path?.to_string();
                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let header = |name: &str| req.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).and_then(|h| std::str::from_utf8(h.value).ok()).map(str::to_string);
                let mut request = Request {
                    method: req.method?.to_string(),
                    path: percent_decode(path),
                    query: parse_query(query),
                    range: header("range"),
                    cookie: header("cookie").and_then(|c| c.split(';').find_map(|p| p.trim().strip_prefix("k=").map(str::to_string))),
                    gzip: header("accept-encoding").is_some_and(|e| e.contains("gzip")),
                    body: Vec::new(),
                };
                let length = header("content-length").and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(0);
                if length > LONGEST_BODY {
                    return None;
                }
                let mut body = buf.split_off(head);
                while body.len() < length {
                    let n = tokio::time::timeout(Duration::from_secs(10), sock.read(&mut chunk)).await.ok()?.ok()?;
                    if n == 0 {
                        return None;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                request.body = body;
                return Some(request);
            }
            Ok(httparse::Status::Partial) if buf.len() < 16 * 1024 => continue,
            _ => return None,
        }
    }
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                match u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

enum CodeCheck {
    Right,
    Wrong,
    /// None shown, expired, or used up by wrong tries.
    NoCode,
}

fn check_code(ctx: &Ctx, typed: &str) -> CodeCheck {
    let mut pairing = ctx.pairing.lock().unwrap();
    let Some(p) = pairing.as_mut() else { return CodeCheck::NoCode };
    if Instant::now() >= p.expires || p.tries >= CODE_TRIES {
        *pairing = None;
        return CodeCheck::NoCode;
    }
    if same_key(typed, &p.code) {
        return CodeCheck::Right;
    }
    p.tries += 1;
    if p.tries >= CODE_TRIES {
        *pairing = None;
        return CodeCheck::NoCode;
    }
    CodeCheck::Wrong
}

/// Pages and answers, packed if that is worth it: away from home every
/// kilobyte takes its time.
async fn respond_text(sock: &mut TcpStream, req: &Request, mut headers: Vec<(&str, String)>, text: &str) -> std::io::Result<()> {
    if !req.gzip || text.len() < 2000 {
        return respond(sock, "200 OK", &headers, text.as_bytes()).await;
    }
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut packed, text.as_bytes())?;
    headers.push(("Content-Encoding", "gzip".into()));
    respond(sock, "200 OK", &headers, &packed.finish()?).await
}

/// The page in the player's colours.
fn themed(page: &str, look: Look) -> String {
    let hex = |c: iced::Color| {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    };
    let bright = 0.2126 * look.base.r + 0.7152 * look.base.g + 0.0722 * look.base.b > 0.5;
    let bg = hex(look.base);
    let vars = format!(
        "<style id=\"theme\">:root {{ color-scheme: {}; --bg: {bg}; --panel: {}; --text: {}; --dim: {}; --accent: {}; --on-accent: {}; --bad: {}; }}</style>",
        if bright { "light" } else { "dark" },
        hex(look.panel),
        hex(look.text),
        hex(look.dim),
        hex(look.accent),
        hex(look.on_accent),
        hex(look.bad),
    );
    let page = page.replace("<style id=\"theme\"></style>", &vars).replace("content=\"#14121c\"", &format!("content=\"{bg}\""));
    // (The iPhone's clock is white with the other.)
    if bright { page.replace("black-translucent", "default") } else { page }
}

/// Compares in time independent of where the strings differ.
fn same_key(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn respond(sock: &mut TcpStream, status: &str, headers: &[(&str, String)], body: &[u8]) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(body).await?;
    sock.flush().await
}

async fn handle(mut sock: TcpStream, ctx: Arc<Ctx>) -> std::io::Result<()> {
    let Some(req) = read_request(&mut sock).await else { return Ok(()) };
    let look = ctx.shared.lock().unwrap().look;

    // Icons are the only thing served without the key.
    if let Some(size) = req.path.strip_prefix("/icon").and_then(|p| p.strip_suffix(".png")) {
        let size = size.trim_start_matches('-').parse().ok().filter(|n| (16..=512).contains(n));
        let made = size.and_then(|n| shelf::icon(n, look));
        return respond(&mut sock, "200 OK", &[("Content-Type", "image/png".into()), ("Cache-Control", "max-age=86400".into())], made.as_deref().unwrap_or(ICON)).await;
    }
    let by_link = req.query.get("k").is_some_and(|k| same_key(k, &ctx.token));
    let authorised = by_link || req.cookie.as_deref().is_some_and(|k| same_key(k, &ctx.token));
    let page = |text: &str| {
        let mut headers = vec![
            ("Content-Type", "text/html; charset=utf-8".to_string()),
            ("Cache-Control", "no-store".into()),
            ("Referrer-Policy", "no-referrer".into()),
            // Nothing from other places, and not inside another page.
            ("Content-Security-Policy", "default-src 'self' blob: data: 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'".into()),
        ];
        if by_link {
            // From here on the browser shows the key by itself.
            headers.push(("Set-Cookie", format!("k={}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax", ctx.token)));
        }
        (headers, themed(text, look))
    };
    if !authorised {
        return match (req.method.as_str(), req.path.as_str()) {
            // Without the key: the page asking for the pairing code.
            ("GET", "/" | "/app") => {
                let (headers, text) = page(PAIR_PAGE);
                respond_text(&mut sock, &req, headers, &text).await
            }
            ("GET", "/pair") => {
                let typed: String = req.get("code").chars().filter(char::is_ascii_digit).collect();
                let outcome = check_code(&ctx, &typed);
                let to = match outcome {
                    CodeCheck::Right => format!("/?k={}", ctx.token),
                    CodeCheck::Wrong => "/?wrong=1".into(),
                    CodeCheck::NoCode => "/?expired=1".into(),
                };
                respond(&mut sock, "303 See Other", &[("Location", to), ("Cache-Control", "no-store".into())], b"").await
            }
            _ => respond(&mut sock, "403 Forbidden", &[("Content-Type", "text/plain".into())], b"This needs the player's key: open the address the player shows.").await,
        };
    }

    let segments: Vec<&str> = req.path.trim_start_matches('/').split('/').collect();
    let song = |key: &str| ctx.song(key);
    match (req.method.as_str(), segments.as_slice()) {
        // While the terminal client plays through the phone, its page.
        ("GET", [""]) if ctx.shared.lock().unwrap().state["active"] == true => {
            let (headers, text) = page(SPEAKER);
            respond_text(&mut sock, &req, headers, &text).await
        }
        ("GET", ["" | "app"]) => {
            let (headers, text) = page(APP);
            let text = text.replacen("{key}", &ctx.token, 1).replacen("{css}", APP_LOOK, 1).replacen("{js}", APP_CODE, 1);
            respond_text(&mut sock, &req, headers, &text).await
        }
        ("GET", ["worker.js"]) => respond(&mut sock, "200 OK", &[("Content-Type", "text/javascript; charset=utf-8".into()), ("Cache-Control", "no-cache".into())], WORKER.as_bytes()).await,
        ("GET", ["app.webmanifest"]) => {
            let bg = format!("#{:02x}{:02x}{:02x}", (look.base.r * 255.0) as u8, (look.base.g * 255.0) as u8, (look.base.b * 255.0) as u8);
            let icon = |n: u32, purpose: &str| json!({ "src": format!("/icon-{n}.png"), "sizes": format!("{n}x{n}"), "type": "image/png", "purpose": purpose });
            // An app on an iPhone's home screen doesn't know Safari's cookies.
            let about = json!({ "name": crate::audio::mpris::APP_NAME, "short_name": "Music", "id": "/app", "start_url": format!("/app?k={}", ctx.token), "scope": "/", "display": "standalone", "orientation": "portrait",
                "background_color": bg, "theme_color": bg, "icons": [icon(192, "any"), icon(512, "any"), icon(512, "maskable")] });
            respond(&mut sock, "200 OK", &[("Content-Type", "application/manifest+json".into()), ("Cache-Control", "no-store".into())], about.to_string().as_bytes()).await
        }
        ("GET", ["events"]) => events(sock, ctx, req.query.contains_key("app")).await,
        ("GET", ["audio", id]) => {
            let Some(song) = song(id) else { return respond(&mut sock, "404 Not Found", &[], b"").await };
            if !crate::stream::is_here(song.path()) {
                if let Err(e) = crate::stream::fetch(song.clone()).await {
                    // (503: nor would any other.)
                    let status = if crate::youtube::is_shut(&e) { "503 Service Unavailable" } else { "502 Bad Gateway" };
                    return respond(&mut sock, status, &[("Content-Type", "text/plain; charset=utf-8".into())], e.as_bytes()).await;
                }
            }
            crate::stream::heard(song.path());
            audio(sock, &ctx, song.path(), req.range.as_deref()).await
        }
        ("GET", ["cover", id]) => {
            let bytes = match song(id) {
                Some(s) => shelf::cover(s, req.get("s") != "small").await,
                None => None,
            };
            match bytes {
                Some(b) => respond(&mut sock, "200 OK", &[("Content-Type", "image/jpeg".into()), ("Cache-Control", "max-age=86400".into())], &b).await,
                None => respond(&mut sock, "404 Not Found", &[], b"").await,
            }
        }
        ("GET", ["artist"]) => {
            let file = crate::pictures::Picture::Artist(req.get("name").to_lowercase()).file();
            match std::fs::read(file).ok().filter(|b| !b.is_empty()) {
                Some(b) => respond(&mut sock, "200 OK", &[("Content-Type", image_type(&b).into()), ("Cache-Control", "max-age=86400".into())], &b).await,
                None => respond(&mut sock, "404 Not Found", &[], b"").await,
            }
        }
        ("GET", ["own"]) => match crate::pictures::own(req.get("what")).and_then(|f| std::fs::read(f).ok()) {
            Some(b) => respond(&mut sock, "200 OK", &[("Content-Type", "image/jpeg".into()), ("Cache-Control", "max-age=86400".into())], &b).await,
            None => respond(&mut sock, "404 Not Found", &[], b"").await,
        },
        ("GET", ["api", what @ ..]) => {
            let answer = match what {
                ["library"] => shelf::library(&ctx),
                ["search"] => shelf::search(&ctx, req.get("q")),
                ["youtube"] => shelf::from_youtube(&ctx, req.get("q")).await,
                ["lyrics", key] => match song(key) {
                    Some(s) => shelf::lyrics(&s, req.get("want")).await,
                    None => json!({ "note": "This song isn't on the computer any more" }),
                },
                ["radio", key] => match song(key) {
                    Some(s) => shelf::radio(&ctx, s).await,
                    None => json!({ "error": "This song isn't on the computer any more" }),
                },
                ["queue"] => {
                    let s = ctx.shared.lock().unwrap();
                    let (songs, at) = (&s.queue.0, s.queue.1);
                    let first = at.saturating_sub(20).min(songs.len());
                    let songs: Vec<_> = songs[first..].iter().take(300).map(shelf::describe).collect();
                    json!({ "songs": songs, "first": first, "at": at - first, "from": s.position(), "playing": s.here["playing"] })
                }
                _ => return respond(&mut sock, "404 Not Found", &[], b"").await,
            };
            respond_text(&mut sock, &req, vec![("Content-Type", "application/json".into()), ("Cache-Control", "no-store".into())], &answer.to_string()).await
        }
        ("POST", ["api", "add"]) => {
            let answer = shelf::add(&ctx, req.get("id")).await;
            respond(&mut sock, "200 OK", &[("Content-Type", "application/json".into())], answer.to_string().as_bytes()).await
        }
        ("POST", _) => match told(&ctx, &segments, &req) {
            Some(ev) => {
                let _ = ctx.events.send(ev);
                respond(&mut sock, "204 No Content", &[], b"").await
            }
            None => respond(&mut sock, "400 Bad Request", &[], b"").await,
        },
        _ => respond(&mut sock, "404 Not Found", &[], b"").await,
    }
}

/// What the phone wants the player to do.
fn told(ctx: &Ctx, what: &[&str], req: &Request) -> Option<Event> {
    let body = || serde_json::from_slice::<serde_json::Value>(&req.body).ok();
    let songs = |v: &serde_json::Value| -> Vec<SongRef> { v["songs"].as_array().into_iter().flatten().filter_map(|k| ctx.song(k.as_str()?)).collect() };
    let named = || ctx.song(req.get("key"));
    Some(match what {
        ["report"] => Event::Report { id: req.number("id")?, at: req.number("t")?, playing: req.get("p") == "1" },
        ["ended"] => Event::Ended { id: req.number("id")?, next: req.number("next") },
        ["cmd"] => match req.get("c") {
            "toggle" => Event::Toggle,
            "play" => Event::Play,
            "pause" => Event::Pause,
            "next" => Event::Next,
            "prev" => Event::Previous,
            "seek" => Event::Seek(req.number("t").filter(|t: &f64| t.is_finite())?),
            "jump" => Event::Jump(req.number("n")?),
            "sleep" => Event::Sleep(req.number("m").filter(|m| (-1..=600).contains(m))?),
            "volume" => Event::Volume(req.number("v").filter(|v: &f32| v.is_finite())?.clamp(0.0, 1.0)),
            _ => return None,
        },
        ["api", "play"] => {
            let v = body()?;
            let list = songs(&v);
            // (A song may be gone: the place is that of the one meant.)
            let first = v["songs"].as_array()?.get(v["at"].as_u64()? as usize)?.as_str()?;
            let at = list.iter().position(|s| shelf::key(s.path()) == first)?;
            Event::Songs { songs: list, at, from: Duration::from_secs_f64(v["from"].as_f64().filter(|t| (0.0..1e6).contains(t)).unwrap_or(0.0)), play: v["play"] != false }
        }
        ["api", "queue"] => {
            let v = body()?;
            Event::Enqueue { songs: songs(&v), next: v["next"] == true }
        }
        ["api", "like"] => Event::Like(named()?.path().to_path_buf(), req.get("on") == "1"),
        ["api", "unwanted"] => Event::Unwanted(named()?, req.get("on") == "1"),
        ["api", "played"] => Event::Played(named()?, req.number("at")?, req.number("secs")?),
        ["api", "playlist"] => {
            let v = body().unwrap_or_default();
            let paths = || songs(&v).iter().map(|s| s.path().to_path_buf()).collect::<Vec<_>>();
            let name = req.get("name").trim().to_string();
            if name.is_empty() {
                return None;
            }
            Event::Playlist(name, match req.get("do") {
                "new" => Change::New(paths()),
                "add" => Change::Add(paths()),
                "remove" => Change::Remove(paths().pop()?),
                "rename" => Change::Rename(Some(req.get("to").trim().to_string()).filter(|t| !t.is_empty())?),
                "delete" => Change::Delete,
                _ => return None,
            })
        }
        _ => return None,
    })
}

/// Server-sent events: the playback state, the latest command and the
/// lyrics, sent again whenever they change. The app only wants to know what
/// this computer plays, and whether the library is another one now.
async fn events(mut sock: TcpStream, ctx: Arc<Ctx>, app: bool) -> std::io::Result<()> {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
    sock.write_all(head.as_bytes()).await?;
    let mut changed = ctx.changed.subscribe();
    let mut sent_lyrics = String::new();
    let mut sent_state = String::new();
    loop {
        let (state, state_key, lyrics) = {
            let s = ctx.shared.lock().unwrap();
            let mut state = if app { s.here.clone() } else { s.state.clone() };
            if app {
                state["v"] = json!(s.shelf);
                state["moves"] = json!(s.moves);
                state["speaker"] = s.state["active"].clone();
            } else {
                state["cmd"] = json!({ "n": s.cmd_n, "do": s.cmd });
            }
            let without_position = state.to_string();
            state["at"] = json!(s.position());
            (state.to_string(), without_position, if app { String::new() } else { s.lyrics.to_string() })
        };
        if lyrics != sent_lyrics {
            sock.write_all(format!("event: lyrics\ndata: {lyrics}\n\n").as_bytes()).await?;
            sent_lyrics = lyrics;
        }
        // The position alone changing isn't news; it rides along otherwise.
        if state_key != sent_state {
            sock.write_all(format!("event: state\ndata: {state}\n\n").as_bytes()).await?;
            sent_state = state_key;
        }
        sock.flush().await?;
        match tokio::time::timeout(Duration::from_secs(15), changed.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Ok(()),
            // Keeps proxies and the phone from closing an idle connection.
            Err(_) => sock.write_all(b"event: ping\ndata: 1\n\n").await?,
        }
    }
}

fn image_type(b: &[u8]) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// Formats Safari plays as they are; anything else is converted to MP3 once.
fn audio_type(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" | "aac" | "alac" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        _ => return None,
    })
}

async fn audio(mut sock: TcpStream, ctx: &Ctx, path: &Path, range: Option<&str>) -> std::io::Result<()> {
    let (file_path, mime) = match audio_type(path) {
        Some(mime) => (path.to_path_buf(), mime),
        None => match transcoded(ctx, path).await {
            Some(p) => (p, "audio/mpeg"),
            None => {
                return respond(&mut sock, "415 Unsupported Media Type", &[("Content-Type", "text/plain".into())], b"This format needs ffmpeg to play on a phone.").await;
            }
        },
    };
    let mut file = tokio::fs::File::open(&file_path).await?;
    let size = file.metadata().await?.len();
    let (start, end) = match range.and_then(|r| parse_range(r, size)) {
        Some(r) => r,
        None if range.is_some() => {
            return respond(&mut sock, "416 Range Not Satisfiable", &[("Content-Range", format!("bytes */{size}"))], b"").await;
        }
        None => (0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n"
    );
    if range.is_some() {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    head.push_str("\r\n");
    sock.write_all(head.as_bytes()).await?;
    file.seek(SeekFrom::Start(start)).await?;
    let mut limited = file.take(len);
    tokio::io::copy(&mut limited, &mut sock).await?;
    sock.flush().await
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`, as an inclusive range.
fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if size == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() { size - 1 } else { b.parse::<u64>().ok()?.min(size - 1) };
        (start, end)
    };
    (start <= end && start < size).then_some((start, end))
}

/// An MP3 copy of `path` in the cache folder, made with ffmpeg.
async fn transcoded(ctx: &Ctx, path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&path, &mut h);
    let key = std::hash::Hasher::finish(&h);
    let dir = crate::system::cache_dir().join("phone");
    let out = dir.join(format!("{key:016x}-{mtime}.mp3"));
    let _guard = ctx.transcoding.lock().await;
    if out.exists() {
        return Some(out);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let tmp = out.with_extension("part.mp3");
    let ok = crate::system::async_command("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-y", "-i"])
        .arg(path)
        .args(["-vn", "-c:a", "libmp3lame", "-q:a", "2"])
        .arg(&tmp)
        .status()
        .await
        .ok()?
        .success();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    std::fs::rename(&tmp, &out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_codes_expire_and_lock() {
        let (events, _rx) = mpsc::unbounded_channel();
        let c = iced::Color::BLACK;
        let ctx = Ctx::new("k".repeat(32), Look { base: c, panel: c, text: c, dim: c, accent: c, on_accent: c, bad: c }, events);
        let set = |code: &str, expires_in: Duration| {
            *ctx.pairing.lock().unwrap() = Some(Pairing { code: code.into(), expires: Instant::now() + expires_in, tries: 0 });
        };
        assert!(matches!(check_code(&ctx, "123456"), CodeCheck::NoCode), "no code shown yet");
        set("123456", CODE_LIFETIME);
        assert!(matches!(check_code(&ctx, "654321"), CodeCheck::Wrong));
        assert!(matches!(check_code(&ctx, "123456"), CodeCheck::Right));
        assert!(matches!(check_code(&ctx, "123456"), CodeCheck::Right), "works for a second device too");
        // Five wrong tries use the code up, even the right one afterwards.
        set("123456", CODE_LIFETIME);
        for _ in 0..4 {
            assert!(matches!(check_code(&ctx, "000000"), CodeCheck::Wrong));
        }
        assert!(matches!(check_code(&ctx, "000000"), CodeCheck::NoCode));
        assert!(matches!(check_code(&ctx, "123456"), CodeCheck::NoCode));
        // Expired.
        set("123456", Duration::ZERO);
        assert!(matches!(check_code(&ctx, "123456"), CodeCheck::NoCode));
    }

    #[test]
    fn only_private_addresses_are_listened_at() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        for (name, a) in [("wlan0", "192.168.0.7"), ("wlo1", "10.42.0.1"), ("Wi-Fi", "172.20.10.2"), ("en0", "192.168.1.20")] {
            assert!(is_home(name, ip(a)) && !is_tailnet(name, ip(a)), "{a}");
        }
        // Reachable from everywhere, or by the provider's other customers.
        for (name, a) in [("eno2", "121.2.3.4"), ("eth0", "100.70.1.2"), ("lo", "127.0.0.1"), ("eth0", "169.254.3.4"), ("docker0", "172.17.0.1")] {
            assert!(!is_home(name, ip(a)) && !is_tailnet(name, ip(a)), "{a}");
        }
        for name in ["tailscale0", "Tailscale", "utun4"] {
            assert!(is_tailnet(name, ip("100.99.1.2")) && !is_home(name, ip("100.99.1.2")));
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-1", 100), Some((0, 1)));
        assert_eq!(parse_range("bytes=10-", 100), Some((10, 99)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=50-500", 100), Some((50, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=5-2", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    #[test]
    fn query_and_keys() {
        let q = parse_query("k=abc&t=12.5&name=a%20b+c&bad=%zz");
        assert_eq!(q["k"], "abc");
        assert_eq!(q["t"], "12.5");
        assert_eq!(q["name"], "a b c");
        assert_eq!(q["bad"], "%zz");
        assert!(same_key("abc", "abc"));
        assert!(!same_key("abc", "abd"));
        assert!(!same_key("abc", "abcd"));
        assert_eq!(percent_decode("%E5%A4%9C"), "夜");
        assert_eq!(percent_decode("100%"), "100%");
    }
}

//! Shows the playing song on the listener's Discord profile. Discord, or
//! Vesktop, listens on this computer for programs that want to be shown.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::clock::Clock;
use crate::library::models::Song;

static NOW: Mutex<Option<Song>> = Mutex::new(None);
static STATE: Mutex<String> = Mutex::new(String::new());

/// The song that plays from now on.
pub fn now(song: &Song) {
    *NOW.lock().unwrap() = Some(song.clone());
}

/// How it goes, in a few words. Empty: it is off.
pub fn state() -> String {
    STATE.lock().unwrap().clone()
}

pub fn launch(clock: Arc<Clock>) {
    std::thread::spawn(move || run(&clock));
}

fn run(clock: &Clock) {
    let mut line: Option<(String, Pipe)> = None;
    // The song that is shown, and when it began.
    let mut shown: Option<(PathBuf, i64)> = None;
    let say = |s: &str| *STATE.lock().unwrap() = s.into();
    loop {
        // (Discord takes five changes in twenty seconds.)
        std::thread::sleep(Duration::from_secs(4));
        let cfg = crate::config::get();
        let app = cfg.discord_app.trim();
        if !cfg.discord || app.is_empty() {
            // Without a connection nothing is shown.
            (line, shown) = (None, None);
            say("");
            continue;
        }
        if line.as_ref().is_none_or(|(of, _)| of != app) {
            shown = None;
            line = match greet(app) {
                Ok(pipe) => Some((app.to_string(), pipe)),
                Err(e) => {
                    say(&e);
                    // It may be opened later.
                    std::thread::sleep(Duration::from_secs(10));
                    continue;
                }
            };
        }
        let speed = f64::from(cfg.speed.max(0.1));
        let ms = |d: Duration| (d.as_secs_f64() * 1000.0 / speed) as i64;
        let start = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64 - ms(clock.position());
        let song = NOW.lock().unwrap().clone().filter(|_| clock.is_playing());
        let same = match (&song, &shown) {
            (Some(s), Some((path, since))) => s.path == *path && (start - since).abs() < 2500,
            (None, None) => true,
            _ => false,
        };
        let Some((_, pipe)) = line.as_mut().filter(|_| !same) else { continue };
        let what = song.as_ref().map(|s| activity(s, start, ms(clock.duration())));
        match pipe.send(1, &json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": what }, "nonce": start.to_string() })).and_then(|_| pipe.answer()) {
            Ok((_, answer)) => {
                let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
                let refused = answer["data"]["message"].as_str().filter(|_| answer["evt"] == "ERROR");
                say(refused.unwrap_or(if what.is_some() { "On your profile now" } else { "Connected" }));
                shown = song.map(|s| (s.path.clone(), start));
            }
            Err(_) => line = None,
        }
    }
}

fn activity(song: &Song, start: i64, length: i64) -> Value {
    // Names of one letter, like 唱, aren't taken.
    let name = |s: &str| {
        let s: String = s.chars().take(120).collect();
        if s.chars().count() < 2 { format!("{s}\u{200b}") } else { s }
    };
    let mut a = json!({ "type": 2, "status_display_type": 2, "details": name(&song.title), "state": name(&song.artist), "timestamps": { "start": start, "end": start + length } });
    if let Some(id) = &song.track.yt_id {
        a["assets"] = json!({ "large_image": format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg") });
        if !song.album.is_empty() {
            a["assets"]["large_text"] = json!(name(&song.album));
        }
        a["buttons"] = json!([{ "label": "Open on YouTube", "url": crate::youtube::link(id) }]);
    }
    a
}

/// Tells Discord which application this is.
fn greet(app: &str) -> Result<Pipe, String> {
    let mut pipe = Pipe::open().ok_or("Discord isn't open")?;
    pipe.send(0, &json!({ "v": 1, "client_id": app })).map_err(|e| e.to_string())?;
    match pipe.answer() {
        Ok((1, _)) => Ok(pipe),
        Ok(_) => Err("Discord doesn't know this Application ID".into()),
        Err(e) => Err(format!("Discord doesn't answer: {e}")),
    }
}

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(not(unix))]
type Stream = std::fs::File;

struct Pipe(Stream);

impl Pipe {
    #[cfg(unix)]
    fn open() -> Option<Pipe> {
        let base = std::env::var_os("XDG_RUNTIME_DIR").or_else(|| std::env::var_os("TMPDIR")).map_or_else(|| "/tmp".into(), PathBuf::from);
        // From a Flatpak or Snap it is one or more folders deeper.
        let inside = |folder: &str| std::fs::read_dir(base.join(folder)).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
        let mut folders = vec![base.clone(), base.join("snap.discord")];
        folders.extend(inside("app"));
        folders.extend(inside(".flatpak").into_iter().map(|p| p.join("xdg-run")));
        let stream = folders.iter().flat_map(|f| (0..3).map(move |n| f.join(format!("discord-ipc-{n}")))).find_map(|p| Stream::connect(p).ok())?;
        for set in [Stream::set_read_timeout, Stream::set_write_timeout] {
            set(&stream, Some(Duration::from_secs(5))).ok()?;
        }
        Some(Pipe(stream))
    }

    #[cfg(not(unix))]
    fn open() -> Option<Pipe> {
        (0..3).find_map(|n| std::fs::File::options().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}")).ok()).map(Pipe)
    }

    fn send(&mut self, kind: u32, what: &Value) -> io::Result<()> {
        let text = what.to_string();
        let mut all = Vec::with_capacity(text.len() + 8);
        all.extend(kind.to_le_bytes());
        all.extend((text.len() as u32).to_le_bytes());
        all.extend(text.as_bytes());
        self.0.write_all(&all)
    }

    fn answer(&mut self) -> io::Result<(u32, Vec<u8>)> {
        let mut head = [0; 8];
        self.0.read_exact(&mut head)?;
        let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let mut body = vec![0; number(4).min(1 << 20) as usize];
        self.0.read_exact(&mut body)?;
        Ok((number(0), body))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_of_one_letter_are_made_longer() {
        let song = crate::queue::tests::song("/1", "唱", "Ado");
        let a = super::activity(&song, 1000, 180_000);
        assert_eq!((a["details"].as_str(), a["state"].as_str()), (Some("唱\u{200b}"), Some("Ado")));
        assert_eq!((a["timestamps"]["start"].as_i64(), a["timestamps"]["end"].as_i64()), (Some(1000), Some(181_000)));
    }
}

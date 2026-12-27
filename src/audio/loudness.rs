//! How loud each song is, to play them all equally loud. Measured once, just
//! before a song's turn comes, and kept.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::decode::Reader;
use super::dsp::{from_db, Loudness};

/// What nearly all music of today has, until the song is measured.
const USUAL: f32 = -9.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Measured {
    /// Of the file, to notice when it is another one: size and age.
    file: (u64, u64),
    lufs: f32,
    peak: f32,
}

type Known = HashMap<PathBuf, Measured>;

fn known() -> &'static Mutex<Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(|| Mutex::new(std::fs::read_to_string(kept_in()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
}

fn kept_in() -> PathBuf {
    crate::system::cache_dir().join("loudness.json")
}

fn stamp(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs()))
}

/// The gain with which this song is as loud as `target` (in LUFS), and
/// whether that is measured already.
pub fn gain(path: &Path, target: f32) -> (f32, bool) {
    let measured = known().lock().unwrap().get(path).copied().filter(|m| Some(m.file) == stamp(path));
    match measured {
        // Quiet songs are only raised as far as their peaks allow.
        Some(m) => (from_db(target - m.lufs).min(0.98 / m.peak.max(0.05)).max(0.05), true),
        None => (from_db(target - USUAL).min(1.0), false),
    }
}

/// Measures a song in the background, one after the other; then calls `done`.
pub fn measure(path: &Path, done: impl FnOnce() + Send + 'static) {
    type Order = (PathBuf, Box<dyn FnOnce() + Send>);
    static WORKER: OnceLock<Sender<Order>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Order>();
        std::thread::spawn(move || {
            while let Ok((path, done)) = rx.recv() {
                let (Some(file), Ok((lufs, peak))) = (stamp(&path), listen(&path)) else { continue };
                let text = {
                    let mut known = known().lock().unwrap();
                    known.insert(path, Measured { file, lufs, peak });
                    serde_json::to_string(&*known)
                };
                if let Ok(text) = text {
                    crate::persist::write_later(kept_in(), text);
                }
                done();
            }
        });
        tx
    });
    let _ = worker.send((path.to_path_buf(), Box::new(done)));
}

fn listen(path: &Path) -> anyhow::Result<(f32, f32)> {
    let mut reader = Reader::open(path, Duration::ZERO)?;
    let mut meter = Loudness::new(reader.rate);
    while let Some(piece) = reader.next()? {
        meter.add(&piece);
        // Not in a hurry: the music that plays goes first.
        std::thread::yield_now();
    }
    Ok((meter.result().unwrap_or(USUAL), meter.peak))
}

#[cfg(test)]
mod tests {
    /// Against ffmpeg's own meter, on real songs: `SONGS=folder cargo test … -- --ignored loudness`.
    #[test]
    #[ignore = "needs songs"]
    fn agrees_with_ffmpeg() {
        let dir = std::env::var("SONGS").expect("SONGS");
        for song in std::fs::read_dir(dir).unwrap().flatten().take(6) {
            let (lufs, peak) = super::listen(&song.path()).unwrap();
            let out = std::process::Command::new("ffmpeg").args(["-nostats", "-i"]).arg(song.path()).args(["-map", "0:a", "-af", "ebur128", "-f", "null", "-"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stderr).to_string();
            let theirs: f32 = text.rsplit("I:").next().unwrap().trim().split(' ').next().unwrap().parse().unwrap();
            println!("{:5.1} LUFS (ffmpeg {theirs:5.1}), peak {peak:.2}", lufs);
            assert!((lufs - theirs).abs() < 0.3);
        }
    }
}

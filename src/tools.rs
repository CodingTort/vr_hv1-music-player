//! The free programs that songs from YouTube need: yt-dlp finds and loads
//! them, deno works out YouTube's riddles for it, ffmpeg converts. Where the
//! system doesn't have them, the player fetches them from their makers.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use crate::system;

const NAMES: [&str; 3] = ["yt-dlp", "ffmpeg", "deno"];

/// Where each comes from for this system, and about how many MB it is.
fn sources() -> Option<[(&'static str, String, u64); 3]> {
    use std::env::consts::{ARCH, OS};
    let github = |project: &str, file: &str| format!("https://github.com/{project}/releases/latest/download/{file}");
    let ytdlp = |file: &str| github("yt-dlp/yt-dlp", file);
    let deno = |system: &str| github("denoland/deno", &format!("deno-{system}.zip"));
    let ffmpeg = |system: &str| format!("https://ffmpeg.martin-riedl.de/redirect/latest/{system}/release/ffmpeg.zip");
    let (y, f, d) = match (OS, ARCH) {
        ("windows", _) => ((ytdlp("yt-dlp.exe"), 24), (github("BtbN/FFmpeg-Builds", "ffmpeg-master-latest-win64-lgpl-shared.zip"), 85), (deno("x86_64-pc-windows-msvc"), 44)),
        ("macos", "aarch64") => ((ytdlp("yt-dlp_macos"), 38), (ffmpeg("macos/arm64"), 30), (deno("aarch64-apple-darwin"), 40)),
        ("macos", _) => ((ytdlp("yt-dlp_macos"), 38), (ffmpeg("macos/amd64"), 34), (deno("x86_64-apple-darwin"), 44)),
        ("linux", "x86_64") => ((ytdlp("yt-dlp_linux"), 41), (ffmpeg("linux/amd64"), 34), (deno("x86_64-unknown-linux-gnu"), 43)),
        ("linux", "aarch64") => ((ytdlp("yt-dlp_linux_aarch64"), 41), (ffmpeg("linux/arm64"), 32), (deno("aarch64-unknown-linux-gnu"), 42)),
        _ => return None,
    };
    Some([(NAMES[0], y.0, y.1), (NAMES[1], f.0, f.1), (NAMES[2], d.0, d.1)])
}

/// Those that aren't on this computer.
pub fn missing() -> Vec<&'static str> {
    NAMES.into_iter().filter(|n| system::find(n).is_none()).collect()
}

/// Whether nothing at all works without one of these (yt-dlp manages some
/// songs without deno).
pub fn needed(missing: &[&str]) -> bool {
    missing.iter().any(|n| *n != "deno")
}

/// "yt-dlp, ffmpeg and deno".
pub fn listed(names: &[&str]) -> String {
    match names {
        [one] => one.to_string(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
        [] => String::new(),
    }
}

/// About how many MB it is to fetch them; `None`: they aren't made for this
/// system.
pub fn size(names: &[&str]) -> Option<u64> {
    Some(sources()?.iter().filter(|s| names.contains(&s.0)).map(|s| s.2).sum())
}

/// How many bytes have arrived.
static ARRIVED: AtomicU64 = AtomicU64::new(0);

/// MB that have arrived, while they are fetched.
pub fn arrived() -> u64 {
    ARRIVED.load(Relaxed) / 1_000_000
}

/// Fetches the ones that are missing.
pub async fn fetch() -> Result<(), String> {
    let missing = missing();
    let sources = sources().ok_or("They aren't made for this system. Please install them yourself.")?;
    let dir = system::tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    ARRIVED.store(0, Relaxed);
    let mut before = 0;
    for (name, url, _) in sources.iter().filter(|s| missing.contains(&s.0)) {
        let part = dir.join(format!("{name}.part"));
        let _ = std::fs::remove_file(&part);
        let mut curl = system::async_command("curl");
        curl.args(["--silent", "--show-error", "--fail", "--location", "--connect-timeout", "15", "--speed-limit", "1000", "--speed-time", "60", "-o", &format!("{name}.part"), url]).current_dir(&dir);
        let run = curl.stdin(Stdio::null()).kill_on_drop(true).output();
        tokio::pin!(run);
        let here = || std::fs::metadata(&part).map_or(0, |m| m.len());
        let out = loop {
            tokio::select! {
                out = &mut run => break out,
                () = tokio::time::sleep(Duration::from_millis(250)) => ARRIVED.store(before + here(), Relaxed),
            }
        };
        let out = out.map_err(|e| format!("Couldn't run curl: {e}"))?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&part);
            return Err(format!("Couldn't get {name}: {}", system::curl_error(&out.stderr)));
        }
        before += here();
        let (name, zipped) = (*name, url.ends_with(".zip"));
        let unpack = tokio::task::spawn_blocking(move || unpack(name, &part, zipped));
        unpack.await.map_err(|e| e.to_string())?.map_err(|e| format!("Couldn't unpack {name}: {e}"))?;
    }
    Ok(())
}

/// Puts a program that has arrived in its place.
fn unpack(name: &str, part: &PathBuf, zipped: bool) -> std::io::Result<()> {
    let dir = system::tools_dir();
    let program = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut files = vec![program.clone()];
    if zipped {
        // ffmpeg for Windows comes with its parts next to it.
        let wanted = |path: &str| {
            let file = path.rsplit('/').next().unwrap_or("");
            file == program || file == "ffprobe.exe" || file.ends_with(".dll")
        };
        let mut inside = unzip(&std::fs::read(part)?, wanted)?;
        // The program itself comes last: once it is there, all of it is.
        inside.sort_by_key(|(path, _)| path.ends_with(&program));
        files.extend(inside.iter().map(|(path, _)| path.rsplit('/').next().unwrap_or("").to_string()));
        for ((_, bytes), file) in inside.iter().zip(&files[1..]) {
            let new = dir.join(format!("{file}.new"));
            std::fs::write(&new, bytes)?;
            std::fs::rename(new, dir.join(file))?;
        }
        std::fs::remove_file(part)?;
    } else {
        std::fs::rename(part, dir.join(&program))?;
    }
    #[cfg(unix)]
    for file in &files {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join(file), std::fs::Permissions::from_mode(0o755))?;
    }
    if dir.join(&program).is_file() { Ok(()) } else { Err(std::io::Error::other("it isn't in there")) }
}

/// The files in a `.zip` whose path is `wanted`.
fn unzip(all: &[u8], wanted: impl Fn(&str) -> bool) -> std::io::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read;
    let number = |at: usize, bytes: usize| all.get(at..at + bytes).map_or(0, |b| b.iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b)));
    let damaged = || std::io::Error::other("the file is damaged");
    let end = (0..all.len().saturating_sub(21)).rev().take(66_000).find(|&at| all[at..].starts_with(b"PK\x05\x06")).ok_or_else(damaged)?;
    let mut at = number(end + 16, 4);
    let mut files = Vec::new();
    for _ in 0..number(end + 10, 2) {
        if !all.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Err(damaged());
        }
        let (name, extra, comment) = (number(at + 28, 2), number(at + 30, 2), number(at + 32, 2));
        let path = String::from_utf8_lossy(all.get(at + 46..at + 46 + name).unwrap_or_default()).into_owned();
        if wanted(&path) {
            let (method, packed, size, head) = (number(at + 10, 2), number(at + 20, 4), number(at + 24, 4), number(at + 42, 4));
            let from = head + 30 + number(head + 26, 2) + number(head + 28, 2);
            let mut packed = all.get(from..from + packed).ok_or_else(damaged)?;
            let mut bytes = Vec::with_capacity(size);
            if method == 8 { flate2::read::DeflateDecoder::new(packed).read_to_end(&mut bytes)? } else { packed.read_to_end(&mut bytes)? };
            if bytes.len() != size {
                return Err(damaged());
            }
            files.push((path, bytes));
        }
        at += 46 + name + extra + comment;
    }
    Ok(files)
}

/// YouTube changes often, and yt-dlp with it: the player's own copy brings
/// itself up to date once a week.
pub async fn keep_fresh() {
    let dir = system::tools_dir();
    let own = dir.join(format!("yt-dlp{}", std::env::consts::EXE_SUFFIX));
    let new = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(7 * 86_400)));
    let checked = dir.join("checked");
    if own.is_file() && !new(&own) && !new(&checked) && std::fs::write(&checked, "").is_ok() {
        let _ = system::async_command("yt-dlp").args(["--ignore-config", "--update"]).stdin(Stdio::null()).output().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_zip_files() {
        // Made by hand: "bin/a.dll" stored, "readme" deflated.
        let mut zip = Vec::new();
        let mut list = Vec::new();
        let deflated = {
            use std::io::Read;
            let mut out = Vec::new();
            flate2::read::DeflateEncoder::new(&b"hello hello hello hello"[..], flate2::Compression::best()).read_to_end(&mut out).unwrap();
            out
        };
        for (name, method, packed, size) in [("bin/a.dll", 0u8, b"abc".to_vec(), 3u32), ("readme", 8, deflated, 23)] {
            let at = zip.len() as u32;
            let sizes = [(packed.len() as u32).to_le_bytes(), size.to_le_bytes()].concat();
            zip.extend([b"PK\x03\x04".as_slice(), &[20, 0, 0, 0, method, 0, 0, 0, 0, 0, 0, 0, 0, 0], &sizes, &[name.len() as u8, 0, 0, 0], name.as_bytes(), &packed].concat());
            list.extend([b"PK\x01\x02".as_slice(), &[20, 0, 20, 0, 0, 0, method, 0, 0, 0, 0, 0, 0, 0, 0, 0], &sizes, &[name.len() as u8, 0], &[0; 12], &at.to_le_bytes(), name.as_bytes()].concat());
        }
        let at = zip.len() as u32;
        let length = list.len() as u32;
        zip.extend(list);
        zip.extend([b"PK\x05\x06".as_slice(), &[0, 0, 0, 0, 2, 0, 2, 0], &length.to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
        let all = unzip(&zip, |_| true).unwrap();
        assert_eq!(all, vec![("bin/a.dll".to_string(), b"abc".to_vec()), ("readme".to_string(), b"hello hello hello hello".to_vec())]);
        assert_eq!(unzip(&zip, |p| p.ends_with(".dll")).unwrap().len(), 1);
        assert!(unzip(&zip[..40], |_| true).is_err());
    }
}

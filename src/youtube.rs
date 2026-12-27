// ── YouTube search & download via yt-dlp ─────────────────────────────────────
//
// lavanda itself has no networking code, so this module shells out to yt-dlp,
// which is kept separate from the rest of the app and is entirely optional:
// if yt-dlp is not installed every entry point returns a clear error instead
// of failing silently.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;

use crate::config::Config;
use crate::system::async_command;

/// How long to wait for a search before giving up.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(60);

/// How long to wait for a download before giving up.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// A single result from a YouTube search.
#[derive(Debug, Clone, serde::Serialize, Deserialize)]
pub struct YtResult {
    pub id: String,
    pub title: String,
    pub uploader: String,
    pub duration: String,
    pub url: String,
}

/// Raw shape of the entry objects inside yt-dlp's search JSON.
///
/// Every field is optional: YouTube results vary a lot (live streams have no
/// duration, some uploads have no uploader, etc.) and a missing field should
/// degrade to a blank cell rather than fail the whole search.
#[derive(Deserialize)]
struct RawEntry {
    id: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    duration_string: Option<String>,
    duration: Option<f64>,
    webpage_url: Option<String>,
    /// Entries of a playlist read with --flat-playlist carry their link here.
    url: Option<String>,
}

/// `ytsearchN:` returns a playlist wrapper whose results live under `entries`.
/// Plain (non-search) extractions come back as a bare entry, so accept both.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawPayload {
    Playlist {
        entries: Vec<RawEntry>,
        #[serde(default)]
        title: Option<String>,
    },
    Single(Box<RawEntry>),
}

/// What is missing for anything from YouTube to work.
pub fn preflight() -> Option<String> {
    let missing = crate::tools::missing();
    crate::tools::needed(&missing).then(|| format!("{LACKING} {}, which this computer doesn't have yet", crate::tools::listed(&missing)))
}

/// Formats a second count as m:ss (or h:mm:ss).
fn fmt_duration(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// What is said when YouTube gives this computer nothing, whichever song it is
/// asked for.
const OFFLINE: &str = "No connection to YouTube";
const REFUSED: &str = "YouTube is refusing this computer for now, as it does after many requests or with a VPN. Try again later";
const LACKING: &str = "Songs from YouTube need";

/// Whether this keeps all other songs from coming too.
pub fn is_shut(error: &str) -> bool {
    [OFFLINE, REFUSED, LACKING].iter().any(|e| error.starts_with(e))
}

/// A line of yt-dlp's errors without its prefixes and advice.
pub fn plain_error(line: &str) -> String {
    let line = line.trim().trim_start_matches("ERROR: ");
    // "[youtube] dQw4w9WgXcQ: Video unavailable"
    let line = match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((_, rest)) => rest.split_once(": ").filter(|(id, _)| !id.contains(' ')).map_or(rest, |(_, said)| said),
        None => line,
    };
    let line = ["; please report", " (caused by", " Use --cookies"].iter().fold(line, |l, cut| l.split(cut).next().unwrap_or(l)).trim();
    let says = |words: &[&str]| words.iter().any(|w| line.contains(w));
    if says(&["name resolution", "Name or service not known", "unreachable", "timed out", "Connection refused"]) {
        return OFFLINE.into();
    }
    if says(&["not a bot", "rate-limited", "HTTP Error 429"]) {
        return REFUSED.into();
    }
    line.to_string()
}

/// Condenses yt-dlp's multi-line stderr into something readable in a small
/// dialog. Bot checks and age-gates bury the useful line in the noise, so keep
/// the first few meaningful lines rather than the very last one.
fn clean_error(stderr: &str, stdout: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for src in [stderr, stdout] {
        for line in src.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('[') || l.starts_with('{') {
                continue;
            }
            lines.push(plain_error(l));
            if lines.len() == 4 {
                break;
            }
        }
        if !lines.is_empty() {
            break;
        }
    }
    if let Some(all) = lines.iter().find(|l| [OFFLINE, REFUSED].contains(&l.as_str())) {
        all.clone()
    } else if lines.is_empty() {
        // Lines in brackets tell how far it is, unless there is nothing else.
        stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("yt-dlp failed without saying why").to_string()
    } else {
        lines.join(" · ")
    }
}

/// Searches YouTube and returns up to `limit` results.
///
/// Note: this queries YouTube proper. YouTube Music has no public search API,
/// so results come from the regular YouTube catalogue.
pub async fn search(query: &str, limit: usize) -> Result<Vec<YtResult>, String> {
    let results = search_once(query, limit).await?;
    // YouTube sometimes serves a search-page layout from which the quick
    // (--flat-playlist) results carry no channel names. Asking again costs
    // about a second and usually gets them back.
    if !results.is_empty() && results.iter().all(|r| r.uploader.is_empty()) {
        if let Ok(again) = search_once(query, limit).await {
            if again.iter().any(|r| !r.uploader.is_empty()) {
                return Ok(again);
            }
        }
    }
    Ok(results)
}

async fn search_once(query: &str, limit: usize) -> Result<Vec<YtResult>, String> {
    let cfg = crate::config::get();
    if let Some(err) = preflight() {
        return Err(err);
    }

    let target = format!("ytsearch{limit}:{query}");

    let out = tokio::time::timeout(
        SEARCH_TIMEOUT,
        async_command(&cfg.yt_dlp_path)
            // --flat-playlist reads the results off the search page instead of
            // loading every video: ~1 s instead of ~30–60 s for 15 results.
            .args(["--no-warnings", "--ignore-config", "--flat-playlist", "-J"])
            .arg(&target)
            .stdin(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| "search timed out after 60s".to_string())?
    .map_err(|e| format!("could not run yt-dlp: {e}"))?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    if !out.status.success() {
        return Err(clean_error(&stderr, &stdout));
    }

    let payload: RawPayload = serde_json::from_str(&stdout)
        .map_err(|e| format!("could not parse yt-dlp response: {e}"))?;

    let entries = match payload {
        RawPayload::Playlist { entries, .. } => entries,
        RawPayload::Single(e) => vec![*e],
    };
    Ok(to_results(entries))
}

fn to_results(entries: Vec<RawEntry>) -> Vec<YtResult> {
    entries
        .into_iter()
        .filter_map(|e| {
            let id = e.id.clone()?;
            let url = e
                .webpage_url
                .clone()
                .or(e.url.clone().filter(|u| u.starts_with("http")))
                .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={id}"));
            Some(YtResult {
                id,
                title: e.title.unwrap_or_else(|| "unknown".into()),
                uploader: e.uploader.or(e.channel).unwrap_or_default(),
                duration: e
                    .duration
                    .map(fmt_duration)
                    .or(e.duration_string)
                    .unwrap_or_default(),
                url,
            })
        })
        .collect()
}

pub fn link(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

/// Whether this can be a video's id.
pub fn is_id(id: &str) -> bool {
    id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The first albums (or singles) of YouTube Music for these words: their
/// names and songs.
pub async fn albums(words: &str) -> Result<Vec<(String, Vec<YtResult>)>, String> {
    let found = read_link(&format!("https://music.youtube.com/search?{}#albums", crate::system::query(&[("q", words)])), Some(4)).await?;
    let looked: Vec<_> = found.items.into_iter().map(|album| tokio::spawn(async move { read_link(&album.url, Some(200)).await })).collect();
    let mut all = Vec::new();
    for album in looked {
        if let Ok(Ok(Resolved { list_title: Some(title), items })) = album.await {
            all.push((title, items));
        }
    }
    Ok(all)
}

/// The YouTube video id in a watch, youtu.be, shorts or embed link.
fn youtube_id(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .split_once("v=")
        .map(|(_, r)| r)
        .or_else(|| url.split_once("youtu.be/").map(|(_, r)| r))
        .or_else(|| url.split_once("/shorts/").map(|(_, r)| r))
        .or_else(|| url.split_once("/embed/").map(|(_, r)| r))?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(11).collect();
    (id.len() == 11).then_some(id)
}

/// Whether the search box holds a link rather than words to search for.
pub fn looks_like_url(text: &str) -> bool {
    let t = text.trim();
    !t.contains(char::is_whitespace)
        && (t.starts_with("http://")
            || t.starts_with("https://")
            || t.starts_with("youtu.be/")
            || t.starts_with("www.youtube.com/")
            || t.starts_with("youtube.com/")
            || t.starts_with("music.youtube.com/")
            || t.starts_with("m.youtube.com/"))
}

/// What a pasted link points at: one song, or a playlist / album with its
/// title. Read with --flat-playlist, so even long playlists load quickly.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The playlist's or album's name; `None` for a single song.
    pub list_title: Option<String>,
    pub items: Vec<YtResult>,
}

pub async fn resolve(link: &str) -> Result<Resolved, String> {
    read_link(link, None).await
}

/// `most`: only the first so many (a mix never ends).
async fn read_link(link: &str, most: Option<usize>) -> Result<Resolved, String> {
    let cfg = crate::config::get();
    if let Some(err) = preflight() {
        return Err(err);
    }
    let link = link.trim();
    let link = if link.starts_with("http") { link.to_string() } else { format!("https://{link}") };
    let out = tokio::time::timeout(
        SEARCH_TIMEOUT,
        async_command(&cfg.yt_dlp_path)
            .args(["--no-warnings", "--ignore-config", "--flat-playlist", "-J"])
            .args(most.iter().flat_map(|n| ["--playlist-end".to_string(), n.to_string()]))
            .arg(&link)
            .stdin(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| "reading the link timed out after 60s".to_string())?
    .map_err(|e| format!("could not run yt-dlp: {e}"))?;
    if !out.status.success() {
        return Err(clean_error(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    let payload: RawPayload = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("could not read yt-dlp's answer: {e}"))?;
    Ok(match payload {
        RawPayload::Playlist { entries, title } => Resolved {
            list_title: Some(title.map(|t| t.trim_start_matches("Album - ").to_string()).unwrap_or_else(|| "Imported".into())),
            items: to_results(entries),
        },
        RawPayload::Single(e) => Resolved { list_title: None, items: to_results(vec![*e]) },
    })
}

/// A large thumbnail for a preview: full size (1280×720) when the video has
/// one, else the 320×180 one.
pub async fn thumbnail_large(id: String) -> Option<Vec<u8>> {
    if !is_id(&id) {
        return None;
    }
    for name in ["maxresdefault", "mqdefault"] {
        let out = tokio::time::timeout(
            Duration::from_secs(15),
            async_command("curl")
                .args(["--silent", "--fail", "--max-time", "10"])
                .arg(format!("https://i.ytimg.com/vi/{id}/{name}.jpg"))
                .stdin(Stdio::null())
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        if out.status.success() && !out.stdout.is_empty() {
            return Some(out.stdout);
        }
    }
    None
}

/// A search result's thumbnail (a 320×180 JPEG) from YouTube's image server.
pub async fn thumbnail(id: String) -> Option<Vec<u8>> {
    if !is_id(&id) {
        return None;
    }
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        async_command("curl")
            .args(["--silent", "--fail", "--max-time", "10"])
            .arg(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"))
            .stdin(Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

/// Downloads the audio of `url` into the library directory.
///
/// On success returns the final path when yt-dlp reported one. The caller
/// triggers a library rescan regardless — lavanda reads the tags, not the
/// filename.
pub async fn download(url: &str) -> Result<Option<PathBuf>, String> {
    // A song deleted in the last 3 days comes back from the backup dump
    // instead of being downloaded again.
    if let Some(id) = youtube_id(url) {
        if let Some(path) = crate::deleted::restore_by_yt_id(&id) {
            return Ok(Some(path));
        }
    }
    let cfg = crate::config::get();
    if let Some(err) = preflight() {
        return Err(err);
    }

    let dest = cfg.music_path();
    std::fs::create_dir_all(&dest)
        .map_err(|e| format!("could not create {}: {e}", dest.display()))?;

    // Partial files and the thumbnail are staged here and only moved into the
    // library once the download succeeds, so a failure leaves no stray
    // `.webp` next to the music.
    let staging = crate::system::cache_dir().join("downloading");
    let home = format!("home:{}", dest.display());
    let temp = format!("temp:{}", staging.display());
    // Plain stereo: YouTube's surround streams are 3x larger. And as M4A the
    // one that is that already, which nothing gets lost of by converting.
    let stream = match cfg.yt_dlp_format.as_str() {
        "m4a" => "bestaudio[ext=m4a][audio_channels<=2]/bestaudio[audio_channels<=2]/bestaudio",
        _ => "bestaudio[audio_channels<=2]/bestaudio",
    };

    let out = fetch_with(
        &cfg,
        &[
            "-x",
            "-f",
            stream,
            "--audio-format",
            &cfg.yt_dlp_format,
            "--audio-quality",
            &cfg.yt_dlp_quality,
            "--embed-thumbnail",
            "--add-metadata",
            "--no-playlist",
            "--no-warnings",
            "--ignore-config",
            "--no-progress",
            // The path after conversion. It lands on stderr alongside the
            // logs, so both streams are captured and the path is picked
            // out opportunistically. Losing it is not fatal.
            "--print",
            "after_move:%(filepath)s",
            "-P",
            &home,
            "-P",
            &temp,
            "-o",
            &cfg.yt_dlp_output,
            url,
        ],
        false,
    )
    .await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    // Recover the reported filepath: last line that actually exists on disk.
    let reported = format!("{stderr}\n{stdout}")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('[') && !l.starts_with('{'))
        .rev()
        .find_map(|l| {
            let p = PathBuf::from(l);
            p.is_file().then_some(p)
        });

    Ok(reported)
}

/// Runs yt-dlp to download something. YouTube now and then refuses a stream
/// with HTTP 403. A fresh attempt fetches new stream URLs and almost always
/// works, so it is tried a few times. `droppable`: it stops when nobody
/// waits for it any more.
async fn fetch_with(cfg: &Config, args: &[&str], droppable: bool) -> Result<std::process::Output, String> {
    const ATTEMPTS: u32 = 3;
    let mut attempt = 1;
    loop {
        // (On Windows it would answer in the letters of the computer's language.)
        let run = async_command(&cfg.yt_dlp_path).args(["--encoding", "utf-8"]).args(args).stdin(Stdio::null()).kill_on_drop(droppable).output();
        let out = tokio::time::timeout(DOWNLOAD_TIMEOUT, run)
            .await
            .map_err(|_| "download timed out after 15 minutes".to_string())?
            .map_err(|e| format!("could not run yt-dlp: {e}"))?;
        if out.status.success() {
            return Ok(out);
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !stderr.contains("HTTP Error 403") || attempt == ATTEMPTS {
            return Err(clean_error(&stderr, &String::from_utf8_lossy(&out.stdout)));
        }
        attempt += 1;
    }
}

/// Only the sound of a video, into a folder of its own, to be played right
/// away: as YouTube has it, without converting it.
pub async fn sound(id: &str, folder: &std::path::Path) -> Result<PathBuf, String> {
    let cfg = crate::config::get();
    if let Some(err) = preflight() {
        return Err(err);
    }
    let name = folder.join("song.%(ext)s").display().to_string();
    let link = format!("https://www.youtube.com/watch?v={id}");
    let args = ["-x", "-f", "bestaudio[ext=m4a][audio_channels<=2]/bestaudio[audio_channels<=2]/bestaudio", "--audio-format", "m4a", "--no-playlist", "--no-warnings", "--ignore-config", "--no-progress", "-o", &name, &link];
    fetch_with(&cfg, &args, true).await?;
    Some(folder.join("song.m4a")).filter(|f| f.is_file()).ok_or_else(|| "the sound didn't arrive".to_string())
}

/// What YouTube plays after a video: its "mix" of songs that go with it.
pub async fn mix(id: &str) -> Result<Vec<YtResult>, String> {
    read_link(&format!("https://www.youtube.com/watch?v={id}&list=RD{id}"), Some(25)).await.map(|r| r.items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_lose_prefixes_and_advice() {
        let offline = "ERROR: [youtube] abcdefghijk: Unable to download API page: [Errno -3] Temporary failure in name resolution (caused by TransportError('x')); please report this issue on https://github.com";
        assert_eq!(plain_error(offline), "No connection to YouTube");
        assert_eq!(plain_error("ERROR: [youtube] abcdefghijk: Private video. Sign in if you've been granted access"), "Private video. Sign in if you've been granted access");
        let robot = "ERROR: [youtube] abcdefghijk: Sign in to confirm you’re not a bot. This helps protect our community. Use --cookies-from-browser or --cookies for the authentication.";
        assert_eq!(plain_error(robot), REFUSED);
        assert_eq!(clean_error(&format!("WARNING: [youtube] No title found in player responses\n{robot}"), ""), REFUSED);
        assert_eq!(plain_error("ERROR: Unsupported URL: https://example.com"), "Unsupported URL: https://example.com");
    }

    #[test]
    fn video_ids_are_found_in_links() {
        for link in [
            "https://www.youtube.com/watch?v=abcdefghijk",
            "https://music.youtube.com/watch?v=abcdefghijk&list=PL123",
            "https://youtu.be/abcdefghijk",
            "https://www.youtube.com/shorts/abcdefghijk",
        ] {
            assert_eq!(youtube_id(link).as_deref(), Some("abcdefghijk"), "{link}");
        }
        assert_eq!(youtube_id("https://example.com/no-id"), None);
    }

    #[test]
    fn links_are_told_apart_from_searches() {
        for link in [
            "https://www.youtube.com/watch?v=abcdefghijk",
            "https://youtu.be/abcdefghijk",
            "youtu.be/abcdefghijk",
            "https://music.youtube.com/playlist?list=OLAK5uy_example",
            "music.youtube.com/watch?v=abcdefghijk",
            "  https://soundcloud.com/someone/a-song  ",
        ] {
            assert!(looks_like_url(link), "{link}");
        }
        for words in ["lofi hip hop", "youtube.com is great", "Ado うっせぇわ", "https://a b"] {
            assert!(!looks_like_url(words), "{words}");
        }
    }

    #[test]
    fn playlist_and_single_answers_parse() {
        // Shapes of yt-dlp's -J --flat-playlist output (trimmed).
        let list = r#"{"_type":"playlist","title":"Album - Night Songs","entries":[
            {"id":"abcdefghijk","title":"One","url":"https://www.youtube.com/watch?v=abcdefghijk","duration":201},
            {"id":"bcdefghijkl","title":"Two","channel":"Band"}]}"#;
        let RawPayload::Playlist { entries, title } = serde_json::from_str(list).unwrap() else { panic!() };
        assert_eq!(title.as_deref(), Some("Album - Night Songs"));
        let items = to_results(entries);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://www.youtube.com/watch?v=abcdefghijk");
        assert_eq!(items[0].duration, "3:21");
        assert_eq!(items[1].uploader, "Band");
        assert_eq!(items[1].url, "https://www.youtube.com/watch?v=bcdefghijkl");
        let single = r#"{"id":"abcdefghijk","title":"One","webpage_url":"https://www.youtube.com/watch?v=abcdefghijk","duration_string":"3:21"}"#;
        let RawPayload::Single(e) = serde_json::from_str(single).unwrap() else { panic!() };
        assert_eq!(to_results(vec![*e])[0].title, "One");
    }
}

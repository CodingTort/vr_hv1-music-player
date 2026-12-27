//! The pictures artists and albums are shown with: what an artist chose for
//! their YouTube channel, and the album covers of the music catalogue. Each
//! is fetched when a card that needs it comes into view, and kept on disk.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::Semaphore;

use crate::catalog::fit;
use crate::lyrics::normalize;
use crate::system::async_command;

/// After this long an artist may have another picture.
const MONTH: Duration = Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Picture {
    /// An artist's, by name in lowercase.
    Artist(String),
    /// An album's, by the link to it.
    Album(String),
}

pub fn dir() -> PathBuf {
    crate::system::cache_dir().join("pictures")
}

impl Picture {
    /// Where it is kept. An empty file there says that it was looked for in
    /// vain.
    pub fn file(&self) -> PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        dir().join(format!("{:016x}.jpg", h.finish()))
    }

    pub fn is_here(&self) -> bool {
        std::fs::metadata(self.file()).is_ok_and(|m| m.len() > 0)
    }

    pub fn is_due(&self) -> bool {
        let fetched = std::fs::metadata(self.file()).and_then(|m| m.modified()).ok();
        fetched.is_none_or(|t| matches!(self, Picture::Artist(_)) && t.elapsed().is_ok_and(|age| age > MONTH))
    }

    pub async fn fetch(self) -> Result<(), String> {
        let file = self.file();
        let link = match self {
            Picture::Artist(name) => channel_picture(&name).await?,
            Picture::Album(link) => Some(link),
        };
        let bytes = match link {
            Some(link) => download(&link).await?,
            // One found earlier stays.
            None => std::fs::read(&file).unwrap_or_default(),
        };
        let new = file.with_extension("tmp");
        std::fs::create_dir_all(dir()).and_then(|_| std::fs::write(&new, bytes)).and_then(|_| std::fs::rename(&new, &file)).map_err(|e| e.to_string())
    }
}

// ── Pictures of one's own ─────────────────────────────────────────────────────

/// Where the pictures are kept that somebody chose for a playlist, an artist
/// or an album.
pub fn own_dir() -> PathBuf {
    crate::system::data_dir().join("pictures")
}

/// What a playlist's picture is kept under. (For the others see
/// `Page::pictured`.)
pub fn of_playlist(name: &str) -> String {
    format!("playlist/{name}")
}

pub fn own(what: &str) -> Option<PathBuf> {
    crate::persist::get(|db| db.own_pictures.get(what).map(|f| own_dir().join(f))).filter(|f| f.is_file())
}

/// Takes a copy of the picture `from`, or goes back to the usual one.
pub fn choose(what: String, from: Option<&Path>) -> Result<(), String> {
    let new = from.map(|path| {
        let px = image::open(path).map_err(|e| e.to_string())?.resize_to_fill(640, 640, image::imageops::FilterType::Triangle).to_rgb8();
        // A new name each time, as pictures are remembered by their file.
        let name = format!("{:016x}.jpg", rand::random::<u64>());
        std::fs::create_dir_all(own_dir()).map_err(|e| e.to_string())?;
        px.save(own_dir().join(&name)).map_err(|e| e.to_string())?;
        Ok::<_, String>(name)
    });
    let new = new.transpose()?;
    let old = crate::persist::write(|db| match new {
        Some(name) => db.own_pictures.insert(what, name),
        None => db.own_pictures.remove(&what),
    });
    if let Some(old) = old {
        let _ = std::fs::remove_file(own_dir().join(old));
    }
    Ok(())
}

async fn download(link: &str) -> Result<Vec<u8>, String> {
    static A_FEW: Semaphore = Semaphore::const_new(4);
    let _turn = A_FEW.acquire().await;
    if !link.starts_with("https://") {
        return Err(format!("not a link to a picture: {link}"));
    }
    let mut curl = async_command("curl");
    curl.args(["--silent", "--show-error", "--fail", "--proto", "=https", "--max-time", "20", "--max-filesize", "5000000"]).arg(link);
    let out = curl.stdin(Stdio::null()).kill_on_drop(true).output().await.map_err(|e| format!("could not run curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().into());
    }
    image::load_from_memory(&out.stdout).map_err(|e| e.to_string())?;
    Ok(out.stdout)
}

// ── An artist's channel ───────────────────────────────────────────────────────

/// One of the channels YouTube finds.
#[derive(Debug, Deserialize)]
struct Channel {
    title: String,
    channel_is_verified: Option<bool>,
    thumbnails: Vec<Thumbnail>,
}

#[derive(Debug, Deserialize)]
struct Thumbnail {
    url: String,
}

/// The link to the picture of this artist's channel, if there is one.
async fn channel_picture(artist: &str) -> Result<Option<String>, String> {
    // Each is a second's work, so not all of a full page at once.
    static TWO: Semaphore = Semaphore::const_new(2);
    let _turn = TWO.acquire().await;
    let cfg = crate::config::get();
    if let Some(e) = crate::youtube::preflight() {
        return Err(e);
    }
    // (sp: only channels)
    let search = format!("https://www.youtube.com/results?search_query={}&sp=EgIQAg%3D%3D", crate::system::url_encode(artist));
    let mut yt = async_command(&cfg.yt_dlp_path);
    yt.args(["--no-warnings", "--ignore-config", "--flat-playlist", "-J", "--playlist-items", "1-8"]).arg(search);
    let out = tokio::time::timeout(Duration::from_secs(60), yt.stdin(Stdio::null()).kill_on_drop(true).output());
    let out = out.await.map_err(|_| "YouTube took too long".to_string())?.map_err(|e| format!("could not run yt-dlp: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().into());
    }
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("could not read yt-dlp's answer: {e}"))?;
    let found: Vec<Channel> = found["entries"].as_array().into_iter().flatten().filter_map(|c| Channel::deserialize(c).ok()).collect();
    Ok(pick(artist, &found).and_then(link))
}

/// The artist's own channel, which YouTube has verified, else the one that
/// it made for their songs. Rather none than another artist's.
fn pick<'a>(artist: &str, found: &'a [Channel]) -> Option<&'a Channel> {
    let verified = |c: &&Channel| c.channel_is_verified == Some(true);
    let own = found.iter().filter(verified).find(|c| same(&c.title, artist));
    // "Kenshi Yonezu 米津玄師"; further down the list it's somebody else.
    let first = || found.first().filter(verified).filter(|c| fit(artist, &c.title) > 0);
    let songs = || found.iter().find(|c| c.title.strip_suffix(" - Topic").is_some_and(|name| same(name, artist)));
    own.or_else(first).or_else(songs)
}

/// Whether a channel is called like the artist, apart from "Official YouTube
/// Channel" and the like.
fn same(channel: &str, artist: &str) -> bool {
    let plain = |name: &str| {
        let words = ["official", "youtube", "channel", "公式", "チャンネル", "オフィシャル", "공식", "채널"];
        normalize(&words.iter().fold(name.to_lowercase(), |name, word| name.replace(word, "")))
    };
    !plain(artist).is_empty() && plain(channel) == plain(artist)
}

/// A link to the channel's picture in the size it is needed.
fn link(channel: &Channel) -> Option<String> {
    let url = &channel.thumbnails.last()?.url;
    let url = if url.starts_with("//") { format!("https:{url}") } else { url.clone() };
    Some(match url.rfind("=s") {
        Some(i) => format!("{}=s400-c-k-c0x00ffffff-no-rj", &url[..i]),
        None => url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Channels as YouTube lists them; a "+" says that it is verified.
    fn picked(artist: &str, found: &[&str]) -> Option<String> {
        let channel = |name: &&str| Channel {
            title: name.trim_end_matches('+').into(),
            channel_is_verified: name.ends_with('+').then_some(true),
            thumbnails: Vec::new(),
        };
        pick(artist, &found.iter().map(channel).collect::<Vec<_>>()).map(|c| c.title.clone())
    }

    #[test]
    fn the_artists_own_channel_is_found() {
        assert_eq!(picked("ado", &["Ado+", "Ado - Topic", "ADOCLIPS"]).unwrap(), "Ado");
        assert_eq!(picked("myth & roid", &["MYTH & ROID Official Channel+", "MYTH & ROID - Topic"]).unwrap(), "MYTH & ROID Official Channel");
        // The other verified one of that name is somebody else.
        assert_eq!(picked("queen", &["Queen Official+", "Queen - Topic", "Queen+"]).unwrap(), "Queen Official");
        // Named in two scripts.
        assert_eq!(picked("米津玄師", &["Kenshi Yonezu  米津玄師+", "米津玄師"]).unwrap(), "Kenshi Yonezu  米津玄師");
        assert_eq!(picked("yena", &["YENA(최예나)+", "YENA - Topic"]).unwrap(), "YENA(최예나)");
        assert_eq!(picked("official髭男dism", &["Official髭男dism+"]).unwrap(), "Official髭男dism");
    }

    #[test]
    fn a_channel_of_another_name_is_not_the_artists() {
        // Their own channel goes by another name; YouTube's one for their songs doesn't.
        assert_eq!(picked("bts", &["BANGTANTV+", "BTS - Topic", "BTS Joah"]).unwrap(), "BTS - Topic");
        assert_eq!(picked("v", &["Vlad and Niki+", "STUDIO V+", "V fan"]), None);
        assert_eq!(picked("nobody", &["nobody", "Nobody Else"]), None);
        assert!(!same("YouTube Channel", "Official"));
        assert_eq!(picked("ado", &[]), None);
    }

    #[test]
    fn pictures_are_asked_for_in_the_right_size() {
        let of = |url: &str| link(&Channel { title: String::new(), channel_is_verified: None, thumbnails: vec![Thumbnail { url: "small".into() }, Thumbnail { url: url.into() }] });
        assert_eq!(of("//yt3.ggpht.com/a=sB_c=s176-c-k-c0x00ffffff-no-rj-mo").unwrap(), "https://yt3.ggpht.com/a=sB_c=s400-c-k-c0x00ffffff-no-rj");
        assert_eq!(of("https://example.com/picture.jpg").unwrap(), "https://example.com/picture.jpg");
    }
}

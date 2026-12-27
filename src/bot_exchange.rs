//! Playlists ↔ YoutubeMusicDiscordBot queue.
//!
//! The Discord bot (Mooshy-Swags/YoutubeMusicDiscordBot) saves its queue in
//! `<bot data>/playlist_cache.json` as `songs_queue` (song objects) plus
//! `id_queue` (YouTube ids), with the downloaded audio in `music_cache/`.
//! This module reads and writes that file directly, so a playlist from this
//! player can become the bot's queue and the bot's queue can come back as a
//! playlist here. Song metadata in the bot's queue mirrors the fields its
//! `music.py` fills in from yt-dlp.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::library::models::Track;
use crate::playlist_io::Row;

/// Default location of the bot data folder (a clone of the bot repo).
pub const DEFAULT_DIR: &str = "~/src/YoutubeMusicDiscordBot/data";
/// The bot's saved queue file, in the data folder.
pub const QUEUE_FILE: &str = "playlist_cache.json";

/// One song as the bot stores it in `songs_queue`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BotSong {
    #[serde(default)]
    pub song_id: String,
    #[serde(default)]
    pub song_name: String,
    #[serde(default)]
    pub song_artist: String,
    #[serde(default)]
    pub song_duration: Option<f64>,
    #[serde(default)]
    pub song_album: Option<String>,
    #[serde(default)]
    pub song_cover: Option<String>,
}

/// The bot's `playlist_cache.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BotQueue {
    #[serde(default)]
    pub songs_queue: Vec<BotSong>,
    #[serde(default)]
    pub id_queue: Vec<String>,
    #[serde(default)]
    pub current_song: u32,
    #[serde(default)]
    pub songs_played: u32,
    /// Not used by the bot itself; kept here so a playlist exported from this
    /// player keeps its name when it is imported back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_name: Option<String>,
}

/// What an export wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportReport {
    pub written: usize,
    /// Songs without a YouTube id (files not downloaded from YouTube), which
    /// the bot cannot play and which were left out.
    pub skipped: usize,
}

pub fn queue_file(dir: &Path) -> PathBuf {
    dir.join(QUEUE_FILE)
}

fn missing_dir(dir: &Path) -> String {
    format!(
        "Discord bot data folder not found: {} (set bot_data_dir in {})",
        dir.display(),
        crate::config::config_path().display()
    )
}

/// Replaces the bot's saved queue with a playlist from this player. The bot
/// reads it the next time it starts (and then downloads the songs itself).
pub fn export_playlist(dir: &Path, name: &str, tracks: &[&Track]) -> Result<ExportReport, String> {
    if !dir.is_dir() {
        return Err(missing_dir(dir));
    }
    let mut songs = Vec::new();
    let mut ids = Vec::new();
    let mut skipped = 0;
    for track in tracks {
        let Some(id) = track.yt_id.as_deref().filter(|id| !id.is_empty()) else {
            skipped += 1;
            continue;
        };
        let cover = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
        songs.push(BotSong {
            song_id: id.to_string(),
            song_name: track.title.clone(),
            song_artist: track.artist.clone(),
            song_duration: Some(track.duration.as_secs() as f64),
            song_album: (!track.album.is_empty()).then(|| track.album.clone()),
            song_cover: Some(cover),
        });
        ids.push(id.to_string());
    }
    if songs.is_empty() {
        return Err(if skipped > 0 {
            "None of the songs have a YouTube id, so the bot can't play them".into()
        } else {
            "The playlist is empty".into()
        });
    }
    let queue = BotQueue {
        songs_queue: songs,
        id_queue: ids,
        current_song: 0,
        songs_played: 0,
        playlist_name: Some(name.to_string()),
    };
    let json = serde_json::to_string_pretty(&queue).map_err(|e| e.to_string())?;
    let dest = queue_file(dir);
    let tmp = dest.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Couldn't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dest).map_err(|e| format!("Couldn't write {}: {e}", dest.display()))?;
    Ok(ExportReport { written: queue.songs_queue.len(), skipped })
}

/// Reads the bot's saved queue as playlist rows (`youtube_id,title,artist`)
/// and the playlist's name (the bot's queue has none of its own, so it is
/// "Discord bot queue" unless the file carries a `playlist_name`).
pub fn read_queue(dir: &Path) -> Result<(String, Vec<Row>), String> {
    if !dir.is_dir() {
        return Err(missing_dir(dir));
    }
    let path = queue_file(dir);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
    let queue: BotQueue =
        serde_json::from_str(&text).map_err(|e| format!("{} isn't a bot queue file: {e}", path.display()))?;
    let n = queue.songs_queue.len().max(queue.id_queue.len());
    let mut rows = Vec::new();
    for i in 0..n {
        let song = queue.songs_queue.get(i);
        let id = song
            .map(|s| s.song_id.clone())
            .filter(|id| !id.is_empty())
            .or_else(|| queue.id_queue.get(i).cloned())
            .unwrap_or_default();
        let title = song.map(|s| s.song_name.clone()).unwrap_or_default();
        let artist = song.map(|s| s.song_artist.clone()).unwrap_or_default();
        let title = if title.is_empty() && artist.is_empty() {
            if id.is_empty() { continue } else { id.clone() }
        } else {
            title
        };
        rows.push(Row { id, title, artist, ..Row::default() });
    }
    let name = queue
        .playlist_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Discord bot queue".to_string());
    Ok((name, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: Option<&str>, title: &str, artist: &str) -> Track {
        Track {
            id: 0,
            path: PathBuf::from(format!("/music/{title}.mp3")),
            title: title.into(),
            artist: artist.into(),
            album: "Album".into(),
            track_number: None,
            disc_number: None,
            duration: std::time::Duration::from_secs(201),
            genre: String::new(),
            year: None,
            play_count: 0,
            liked: false,
            date_played: None,
            yt_id: id.map(str::to_string),
        }
    }

    #[test]
    fn export_writes_the_bots_queue_format() {
        let dir = std::env::temp_dir().join(format!("lavanda-bot-exchange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = track(Some("abcdefghijk"), "One", "Artist A");
        let b = track(None, "Local File", "Artist B");
        let c = track(Some("bcdefghijkl"), "Two", "Artist C");
        let report = export_playlist(&dir, "My Mix", &[&a, &b, &c]).unwrap();
        assert_eq!(report, ExportReport { written: 2, skipped: 1 });

        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(queue_file(&dir)).unwrap()).unwrap();
        assert_eq!(json["id_queue"], serde_json::json!(["abcdefghijk", "bcdefghijkl"]));
        assert_eq!(json["current_song"], 0);
        assert_eq!(json["songs_played"], 0);
        assert_eq!(json["songs_queue"][0]["song_id"], "abcdefghijk");
        assert_eq!(json["songs_queue"][0]["song_name"], "One");
        assert_eq!(json["songs_queue"][0]["song_artist"], "Artist A");
        assert_eq!(json["songs_queue"][0]["song_duration"], 201.0);
        assert_eq!(json["songs_queue"][0]["song_album"], "Album");
        assert_eq!(json["songs_queue"][0]["song_cover"], "https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg");

        let (name, rows) = read_queue(&dir).unwrap();
        assert_eq!(name, "My Mix");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], Row { id: "abcdefghijk".into(), title: "One".into(), artist: "Artist A".into(), ..Row::default() });
        assert_eq!(rows[1].id, "bcdefghijkl");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_and_missing_folders_are_reported() {
        let missing = std::env::temp_dir().join(format!("lavanda-no-bot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&missing);
        assert!(read_queue(&missing).unwrap_err().contains("Discord bot data folder not found"));
        assert!(export_playlist(&missing, "x", &[]).unwrap_err().contains("Discord bot data folder not found"));
    }

    #[test]
    fn reads_a_queue_written_by_the_bot() {
        // Shape the bot writes (extra fields like requester and cover are
        // ignored; id_queue alone still makes rows when songs are missing).
        let dir = std::env::temp_dir().join(format!("lavanda-bot-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bot_json = r#"{
            "songs_queue": [
                {"song_id":"abcdefghijk","song_name":"One","song_artist":"Artist A","song_duration":201,"song_album":null,"song_cover":"https://example/cover.jpg","requester_id":123}
            ],
            "id_queue": ["abcdefghijk", "bcdefghijkl"],
            "current_song": 1,
            "songs_played": 3
        }"#;
        std::fs::write(queue_file(&dir), bot_json).unwrap();
        let (name, rows) = read_queue(&dir).unwrap();
        assert_eq!(name, "Discord bot queue");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "One");
        assert_eq!(rows[1], Row { id: "bcdefghijkl".into(), title: "bcdefghijkl".into(), ..Row::default() });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

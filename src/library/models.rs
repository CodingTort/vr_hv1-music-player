use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::catalog::Question;

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration: Duration,
    pub genre: String,
    pub year: Option<u32>,
    pub play_count: u32,
    pub liked: bool,
    pub date_played: Option<String>,
    /// YouTube video id, when the file came from YouTube (yt-dlp tags it
    /// with the video's URL). Used to export playlists.
    pub yt_id: Option<String>,
}

impl Track {
    pub fn duration_str(&self) -> String {
        let secs = self.duration.as_secs();
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}:{s:02}")
    }
}

/// A song of the library, with its names as they are shown.
#[derive(Debug, Clone)]
pub struct Song {
    /// As in the file.
    pub track: Track,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    /// Link to the album's cover, if there is one.
    pub album_art: String,
    /// What the music catalogue is still to be asked about it.
    pub ask: Option<Question>,
}

impl Song {
    /// `clean`: songs from YouTube without channel names and "Official MV".
    pub fn new(track: Track, clean: bool) -> Song {
        let as_tagged = (track.title.clone(), track.artist.clone());
        let tidy = if track.yt_id.is_some() { crate::lyrics::display_names(&track.title, &track.artist) } else { as_tagged.clone() };
        let names = crate::catalog::names(&track, &tidy.0, &tidy.1);
        let (title, artist) = if clean { tidy } else { as_tagged };
        Song { title, artist, album: names.album, genre: names.genre, album_art: names.art, ask: names.ask, track }
    }

    pub fn path(&self) -> &Path {
        &self.track.path
    }
}

impl std::ops::Deref for Song {
    type Target = Track;

    fn deref(&self) -> &Track {
        &self.track
    }
}

/// "MYTH & ROID" and "Myth & Roid" are one artist; likewise albums and genres.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

use std::path::{Path, PathBuf};
use std::time::Duration;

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
    pub track: Track,
    pub title: String,
    pub artist: String,
}

impl Song {
    /// `clean`: songs from YouTube without channel names and "Official MV".
    pub fn new(track: Track, clean: bool) -> Song {
        let (title, artist) = if clean && track.yt_id.is_some() {
            crate::lyrics::display_names(&track.title, &track.artist)
        } else {
            (track.title.clone(), track.artist.clone())
        };
        Song { title, artist, track }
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

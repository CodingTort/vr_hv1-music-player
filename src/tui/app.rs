//! State and behaviour of the terminal client. Drawing lives in `view.rs`,
//! key and mouse handling in `input.rs`, the phone player in `phone.rs`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mpris_server::{LoopStatus, PlaybackStatus};
use ratatui::layout::Rect;
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedSender;

use crate::audio::{AudioCommand, AudioEvent, AudioPlayer, MprisCommand, MprisUpdate, PlaybackState};
use crate::catalog::{self, Kind};
use crate::library::models::{same_name, Song, Track};
use crate::lyrics::{Book, LyricLine, Query, Want};
use crate::youtube::YtResult;

// ── Background work ──────────────────────────────────────────────────────────

/// Results of work done off the UI thread.
pub enum Job {
    Lyrics(crate::lyrics::Done),
    YtResults(u64, Result<Vec<YtResult>, String>),
    YtResolved(u64, Result<crate::youtube::Resolved, String>),
    YtChecked(Option<String>),
    YtPreview(String, Option<image::RgbaImage>),
    YtDownloaded(String, Result<Option<PathBuf>, String>),
    ImportDownloaded(Result<Option<PathBuf>, String>),
    Scanned(Vec<Song>, Rescan),
    /// The music catalogue was asked about some songs.
    LookedUp(Result<(), String>),
    Cover(PathBuf, Option<image::RgbaImage>),
    /// Where a video (by its id) can be streamed from.
    Video(String, Result<Arc<crate::video::Info>, String>),
    PhoneAddresses(Vec<String>),
}

/// Why the library was scanned again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rescan {
    Manual,
    AfterDownload,
    AfterImport,
    AfterDelete,
}

// ── Navigation ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Nav,
    List,
    Lyrics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Artist,
    Album,
    Genre,
}

impl Group {
    pub fn plural(self) -> &'static str {
        match self {
            Group::Artist => "Artists",
            Group::Album => "Albums",
            Group::Genre => "Genres",
        }
    }
}

/// An entry of the left-hand library list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    Songs,
    Groups(Group),
    Liked,
    Recent,
    MostPlayed,
    Playlist(String),
}

impl Nav {
    pub fn label(&self) -> String {
        match self {
            Nav::Songs => "Songs".into(),
            Nav::Groups(g) => g.plural().into(),
            Nav::Liked => "Liked Songs".into(),
            Nav::Recent => "Recently Played".into(),
            Nav::MostPlayed => "Most Played".into(),
            Nav::Playlist(name) => name.clone(),
        }
    }
}

/// What the middle list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Nav(Nav),
    /// The songs of one artist, album or genre.
    Group(Group, String),
}

pub enum Items {
    Tracks(Vec<usize>),
    Groups(Group, Vec<(String, usize)>),
}

impl Items {
    pub fn len(&self) -> usize {
        match self {
            Items::Tracks(t) => t.len(),
            Items::Groups(_, g) => g.len(),
        }
    }
}

/// The playing song's video.
pub enum Video {
    Loading,
    Ready(Arc<crate::video::Info>),
    /// Why there is none.
    Missing(String),
}

// ── Dialogs ──────────────────────────────────────────────────────────────────

/// A one-line text field.
#[derive(Default, Clone)]
pub struct Input {
    pub text: String,
    /// Cursor position in chars.
    pub cursor: usize,
}

impl Input {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.chars().count();
        Input { text, cursor }
    }
    fn byte(&self, char_idx: usize) -> usize {
        self.text.char_indices().nth(char_idx).map_or(self.text.len(), |(b, _)| b)
    }
    pub fn insert(&mut self, c: char) {
        let at = self.byte(self.cursor);
        self.text.insert(at, c);
        self.cursor += 1;
    }
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let at = self.byte(self.cursor);
            self.text.remove(at);
        }
    }
    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let at = self.byte(self.cursor);
            self.text.remove(at);
        }
    }
    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }
    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }
    pub fn home(&mut self) {
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.cursor = self.text.chars().count();
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }
    /// Deletes the word before the cursor (Ctrl+W).
    pub fn delete_word(&mut self) {
        while self.cursor > 0 && self.text.chars().nth(self.cursor - 1) == Some(' ') {
            self.backspace();
        }
        while self.cursor > 0 && self.text.chars().nth(self.cursor - 1) != Some(' ') {
            self.backspace();
        }
    }
}

/// What a text prompt is for (all of them are about playlists).
#[derive(Clone)]
pub enum PlaylistPrompt {
    New { then_add: Option<PathBuf> },
    Rename(String),
    Export(String),
    Import,
    /// Set the YoutubeMusicDiscordBot data folder.
    BotDir,
}

pub struct Prompt {
    pub title: String,
    pub hint: String,
    pub input: Input,
    pub purpose: PlaylistPrompt,
}

pub struct YtDialog {
    pub input: Input,
    pub results: Vec<YtResult>,
    pub cursor: usize,
    /// The search box has the keyboard (else the result list).
    pub typing: bool,
    pub searching: bool,
    pub search_id: u64,
    pub message: Option<String>,
    pub downloading: HashSet<String>,
    pub saved: HashSet<String>,
    /// Set when the results are a pasted playlist or album: its name.
    pub list_title: Option<String>,
    /// Large cover of the selected result (16:9).
    pub preview: Option<(String, image::RgbaImage)>,
}

pub const TAG_FIELDS: [&str; 7] = ["Title", "Artist", "Album", "Genre", "Year", "Track", "Disc"];

pub struct TagEditor {
    pub path: PathBuf,
    /// The album and genre it opened with, which may not be the file's own.
    shown: [String; 2],
    pub fields: Vec<Input>,
    pub cursor: usize,
    pub error: Option<String>,
}

pub struct Settings {
    pub cursor: usize,
}

pub enum Modal {
    Help,
    Prompt(Prompt),
    AddToPlaylist { path: PathBuf, cursor: usize },
    ConfirmDelete(String),
    /// Songs (path, title) waiting for the delete confirmation.
    ConfirmDeleteSongs(Vec<(PathBuf, String)>),
    /// An album or genre waiting for it.
    ConfirmDeleteGroup(Group, String),
    YouTube(YtDialog),
    Tags(TagEditor),
    Settings(Settings),
    Phone,
}

// ── Status line ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Status {
    pub text: String,
    pub error: bool,
    until: Option<Instant>,
}

// ── Output ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Laptop,
    Phone,
}

/// Screen areas from the last frame, for mouse clicks.
#[derive(Default, Clone)]
pub struct Areas {
    pub nav: Rect,
    pub list: Rect,
    /// First row of list items (below the header row).
    pub list_rows: Rect,
    pub list_offset: usize,
    pub nav_offset: usize,
    /// Screen row of each library entry.
    pub nav_rows: Vec<(u16, usize)>,
    /// The pane tabs shown on narrow screens.
    pub tabs: Vec<(Rect, Pane)>,
    pub lyrics: Rect,
    /// Line index of each screen row in the lyrics pane.
    pub lyric_rows: Vec<(u16, usize)>,
    pub progress: Rect,
    /// The video's picture, while it is shown.
    pub video: Option<Rect>,
    pub modal_rows: Rect,
    pub modal_offset: usize,
}

struct ImportJob {
    name: String,
    rows: Vec<crate::playlist_io::Row>,
    pending: VecDeque<String>,
    total: usize,
    done: usize,
    failed: usize,
}

// ── App ──────────────────────────────────────────────────────────────────────

/// What the phone page was last told: (song, next, skip, playing).
type PhoneKey = (Option<i64>, Option<i64>, Option<i64>, bool);

pub struct App {
    pub rt: Handle,
    jobs: UnboundedSender<Job>,

    // Library
    pub tracks: Vec<Song>,
    /// The music catalogue is being asked for albums and genres.
    pub looking_up: bool,
    pub nav: Vec<Nav>,
    pub nav_cursor: usize,
    pub source: Source,
    pub items: Items,
    pub cursor: usize,
    pub query: Input,
    pub searching: bool,
    pub pane: Pane,
    /// Shown one pane at a time (narrow terminal, e.g. a phone).
    pub narrow: bool,
    /// Big cover and lyrics instead of the library (`t`).
    pub now_view: bool,

    // Playback
    pub player: AudioPlayer,
    pub state: PlaybackState,
    pub current: Option<usize>,
    queue: Vec<usize>,
    queue_pos: usize,
    /// Chosen when a song starts, so the phone can load it in advance.
    shuffle_next: Option<usize>,
    pub shuffle: bool,
    pub repeat: bool,
    pub position: Duration,
    pub duration: Duration,
    pub volume: f32,
    pub spectrum: Vec<f32>,
    pub show_spectrum: bool,
    pub spectrum_mirrored: bool,

    // Lyrics
    pub show_lyrics: bool,
    pub book: Book,
    pub lyrics_offset: f32,
    /// Selected lyric line while the lyrics pane has the keyboard.
    pub lyric_cursor: Option<usize>,
    /// When the listener last moved through the lyrics; after
    /// `LYRIC_PAUSE` without that, they follow the song again.
    pub lyric_touched: Option<Instant>,
    /// Bumped whenever the shown lyrics may have changed (for the phone).
    lyrics_rev: u64,

    // Cover art (square, 64 px) of the playing song
    pub cover: Option<(PathBuf, image::RgbaImage)>,

    // Music video, in place of the cover in the now playing view
    pub video_on: bool,
    pub video: Video,
    pub screen: crate::video::Screen,
    /// The colours on screen, so that only real changes are sent out.
    pub video_drawn: Vec<[u8; 3]>,
    /// Links can expire: a failed video is looked up again once.
    video_retried: bool,

    // Dialogs
    pub modal: Option<Modal>,
    import_job: Option<ImportJob>,
    yt_search_seq: u64,

    // Phone
    pub output: Output,
    pub phone: Option<crate::phone::Server>,
    /// Where the phone can reach the player (no key in them).
    pub phone_addresses: Vec<String>,
    /// The pairing code shown in the phone dialog.
    pub phone_code: Option<String>,
    /// Last state sent to the page; `None` = send it again.
    phone_published: Option<PhoneKey>,
    phone_lyrics_published: (Option<i64>, u64, i64),
    pub phone_seen: Option<Instant>,

    // Look
    pub theme_mode: String,
    pub theme_preset: String,
    pub lyrics_online: bool,
    pub look_up: bool,
    /// YoutubeMusicDiscordBot's data folder (playlist_cache.json lives here).
    pub bot_data_dir: String,
    theme_name: String,
    theme_checked: Instant,

    // MPRIS
    mpris_tx: UnboundedSender<MprisUpdate>,

    pub status: Status,
    pub areas: Areas,
    pub last_click: Option<(Instant, u16, u16)>,
    pub should_quit: bool,
}

impl App {
    pub fn new(rt: Handle, jobs: UnboundedSender<Job>, player: AudioPlayer, mpris_tx: UnboundedSender<MprisUpdate>) -> Self {
        let cfg = crate::config::get();
        let saved = crate::state::load();
        let tracks = songs_in(&cfg.music_path());
        let screen = crate::video::Screen::new(player.clock.clone());
        let mut app = App {
            rt,
            jobs,
            tracks,
            looking_up: false,
            nav: Vec::new(),
            nav_cursor: 0,
            source: Source::Nav(Nav::Songs),
            items: Items::Tracks(Vec::new()),
            cursor: 0,
            query: Input::default(),
            searching: false,
            pane: Pane::List,
            narrow: false,
            now_view: false,
            player,
            state: PlaybackState::Stopped,
            current: None,
            queue: Vec::new(),
            queue_pos: 0,
            shuffle_next: None,
            shuffle: cfg.shuffle,
            repeat: cfg.repeat,
            position: Duration::ZERO,
            duration: Duration::ZERO,
            volume: saved.volume.unwrap_or(cfg.volume).clamp(0.0, 1.0),
            spectrum: vec![0.0; crate::audio::spectrum::NUM_BARS],
            show_spectrum: true,
            spectrum_mirrored: cfg.spectrum_style != "bottom",
            show_lyrics: saved.show_lyrics.unwrap_or(true),
            book: Book::default(),
            lyrics_offset: 0.0,
            lyric_cursor: None,
            lyric_touched: None,
            lyrics_rev: 0,
            cover: None,
            video_on: false,
            video: Video::Loading,
            screen,
            video_drawn: Vec::new(),
            video_retried: false,
            modal: None,
            import_job: None,
            yt_search_seq: 0,
            output: Output::Laptop,
            phone: None,
            phone_addresses: Vec::new(),
            phone_code: None,
            phone_published: None,
            phone_lyrics_published: (None, u64::MAX, 0),
            phone_seen: None,
            theme_mode: cfg.theme_mode.clone(),
            theme_preset: cfg.theme_preset.clone(),
            lyrics_online: cfg.lyrics_online,
            look_up: cfg.look_up,
            bot_data_dir: cfg.bot_data_dir.clone(),
            theme_name: crate::theme::read_current_theme_name(),
            theme_checked: Instant::now(),
            mpris_tx,
            status: Status::default(),
            areas: Areas::default(),
            last_click: None,
            should_quit: false,
        };
        app.player.send(AudioCommand::SetVolume(app.volume));
        app.rebuild_nav();
        app.refresh_items();
        app.publish_initial_mpris();
        app.look_up_albums();
        app
    }

    // ── Status ───────────────────────────────────────────────────────────────

    pub fn info(&mut self, text: impl Into<String>) {
        self.status = Status { text: text.into(), error: false, until: Some(Instant::now() + Duration::from_secs(4)) };
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.status = Status { text: text.into(), error: true, until: Some(Instant::now() + Duration::from_secs(8)) };
    }

    /// Once per frame: expire the status line, let the lyrics follow the
    /// song again after a pause in browsing them, follow the Omarchy theme.
    pub fn tick(&mut self) {
        if self.status.until.is_some_and(|t| Instant::now() >= t) {
            self.status = Status::default();
        }
        if self.lyric_cursor.is_some() && self.lyric_touched.is_none_or(|t| t.elapsed() >= LYRIC_PAUSE) {
            self.lyric_cursor = None;
        }
        if self.theme_checked.elapsed() >= Duration::from_secs(3) {
            self.theme_checked = Instant::now();
            if self.theme_mode != "manual" {
                let name = crate::theme::read_current_theme_name();
                if name != self.theme_name {
                    self.theme_name = name;
                    crate::theme::reload_with_mode(&self.theme_mode, &self.theme_preset);
                }
            }
        }
    }

    // ── Library ──────────────────────────────────────────────────────────────

    pub fn rebuild_nav(&mut self) {
        let selected = self.nav.get(self.nav_cursor).cloned();
        let playlists = crate::persist::playlist_names();
        self.nav = vec![
            Nav::Songs,
            Nav::Groups(Group::Artist),
            Nav::Groups(Group::Album),
            Nav::Groups(Group::Genre),
            Nav::Liked,
            Nav::Recent,
            Nav::MostPlayed,
        ];
        self.nav.extend(playlists.into_iter().map(Nav::Playlist));
        self.nav_cursor = selected.and_then(|s| self.nav.iter().position(|n| *n == s)).unwrap_or(0);
    }

    /// The playlists, in the order the library list shows them.
    pub fn playlists(&self) -> Vec<String> {
        self.nav.iter().filter_map(|n| if let Nav::Playlist(p) = n { Some(p.clone()) } else { None }).collect()
    }

    pub fn first_playlist_nav(&self) -> usize {
        self.nav.iter().position(|n| matches!(n, Nav::Playlist(_))).unwrap_or(self.nav.len())
    }

    /// Shows what the library list's selection points at.
    pub fn select_nav(&mut self, idx: usize) {
        if let Some(nav) = self.nav.get(idx).cloned() {
            self.nav_cursor = idx;
            self.source = Source::Nav(nav);
            self.query.clear();
            self.searching = false;
            self.cursor = 0;
            self.refresh_items();
        }
    }

    fn group_key(t: &Song, g: Group) -> &str {
        match g {
            Group::Artist => &t.artist,
            Group::Album => &t.album,
            Group::Genre => &t.genre,
        }
    }

    /// The songs of an artist, album or genre.
    pub fn songs_of(&self, g: Group, name: &str) -> Vec<&Song> {
        self.tracks.iter().filter(|t| same_name(Self::group_key(t, g), name)).collect()
    }

    fn library_order(&self, mut idx: Vec<usize>) -> Vec<usize> {
        idx.sort_by(|&a, &b| {
            let (x, y) = (&self.tracks[a], &self.tracks[b]);
            x.artist
                .to_lowercase()
                .cmp(&y.artist.to_lowercase())
                .then(x.album.to_lowercase().cmp(&y.album.to_lowercase()))
                .then(x.disc_number.cmp(&y.disc_number))
                .then(x.track_number.cmp(&y.track_number))
                .then(x.title.to_lowercase().cmp(&y.title.to_lowercase()))
        });
        idx
    }

    fn by_paths(&self, paths: &[PathBuf]) -> Vec<usize> {
        let index: HashMap<&Path, usize> = self.tracks.iter().enumerate().map(|(i, t)| (t.path.as_path(), i)).collect();
        paths.iter().filter_map(|p| index.get(p.as_path()).copied()).collect()
    }

    /// Recomputes the middle list from `source` and the search text.
    pub fn refresh_items(&mut self) {
        let q = self.query.text.to_lowercase();
        let matches = |t: &Song| {
            q.is_empty()
                || t.title.to_lowercase().contains(&q)
                || t.artist.to_lowercase().contains(&q)
                || t.album.to_lowercase().contains(&q)
                || t.genre.to_lowercase().contains(&q)
        };
        let all: Vec<usize> = (0..self.tracks.len()).collect();
        self.items = match &self.source {
            Source::Nav(Nav::Songs) => Items::Tracks(self.library_order(all.into_iter().filter(|&i| matches(&self.tracks[i])).collect())),
            Source::Nav(Nav::Groups(g)) => {
                let g = *g;
                // "MYTH & ROID" and "Myth & Roid" are one artist.
                let mut found: HashMap<String, (String, usize)> = HashMap::new();
                for name in self.tracks.iter().map(|t| Self::group_key(t, g)) {
                    found.entry(name.to_lowercase()).or_insert_with(|| (name.to_string(), 0)).1 += 1;
                }
                let mut groups: Vec<(String, usize)> = found.into_iter().filter(|(key, _)| q.is_empty() || key.contains(&q)).map(|(_, group)| group).collect();
                groups.sort_by_key(|(name, _)| name.to_lowercase());
                Items::Groups(g, groups)
            }
            Source::Group(g, name) => {
                let (g, name) = (*g, name.to_lowercase());
                Items::Tracks(self.library_order(
                    all.into_iter().filter(|&i| Self::group_key(&self.tracks[i], g).to_lowercase() == name && matches(&self.tracks[i])).collect(),
                ))
            }
            Source::Nav(Nav::Liked) => {
                let liked = crate::persist::get(|db| db.favorites.clone());
                Items::Tracks(self.library_order(
                    all.into_iter().filter(|&i| liked.contains(&self.tracks[i].path) && matches(&self.tracks[i])).collect(),
                ))
            }
            Source::Nav(Nav::Recent) => {
                let paths: Vec<PathBuf> = crate::persist::get(|db| db.recently_played.iter().map(|(p, _)| p.clone()).collect());
                Items::Tracks(self.by_paths(&paths).into_iter().filter(|&i| matches(&self.tracks[i])).collect())
            }
            Source::Nav(Nav::MostPlayed) => {
                let counts = crate::persist::get(|db| db.play_counts.clone());
                let mut idx: Vec<usize> = all
                    .into_iter()
                    .filter(|&i| counts.get(&self.tracks[i].path).copied().unwrap_or(0) > 0 && matches(&self.tracks[i]))
                    .collect();
                idx.sort_by_key(|&i| std::cmp::Reverse(counts.get(&self.tracks[i].path).copied().unwrap_or(0)));
                idx.truncate(100);
                Items::Tracks(idx)
            }
            Source::Nav(Nav::Playlist(name)) => {
                let paths = crate::persist::get(|db| db.playlists.get(name).cloned().unwrap_or_default());
                Items::Tracks(self.by_paths(&paths).into_iter().filter(|&i| matches(&self.tracks[i])).collect())
            }
        };
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
    }

    pub fn list_title(&self) -> String {
        match &self.source {
            Source::Nav(n) => n.label(),
            Source::Group(g, name) => format!("{} › {}", g.plural(), if name.is_empty() { "(none)" } else { name }),
        }
    }

    pub fn selected_track(&self) -> Option<usize> {
        match &self.items {
            Items::Tracks(t) => t.get(self.cursor).copied(),
            Items::Groups(..) => None,
        }
    }

    pub fn current_playlist(&self) -> Option<String> {
        match &self.source {
            Source::Nav(Nav::Playlist(p)) => Some(p.clone()),
            _ => None,
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        let n = self.items.len();
        if n > 0 {
            self.cursor = (self.cursor as isize + delta).clamp(0, n as isize - 1) as usize;
        }
    }

    /// Enter on the list: play a song, or open a group.
    pub fn activate(&mut self) {
        match &self.items {
            Items::Tracks(list) => {
                if !list.is_empty() {
                    let (queue, pos) = (list.clone(), self.cursor);
                    self.play_from(queue, pos);
                }
            }
            Items::Groups(g, groups) => {
                if let Some((name, _)) = groups.get(self.cursor) {
                    self.source = Source::Group(*g, name.clone());
                    self.query.clear();
                    self.cursor = 0;
                    self.refresh_items();
                }
            }
        }
    }

    /// Back out of a group (or clear the search).
    pub fn back(&mut self) -> bool {
        if let Source::Group(g, name) = self.source.clone() {
            self.source = Source::Nav(Nav::Groups(g));
            self.query.clear();
            self.refresh_items();
            if let Items::Groups(_, groups) = &self.items {
                self.cursor = groups.iter().position(|(n, _)| *n == name).unwrap_or(0);
            }
            return true;
        }
        if !self.query.text.is_empty() {
            self.query.clear();
            self.refresh_items();
            return true;
        }
        false
    }

    pub fn rescan(&mut self, why: Rescan) {
        if why == Rescan::Manual {
            self.info("Scanning the library…");
        }
        let dir = crate::config::get().music_path();
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let tracks = tokio::task::spawn_blocking(move || songs_in(&dir)).await.unwrap_or_default();
            let _ = jobs.send(Job::Scanned(tracks, why));
        });
    }

    fn on_scanned(&mut self, tracks: Vec<Song>, why: Rescan) {
        // Keep the playing song, the queue and the selection by path.
        let path_of = |i: usize, t: &[Song]| t.get(i).map(|t| t.path.clone());
        let current = self.current.and_then(|i| path_of(i, &self.tracks));
        let queue: Vec<PathBuf> = self.queue.iter().filter_map(|&i| path_of(i, &self.tracks)).collect();
        let next = self.shuffle_next.and_then(|i| path_of(i, &self.tracks));
        self.tracks = tracks;
        let find = |p: &PathBuf, t: &[Song]| t.iter().position(|x| &x.path == p);
        self.current = current.and_then(|p| find(&p, &self.tracks));
        self.queue = queue.iter().filter_map(|p| find(p, &self.tracks)).collect();
        if let Some(c) = self.current {
            self.queue_pos = self.queue.iter().position(|&i| i == c).unwrap_or(0);
        }
        self.shuffle_next = next.and_then(|p| find(&p, &self.tracks));
        self.refresh_items();
        if let Some(phone) = &self.phone {
            phone.set_library(&self.tracks);
        }
        match why {
            Rescan::Manual => {
                let n = self.tracks.len();
                self.info(format!("Library rescanned: {n} songs"));
            }
            Rescan::AfterDownload | Rescan::AfterDelete => {}
            Rescan::AfterImport => self.finish_import(),
        }
        self.look_up_albums();
    }

    /// Has the music catalogue asked about songs with no known album or
    /// genre, a few at a time so that they show up soon.
    fn look_up_albums(&mut self) {
        let some: Vec<_> = self.tracks.iter().filter_map(|t| t.ask.clone()).take(8).collect();
        if self.looking_up || some.is_empty() {
            return;
        }
        self.looking_up = true;
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let _ = jobs.send(Job::LookedUp(catalog::look_up(some).await));
        });
    }

    /// The songs' albums and genres again, after something changed about
    /// them. What is selected stays selected, and an open album open.
    fn rename_songs(&mut self) {
        let clean = crate::config::get().clean_titles;
        let song = self.selected_track();
        let group = match &self.items {
            Items::Groups(_, all) => all.get(self.cursor).map(|(name, _)| name.clone()),
            Items::Tracks(_) => None,
        };
        for t in &mut self.tracks {
            *t = Song::new(t.track.clone(), clean);
        }
        if let Source::Group(g, name) = &self.source {
            if self.songs_of(*g, name).is_empty() {
                let now = song.map(|i| Self::group_key(&self.tracks[i], *g)).filter(|now| !now.is_empty() && !name.is_empty());
                self.source = now.map_or(Source::Nav(Nav::Groups(*g)), |now| Source::Group(*g, now.into()));
            }
        }
        if matches!(&self.modal, Some(Modal::ConfirmDeleteGroup(g, name)) if self.songs_of(*g, name).is_empty()) {
            self.modal = None;
        }
        self.refresh_items();
        let at = match &self.items {
            Items::Tracks(all) => all.iter().position(|i| Some(*i) == song),
            Items::Groups(_, all) => all.iter().position(|(name, _)| Some(name) == group.as_ref()),
        };
        self.cursor = at.unwrap_or(self.cursor);
        if let Some(phone) = &self.phone {
            phone.set_library(&self.tracks);
        }
    }

    // ── Playback ─────────────────────────────────────────────────────────────

    fn play_from(&mut self, queue: Vec<usize>, pos: usize) {
        self.queue = queue;
        self.queue_pos = pos.min(self.queue.len().saturating_sub(1));
        if let Some(&idx) = self.queue.get(self.queue_pos) {
            self.start(idx);
        }
    }

    /// Starts a song from its beginning, on the current output.
    fn start(&mut self, idx: usize) {
        let Some(path) = self.tracks.get(idx).map(|t| t.path.clone()) else { return };
        self.start_bookkeeping(idx);
        match self.output {
            Output::Laptop => self.player.send(AudioCommand::Play(path)),
            Output::Phone => {
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Load { at: 0.0, play: true });
                }
            }
        }
    }

    fn pick_shuffle_next(&self) -> Option<usize> {
        if !self.shuffle || self.queue.len() < 2 {
            return None;
        }
        use rand::Rng;
        let mut rng = rand::thread_rng();
        loop {
            let i = self.queue[rng.gen_range(0..self.queue.len())];
            if Some(i) != self.current {
                return Some(i);
            }
        }
    }

    /// The song that follows the current one at its end, if any.
    pub fn up_next(&self) -> Option<usize> {
        let cur = self.current?;
        if self.repeat {
            return Some(cur);
        }
        if self.shuffle {
            return self.shuffle_next;
        }
        self.queue.get(self.queue_pos + 1).copied()
    }

    /// Where Next goes: like `up_next`, but ignoring repeat and wrapping
    /// around at the end of the list.
    pub fn skip_target(&self) -> Option<usize> {
        if self.shuffle {
            self.shuffle_next
        } else if self.queue.is_empty() {
            None
        } else {
            Some(self.queue[(self.queue_pos + 1) % self.queue.len()])
        }
    }

    pub fn next(&mut self) {
        match self.skip_target() {
            Some(i) => self.start(i),
            None => self.play_selected_or_resume(),
        }
    }

    pub fn previous(&mut self) {
        if self.position > Duration::from_secs(3) || self.queue.is_empty() {
            self.seek_to(Duration::ZERO);
            return;
        }
        let pos = (self.queue_pos + self.queue.len() - 1) % self.queue.len();
        let idx = self.queue[pos];
        self.start(idx);
    }

    fn on_track_ended(&mut self) {
        match self.up_next() {
            Some(i) => self.start(i),
            None => self.stop(),
        }
    }

    pub fn stop(&mut self) {
        self.player.send(AudioCommand::Stop);
        if let Some(phone) = &self.phone {
            phone.command(crate::phone::Cmd::Pause);
        }
        self.state = PlaybackState::Stopped;
        self.position = Duration::ZERO;
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Stopped));
    }

    fn play_selected_or_resume(&mut self) {
        if let Some(i) = self.selected_track() {
            let queue = match &self.items {
                Items::Tracks(t) => t.clone(),
                _ => vec![i],
            };
            self.play_from(queue, self.cursor);
        }
    }

    pub fn toggle_play(&mut self) {
        match self.state {
            PlaybackState::Playing => self.pause(),
            PlaybackState::Paused => self.resume(),
            PlaybackState::Stopped => match self.current {
                Some(i) => self.start(i),
                None => self.play_selected_or_resume(),
            },
        }
    }

    pub fn pause(&mut self) {
        if self.state != PlaybackState::Playing {
            return;
        }
        match self.output {
            Output::Laptop => self.player.send(AudioCommand::Pause),
            Output::Phone => {
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Pause);
                }
            }
        }
        self.state = PlaybackState::Paused;
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Paused));
    }

    pub fn resume(&mut self) {
        if self.state != PlaybackState::Paused {
            return;
        }
        match self.output {
            Output::Laptop => self.player.send(AudioCommand::Resume),
            Output::Phone => {
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Play);
                }
            }
        }
        self.state = PlaybackState::Playing;
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Playing));
    }

    pub fn seek_to(&mut self, at: Duration) {
        if self.current.is_none() {
            return;
        }
        let at = if self.duration > Duration::ZERO { at.min(self.duration) } else { at };
        match self.output {
            Output::Laptop => self.player.send(AudioCommand::Seek(at)),
            Output::Phone => {
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Seek(at.as_secs_f64()));
                }
            }
        }
        self.position = at;
    }

    pub fn seek_by(&mut self, secs: f64) {
        let target = (self.position.as_secs_f64() + secs).max(0.0);
        self.seek_to(Duration::from_secs_f64(target));
    }

    pub fn volume_by(&mut self, delta: f32) {
        if self.output == Output::Phone {
            self.info("Playing on the phone: use its volume buttons");
            return;
        }
        self.volume = ((self.volume + delta) * 100.0).round() / 100.0;
        self.volume = self.volume.clamp(0.0, 1.0);
        self.player.send(AudioCommand::SetVolume(self.volume));
        self.send_mpris(MprisUpdate::Volume(self.volume as f64));
        self.save_state();
        let v = (self.volume * 100.0).round();
        self.info(format!("Volume {v}%"));
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.shuffle_next = self.pick_shuffle_next();
        self.send_mpris(MprisUpdate::Shuffle(self.shuffle));
        self.info(if self.shuffle { "Shuffle on" } else { "Shuffle off" });
    }

    pub fn toggle_repeat(&mut self) {
        self.repeat = !self.repeat;
        let status = if self.repeat { LoopStatus::Track } else { LoopStatus::None };
        self.send_mpris(MprisUpdate::Loop(status));
        self.info(if self.repeat { "Repeat this song on" } else { "Repeat off" });
    }

    pub fn toggle_like(&mut self) {
        let Some(idx) = self.selected_track().or(self.current) else { return };
        let path = self.tracks[idx].path.clone();
        let liked = crate::persist::toggle_favorite(path);
        self.tracks[idx].track.liked = liked;
        let title = self.tracks[idx].title.clone();
        self.info(if liked { format!("Liked “{title}”") } else { format!("Unliked “{title}”") });
        if matches!(self.source, Source::Nav(Nav::Liked)) {
            self.refresh_items();
        }
    }

    pub fn is_liked(&self, idx: usize) -> bool {
        let path = &self.tracks[idx].path;
        crate::persist::get(|db| db.favorites.contains(path))
    }

    pub fn play_count(&self, idx: usize) -> u32 {
        let path = &self.tracks[idx].path;
        crate::persist::get(|db| db.play_counts.get(path).copied().unwrap_or(0))
    }

    pub fn on_audio(&mut self, ev: AudioEvent) {
        if self.output == Output::Phone {
            return; // the laptop's player is idle while the phone plays
        }
        match ev {
            AudioEvent::Playing => self.state = PlaybackState::Playing,
            AudioEvent::Paused => self.state = PlaybackState::Paused,
            AudioEvent::Stopped => {}
            AudioEvent::Progress { position, duration } => {
                self.position = position;
                if duration > Duration::ZERO {
                    self.duration = duration;
                }
            }
            AudioEvent::Error(e) => self.error(format!("Playback: {e}")),
            AudioEvent::TrackEnded => self.on_track_ended(),
        }
    }

    fn save_state(&self) {
        let mut s = crate::state::load();
        s.volume = Some(self.volume);
        s.show_lyrics = Some(self.show_lyrics);
        crate::state::save(&s);
    }

    // ── MPRIS and notifications ──────────────────────────────────────────────

    fn send_mpris(&self, update: MprisUpdate) {
        let _ = self.mpris_tx.send(update);
    }

    fn publish_initial_mpris(&self) {
        self.send_mpris(MprisUpdate::Volume(self.volume as f64));
        self.send_mpris(MprisUpdate::Shuffle(self.shuffle));
        self.send_mpris(MprisUpdate::Loop(if self.repeat { LoopStatus::Track } else { LoopStatus::None }));
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Stopped));
    }

    fn publish_track_mpris(&self, track: &Song, art_url: Option<String>) {
        self.send_mpris(MprisUpdate::Metadata {
            title: track.title.clone(),
            artist: display_artist(track),
            album: track.album.clone(),
            duration_us: track.duration.as_micros() as i64,
            art_url,
        });
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Playing));
    }

    pub fn on_mpris(&mut self, cmd: MprisCommand) {
        match cmd {
            MprisCommand::Play => {
                if self.state == PlaybackState::Paused {
                    self.resume();
                } else if self.state == PlaybackState::Stopped {
                    self.toggle_play();
                }
            }
            MprisCommand::Pause => self.pause(),
            MprisCommand::PlayPause => self.toggle_play(),
            MprisCommand::Next => self.next(),
            MprisCommand::Previous => self.previous(),
            MprisCommand::Stop => self.stop(),
        }
    }

    // ── Cover art ────────────────────────────────────────────────────────────

    fn load_cover(&mut self, path: &Path) {
        if self.cover.as_ref().is_some_and(|(p, _)| p == path) {
            return;
        }
        self.cover = None;
        let (path, jobs) = (path.to_path_buf(), self.jobs.clone());
        self.rt.spawn(async move {
            let p = path.clone();
            let art = tokio::task::spawn_blocking(move || {
                let bytes = crate::library::scanner::load_cover(&p)?;
                publish_cover_file(&bytes);
                let img = image::load_from_memory(&bytes).ok()?;
                Some(crate::cover::square_cover(&img, 96))
            })
            .await
            .ok()
            .flatten();
            let _ = jobs.send(Job::Cover(path, art));
        });
    }

    // ── Video ────────────────────────────────────────────────────────────────

    /// Switches between the cover and the video.
    pub fn toggle_video(&mut self) {
        self.video_on = !(self.video_on && self.now_view);
        self.now_view |= self.video_on;
        self.find_video();
    }

    /// Looks up the playing song's video, if videos are switched on.
    fn find_video(&mut self) {
        self.screen.blank();
        self.video_retried = false;
        if self.video_on {
            self.look_up_video();
        }
    }

    fn look_up_video(&mut self) {
        let Some(track) = self.current_track() else {
            self.video = Video::Missing("Play a song first".into());
            return;
        };
        let Some(id) = track.yt_id.clone() else {
            self.video = Video::Missing("This song didn't come from YouTube".into());
            return;
        };
        self.video = Video::Loading;
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let found = crate::video::info(&id).await;
            let _ = jobs.send(Job::Video(id, found));
        });
    }

    /// Width divided by height.
    pub fn video_aspect(&self) -> f32 {
        match &self.video {
            Video::Ready(info) => info.formats.first().map_or(16.0 / 9.0, |f| f.width as f32 / f.height as f32),
            _ => 16.0 / 9.0,
        }
    }

    /// After drawing: streams the video in the size it has on the screen, or
    /// stops it when it isn't shown. Returns how long the screen can stay as
    /// it is.
    pub fn after_draw(&mut self) -> Duration {
        let moving = self.state == PlaybackState::Playing;
        let bars = self.show_spectrum && self.spectrum.iter().any(|b| *b > 0.01);
        let calm = match () {
            _ if self.output == Output::Phone || bars => Duration::from_millis(33),
            _ if moving => Duration::from_millis(100),
            _ => Duration::from_millis(250),
        };
        let source = match (&self.video, self.areas.video) {
            (Video::Ready(info), Some(at)) if self.output == Output::Laptop => crate::video::pick(&info.formats, 0, at.height as f32 * 2.0).map(|f| crate::video::Source {
                format: f.scaled(at.width as u32, at.height as u32 * 2),
                pixels: crate::video::Pixels::Rgb,
                hardware: false,
                delay_ms: crate::config::get().video_delay_ms,
            }),
            _ => None,
        };
        self.screen.play(source);
        let wait = self.screen.tick();
        if let Some(e) = self.screen.take_error() {
            match self.current_track().and_then(|t| t.yt_id.clone()) {
                Some(id) if !self.video_retried => {
                    self.video_retried = true;
                    crate::video::forget(&id);
                    self.look_up_video();
                }
                _ => self.video = Video::Missing(e),
            }
        }
        wait.map_or(calm, |w| w.min(calm))
    }

    // ── Lyrics ───────────────────────────────────────────────────────────────

    pub fn current_track(&self) -> Option<&Song> {
        self.current.and_then(|i| self.tracks.get(i))
    }

    /// The playing song's lyric lines, and whether they are timed.
    pub fn shown_lines(&self) -> Option<(&[LyricLine], bool)> {
        let sheet = self.book.sheet(&self.current_track()?.path)?;
        Some((sheet.lyrics.lines()?, sheet.lyrics.is_synced()))
    }

    pub fn song_lang(&self) -> Option<&'static str> {
        self.book.sheet(&self.current_track()?.path)?.lang
    }

    /// Starts every lookup the playing song's lyrics still need.
    pub fn ensure_lyrics(&mut self) {
        let Some(q) = self.current_track().map(|t| Query::from(&t.track)) else { return };
        for job in self.book.needed(&q) {
            let jobs = self.jobs.clone();
            self.rt.spawn(async move {
                let _ = jobs.send(Job::Lyrics(job.run().await));
            });
        }
    }

    pub fn toggle_lyrics(&mut self) {
        self.show_lyrics = !self.show_lyrics;
        if !self.show_lyrics && self.pane == Pane::Lyrics {
            self.pane = Pane::List;
        }
        self.save_state();
    }

    /// Switches a line under (or readings over) the lyrics on or off.
    pub fn toggle_extra(&mut self, want: Want) {
        let mut cfg = crate::config::Config::clone(&crate::config::get());
        let on = !want.is_on(&cfg);
        want.set(&mut cfg, on);
        crate::config::set(cfg);
        let lang = self.song_lang();
        let what = match want {
            Want::Furigana => "Furigana",
            Want::PinyinAbove => "Pinyin over the characters",
            Want::Pronunciation => crate::lang::pronunciation_name(lang),
            Want::Translation => "Translation",
        };
        let fits = lang.is_none() || crate::lyrics::offers(lang, want);
        self.info(match (on, fits) {
            (false, _) => format!("{what} off"),
            (true, true) => format!("{what} on"),
            (true, false) => format!("{what} on (this song doesn't need it)"),
        });
        self.lyrics_rev += 1;
        self.ensure_lyrics();
    }

    pub fn set_lyrics_offset(&mut self, secs: f32) {
        let Some(track) = self.current_track() else { return };
        let path = track.path.clone();
        if !self.book.sheet(&path).is_some_and(|s| s.lyrics.is_synced()) {
            self.info("This song has no synced lyrics to shift");
            return;
        }
        self.lyrics_offset = (secs * 10.0).round() / 10.0;
        crate::persist::set_lyrics_offset(path, self.lyrics_offset);
        self.lyrics_rev += 1;
        let o = self.lyrics_offset;
        self.info(if o == 0.0 { "Lyrics timing reset".to_string() } else { format!("Lyrics shifted {o:+.1} s") });
    }

    /// Makes `line_time` the line being sung now.
    pub fn sync_lyric_line(&mut self, line_time: Duration) {
        let secs = self.position.as_secs_f64() - line_time.as_secs_f64();
        self.set_lyrics_offset(secs as f32);
    }

    /// The song position the lyrics are matched against.
    pub fn lyric_position(&self) -> Duration {
        Duration::from_secs_f64((self.position.as_secs_f64() - self.lyrics_offset as f64).max(0.0))
    }

    /// Seeks to where a lyric line is sung.
    pub fn seek_to_line(&mut self, line_time: Duration) {
        let at = (line_time.as_secs_f64() + self.lyrics_offset as f64).max(0.0);
        self.seek_to(Duration::from_secs_f64(at));
    }

    // ── Background results ───────────────────────────────────────────────────

    pub fn on_job(&mut self, job: Job) {
        match job {
            Job::Lyrics(done) => {
                self.book.finish(done);
                self.lyrics_rev += 1;
                self.ensure_lyrics();
            }
            Job::Video(id, found) => {
                if self.current_track().and_then(|t| t.yt_id.as_ref()) != Some(&id) {
                    return;
                }
                self.video = match found {
                    Ok(info) if !info.formats.is_empty() => Video::Ready(info),
                    Ok(_) => Video::Missing("This one has no video".into()),
                    Err(e) => Video::Missing(e),
                };
                // The next song's links, so that its video starts at once.
                if let Some(next) = self.up_next().and_then(|i| self.tracks[i].yt_id.clone()) {
                    self.rt.spawn(async move { crate::video::info(&next).await.map(|_| ()) });
                }
            }
            Job::Cover(path, art) => {
                if self.current_track().is_some_and(|t| t.path == path) {
                    if let Some(img) = art {
                        self.cover = Some((path, img));
                        if let Some(track) = self.current_track().cloned() {
                            if let Some(url) = cover_file_url() {
                                self.send_mpris(MprisUpdate::Metadata {
                                    title: track.title.clone(),
                                    artist: display_artist(&track),
                                    album: track.album.clone(),
                                    duration_us: track.duration.as_micros() as i64,
                                    art_url: Some(url),
                                });
                            }
                        }
                    }
                }
            }
            Job::YtResults(id, result) => {
                if let Some(Modal::YouTube(d)) = &mut self.modal {
                    if d.search_id == id {
                        d.searching = false;
                        d.list_title = None;
                        match result {
                            Ok(results) => {
                                d.message = results.is_empty().then(|| "Nothing found".to_string());
                                d.results = results;
                                d.cursor = 0;
                                d.preview = None;
                                d.typing = d.results.is_empty();
                            }
                            Err(e) => d.message = Some(e),
                        }
                    }
                }
                self.youtube_preview();
            }
            Job::YtResolved(id, result) => {
                let still = matches!(&self.modal, Some(Modal::YouTube(d)) if d.search_id == id);
                if still {
                    match result {
                        Ok(r) => {
                            let (title, n) = (r.list_title.clone(), r.items.len());
                            self.on_job(Job::YtResults(id, Ok(r.items)));
                            if let Some(Modal::YouTube(d)) = &mut self.modal {
                                d.list_title = title.clone();
                                if n > 0 {
                                    d.message = Some(match title {
                                        Some(t) => format!("“{t}”: {n} songs. Enter downloads one, A downloads all into a playlist"),
                                        None => "Enter downloads it".to_string(),
                                    });
                                }
                            }
                        }
                        Err(e) => self.on_job(Job::YtResults(id, Err(e))),
                    }
                }
            }
            Job::YtChecked(err) => {
                if let (Some(err), Some(Modal::YouTube(_))) = (err, &self.modal) {
                    self.modal = None;
                    self.error(err);
                }
            }
            Job::YtPreview(id, img) => {
                if let (Some(Modal::YouTube(d)), Some(img)) = (&mut self.modal, img) {
                    if d.results.get(d.cursor).is_some_and(|r| r.id == id) {
                        d.preview = Some((id, img));
                    }
                }
            }
            Job::YtDownloaded(url, result) => {
                if let Some(Modal::YouTube(d)) = &mut self.modal {
                    d.downloading.remove(&url);
                    if result.is_ok() {
                        d.saved.insert(url.clone());
                    }
                }
                match result {
                    Ok(_) => {
                        self.info("Downloaded into your library");
                        self.rescan(Rescan::AfterDownload);
                    }
                    Err(e) => self.error(format!("Download failed: {e}")),
                }
            }
            Job::ImportDownloaded(result) => {
                if let Some(job) = &mut self.import_job {
                    match result {
                        Ok(_) => job.done += 1,
                        Err(_) => job.failed += 1,
                    }
                }
                self.import_next();
            }
            Job::Scanned(tracks, why) => self.on_scanned(tracks, why),
            Job::LookedUp(result) => {
                self.looking_up = false;
                self.rename_songs();
                // Without a connection, at the next start or scan.
                if result.is_ok() {
                    self.look_up_albums();
                }
            }
            Job::PhoneAddresses(a) => self.phone_addresses = a,
        }
    }

    // ── YouTube ──────────────────────────────────────────────────────────────

    pub fn open_youtube(&mut self) {
        // yt-dlp is checked in the background: the dialog opens at once.
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let err = tokio::task::spawn_blocking(|| crate::youtube::preflight(&crate::config::get())).await.ok().flatten();
            let _ = jobs.send(Job::YtChecked(err));
        });
        self.modal = Some(Modal::YouTube(YtDialog {
            input: Input::default(),
            results: Vec::new(),
            cursor: 0,
            typing: true,
            searching: false,
            search_id: 0,
            message: None,
            downloading: HashSet::new(),
            saved: HashSet::new(),
            list_title: None,
            preview: None,
        }));
    }

    /// Loads the large cover of the selected YouTube result.
    pub fn youtube_preview(&mut self) {
        let Some(Modal::YouTube(d)) = &self.modal else { return };
        let Some(r) = d.results.get(d.cursor) else { return };
        if d.preview.as_ref().is_some_and(|(id, _)| *id == r.id) {
            return;
        }
        let (id, jobs) = (r.id.clone(), self.jobs.clone());
        self.rt.spawn(async move {
            let bytes = crate::youtube::thumbnail_large(id.clone()).await;
            let img = tokio::task::spawn_blocking(move || {
                let img = image::load_from_memory(bytes.as_deref()?).ok()?;
                Some(img.resize_to_fill(160, 90, image::imageops::FilterType::Triangle).to_rgba8())
            })
            .await
            .ok()
            .flatten();
            let _ = jobs.send(Job::YtPreview(id, img));
        });
    }

    /// Downloads every song of a pasted playlist or album into a playlist.
    pub fn youtube_download_all(&mut self) {
        let Some(Modal::YouTube(d)) = &self.modal else { return };
        let Some(stem) = d.list_title.clone() else {
            self.info("Paste a playlist or album link to download all of it");
            return;
        };
        let links: HashMap<String, String> = d.results.iter().map(|r| (r.id.clone(), r.url.clone())).collect();
        let rows: Vec<crate::playlist_io::Row> =
            d.results.iter().map(|r| crate::playlist_io::Row { id: r.id.clone(), title: r.title.clone(), artist: r.uploader.clone() }).collect();
        self.modal = None;
        self.begin_import(stem, rows, move |r| links.get(&r.id).cloned().unwrap_or_default());
    }

    pub fn youtube_search(&mut self) {
        self.yt_search_seq += 1;
        let id = self.yt_search_seq;
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        let query = d.input.text.trim().to_string();
        if query.is_empty() {
            d.message = Some("Type something to search for".into());
            return;
        }
        d.searching = true;
        d.search_id = id;
        d.message = None;
        let (jobs, limit) = (self.jobs.clone(), crate::config::get().yt_search_results);
        if crate::youtube::looks_like_url(&query) {
            self.rt.spawn(async move {
                let result = crate::youtube::resolve(&query).await;
                let _ = jobs.send(Job::YtResolved(id, result));
            });
            return;
        }
        self.rt.spawn(async move {
            let result = crate::youtube::search(&query, limit).await;
            let _ = jobs.send(Job::YtResults(id, result));
        });
    }

    pub fn youtube_download(&mut self) {
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        let Some(r) = d.results.get(d.cursor) else { return };
        if d.downloading.contains(&r.url) || d.saved.contains(&r.url) {
            return;
        }
        let (url, title) = (r.url.clone(), r.title.clone());
        d.downloading.insert(url.clone());
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let result = crate::youtube::download(&url).await;
            let _ = jobs.send(Job::YtDownloaded(url, result));
        });
        self.info(format!("Downloading “{title}”…"));
    }

    // ── Playlists ────────────────────────────────────────────────────────────

    pub fn prompt(&mut self, title: &str, hint: &str, text: &str, purpose: PlaylistPrompt) {
        self.modal = Some(Modal::Prompt(Prompt { title: title.into(), hint: hint.into(), input: Input::new(text), purpose }));
    }

    pub fn submit_prompt(&mut self) {
        let Some(Modal::Prompt(p)) = self.modal.take() else { return };
        let text = p.input.text.trim().to_string();
        match p.purpose {
            PlaylistPrompt::New { then_add } => {
                if text.is_empty() {
                    return;
                }
                if self.playlists().contains(&text) {
                    self.error(format!("There's already a playlist called “{text}”"));
                    return;
                }
                crate::persist::create_playlist(text.clone());
                if let Some(path) = then_add {
                    crate::persist::add_to_playlist(text.clone(), path);
                    self.info(format!("Added to “{text}”"));
                } else {
                    self.info(format!("Created “{text}”"));
                }
                self.rebuild_nav();
                self.refresh_items();
            }
            PlaylistPrompt::Rename(old) => {
                if text.is_empty() || text == old {
                    return;
                }
                if self.playlists().contains(&text) {
                    self.error(format!("There's already a playlist called “{text}”"));
                    return;
                }
                crate::persist::rename_playlist(old, text.clone());
                if matches!(&self.source, Source::Nav(Nav::Playlist(_))) {
                    self.source = Source::Nav(Nav::Playlist(text.clone()));
                }
                self.rebuild_nav();
                if let Some(i) = self.nav.iter().position(|n| *n == Nav::Playlist(text.clone())) {
                    self.nav_cursor = i;
                }
                self.refresh_items();
                self.info(format!("Renamed to “{text}”"));
            }
            PlaylistPrompt::Export(name) => self.export_playlist(&name, &text),
            PlaylistPrompt::Import => self.import_playlist(&text),
            PlaylistPrompt::BotDir => self.set_bot_data_dir(&text),
        }
    }

    pub fn set_bot_data_dir(&mut self, path: &str) {
        let path = path.trim();
        if path.is_empty() {
            self.error("The Discord bot data folder can't be empty");
            return;
        }
        self.bot_data_dir = path.to_string();
        self.save_config();
        self.info(format!(
            "Discord bot data folder: {}",
            crate::config::expand_tilde(&self.bot_data_dir).display()
        ));
    }

    /// Replaces the YoutubeMusicDiscordBot's saved queue with a playlist.
    pub fn export_playlist_to_bot(&mut self, name: &str) {
        let paths = crate::persist::get(|db| db.playlists.get(name).cloned().unwrap_or_default());
        let tracks: Vec<&Track> = self.by_paths(&paths).into_iter().map(|i| &self.tracks[i].track).collect();
        let dir = crate::config::expand_tilde(&self.bot_data_dir);
        match crate::bot_exchange::export_playlist(&dir, name, &tracks) {
            Ok(report) if report.skipped > 0 => self.info(format!(
                "Sent “{name}” to Discord bot: {} songs ({} skipped: no YouTube id)",
                report.written, report.skipped
            )),
            Ok(report) => self.info(format!("Sent “{name}” to Discord bot: {} songs", report.written)),
            Err(e) => self.error(e),
        }
    }

    /// Imports the YoutubeMusicDiscordBot's saved queue as a playlist.
    pub fn import_playlist_from_bot(&mut self) {
        if self.import_job.is_some() {
            self.error("An import is already running");
            return;
        }
        let dir = crate::config::expand_tilde(&self.bot_data_dir);
        match crate::bot_exchange::read_queue(&dir) {
            Ok((name, rows)) if !rows.is_empty() => {
                self.begin_import(name, rows, |r| format!("https://www.youtube.com/watch?v={}", r.id))
            }
            Ok(_) => self.error("The Discord bot's queue is empty"),
            Err(e) => self.error(e),
        }
    }

    pub fn add_to_playlist(&mut self, name: &str, path: PathBuf) {
        crate::persist::add_to_playlist(name.to_string(), path);
        self.info(format!("Added to “{name}”"));
        if self.current_playlist().as_deref() == Some(name) {
            self.refresh_items();
        }
    }

    pub fn remove_from_playlist(&mut self) {
        let (Some(name), Some(idx)) = (self.current_playlist(), self.selected_track()) else { return };
        let path = self.tracks[idx].path.clone();
        crate::persist::write(|db| {
            if let Some(list) = db.playlists.get_mut(&name) {
                list.retain(|p| p != &path);
            }
        });
        let title = self.tracks[idx].title.clone();
        self.refresh_items();
        self.info(format!("Removed “{title}” from “{name}”"));
    }

    pub fn delete_playlist(&mut self, name: &str) {
        crate::persist::delete_playlist(name.to_string());
        if self.current_playlist().as_deref() == Some(name) {
            self.source = Source::Nav(Nav::Songs);
        }
        self.rebuild_nav();
        self.refresh_items();
        self.info(format!("Deleted “{name}”"));
    }

    /// Moves songs (path, title) into the 3-day backup dump and drops them
    /// from the library, the queue and the playlists.
    pub fn delete_songs(&mut self, items: Vec<(PathBuf, String)>) {
        let mut deleted = Vec::new();
        let mut errors = Vec::new();
        for (path, title) in &items {
            let track = self.tracks.iter().map(|s| &s.track).find(|t| &t.path == path);
            let (title, artist, yt_id) = track.map_or((title.as_str(), "", None), |t| (t.title.as_str(), t.artist.as_str(), t.yt_id.as_deref()));
            match crate::deleted::move_to_dump(path, title, artist, yt_id) {
                Ok(_) => deleted.push(path.clone()),
                Err(e) => errors.push(e),
            }
        }
        if deleted.is_empty() {
            if let Some(e) = errors.first() {
                self.error(format!("Couldn't delete: {e}"));
            }
            return;
        }
        crate::persist::forget(&deleted);
        // Stop the music if the playing song was deleted.
        let current_path = self.current.and_then(|i| self.tracks.get(i).map(|t| t.path.clone()));
        if current_path.as_ref().is_some_and(|p| deleted.contains(p)) {
            self.player.send(crate::audio::AudioCommand::Stop);
            if let Some(phone) = &self.phone {
                phone.command(crate::phone::Cmd::Pause);
            }
            self.state = crate::audio::PlaybackState::Stopped;
            self.current = None;
            self.queue.clear();
            self.queue_pos = 0;
        }
        let remaining: Vec<Song> = self.tracks.iter().filter(|t| !deleted.contains(&t.path)).cloned().collect();
        self.on_scanned(remaining, Rescan::AfterDelete);
        let n = deleted.len();
        if let Some(e) = errors.first() {
            self.error(format!("Moved {n} to the backup dump; {} failed: {e}", errors.len()));
        } else {
            self.info(format!(
                "Moved {n} song{} to the backup dump (deleted for good after 3 days)",
                if n == 1 { "" } else { "s" }
            ));
        }
    }

    /// Deletes an album or genre. Its songs stay, unless `songs_too`.
    pub fn delete_group(&mut self, group: Group, name: &str, songs_too: bool) {
        if songs_too {
            return self.delete_songs(self.songs_of(group, name).iter().map(|t| (t.path.clone(), t.title.clone())).collect());
        }
        catalog::delete(if group == Group::Album { Kind::Album } else { Kind::Genre }, name);
        self.rename_songs();
        self.info(format!("Deleted “{name}”. Its songs are still in your library."));
    }

    pub fn bring_back_deleted(&mut self) {
        catalog::bring_back_deleted();
        self.rename_songs();
    }

    fn export_playlist(&mut self, name: &str, path: &str) {
        let path = crate::config::expand_tilde(path);
        let paths = crate::persist::get(|db| db.playlists.get(name).cloned().unwrap_or_default());
        let tracks: Vec<&Track> = self.by_paths(&paths).into_iter().map(|i| &self.tracks[i].track).collect();
        let csv = crate::playlist_io::to_csv(tracks);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        match std::fs::write(&path, csv) {
            Ok(()) => self.info(format!("Saved “{name}” to {}", path.display())),
            Err(e) => self.error(format!("Couldn't save {}: {e}", path.display())),
        }
    }

    fn import_paths(&self, rows: &[crate::playlist_io::Row]) -> Vec<PathBuf> {
        rows.iter()
            .filter_map(|r| {
                self.tracks.iter().map(|s| &s.track).find(|t| {
                    if r.id.is_empty() {
                        t.title.eq_ignore_ascii_case(&r.title) && t.artist.eq_ignore_ascii_case(&r.artist)
                    } else {
                        t.yt_id.as_deref() == Some(r.id.as_str())
                    }
                })
            })
            .map(|t| t.path.clone())
            .collect()
    }

    fn import_playlist(&mut self, path: &str) {
        if self.import_job.is_some() {
            self.error("An import is already running");
            return;
        }
        let path = crate::config::expand_tilde(path);
        let rows = match std::fs::read_to_string(&path) {
            Ok(text) => crate::playlist_io::parse_csv(&text),
            Err(e) => {
                self.error(format!("Couldn't read {}: {e}", path.display()));
                return;
            }
        };
        if rows.is_empty() {
            self.error("No songs in that file");
            return;
        }
        // Named after the file, never replacing an existing playlist.
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Imported".into());
        self.begin_import(stem, rows, |r| format!("https://www.youtube.com/watch?v={}", r.id));
    }

    /// Makes a playlist named after `stem` (never replacing one) from `rows`:
    /// songs already in the library are added now, the rest are downloaded
    /// one by one from `link(row)` and added when all are done.
    fn begin_import(&mut self, stem: String, rows: Vec<crate::playlist_io::Row>, link: impl Fn(&crate::playlist_io::Row) -> String) {
        if self.import_job.is_some() {
            self.error("An import is already running");
            return;
        }
        let existing: HashSet<String> = self.playlists().into_iter().collect();
        let name = (1..)
            .map(|n| if n == 1 { stem.clone() } else { format!("{stem} ({n})") })
            .find(|n| !existing.contains(n))
            .unwrap_or(stem);
        let have: HashSet<&str> = self.tracks.iter().filter_map(|t| t.yt_id.as_deref()).collect();
        let mut queued = HashSet::new();
        let pending: VecDeque<String> = rows
            .iter()
            .filter(|r| !r.id.is_empty() && !have.contains(r.id.as_str()) && queued.insert(r.id.clone()))
            .map(&link)
            .collect();
        let paths = self.import_paths(&rows);
        let found = paths.len();
        crate::persist::write(|db| {
            db.playlists.insert(name.clone(), paths);
        });
        self.rebuild_nav();
        if pending.is_empty() {
            self.info(format!("Imported “{name}” ({found} songs)"));
            return;
        }
        if crate::youtube::preflight(&crate::config::get()).is_some() {
            self.error(format!("Imported “{name}” ({found} songs); install yt-dlp to download the {} missing", pending.len()));
            return;
        }
        let total = pending.len();
        self.import_job = Some(ImportJob { name, rows, pending, total, done: 0, failed: 0 });
        self.import_next();
    }

    fn import_next(&mut self) {
        let Some(job) = &mut self.import_job else { return };
        match job.pending.pop_front() {
            Some(link) => {
                let n = job.total - job.pending.len();
                let total = job.total;
                self.info(format!("Importing: downloading {n} of {total}…"));
                let jobs = self.jobs.clone();
                self.rt.spawn(async move {
                    let result = crate::youtube::download(&link).await;
                    let _ = jobs.send(Job::ImportDownloaded(result));
                });
            }
            None => self.rescan(Rescan::AfterImport),
        }
    }

    fn finish_import(&mut self) {
        let Some(job) = self.import_job.take() else { return };
        let paths = self.import_paths(&job.rows);
        let count = paths.len();
        crate::persist::write(|db| {
            db.playlists.insert(job.name.clone(), paths);
        });
        self.refresh_items();
        match job.failed {
            0 => self.info(format!("Imported “{}” ({count} songs)", job.name)),
            n => self.error(format!("Imported “{}” ({count} songs; {n} couldn't be downloaded)", job.name)),
        }
        let _ = job.done;
    }

    pub fn import_progress(&self) -> Option<String> {
        self.import_job.as_ref().map(|j| format!("Importing “{}”: {} of {}", j.name, j.done + j.failed, j.total))
    }

    // ── Tags ─────────────────────────────────────────────────────────────────

    pub fn open_tag_editor(&mut self) {
        let Some(idx) = self.selected_track() else {
            self.info("Select a song to edit its tags");
            return;
        };
        let song = &self.tracks[idx];
        let t = &song.track;
        let shown = [song.album.clone(), song.genre.clone()];
        let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        let fields = vec![
            Input::new(&t.title),
            Input::new(&t.artist),
            Input::new(&shown[0]),
            Input::new(&shown[1]),
            Input::new(num(t.year)),
            Input::new(num(t.track_number)),
            Input::new(num(t.disc_number)),
        ];
        self.modal = Some(Modal::Tags(TagEditor { path: t.path.clone(), shown, fields, cursor: 0, error: None }));
    }

    pub fn save_tags(&mut self) {
        let Some(Modal::Tags(ed)) = &mut self.modal else { return };
        let mut f: Vec<String> = ed.fields.iter().map(|i| i.text.trim().to_string()).collect();
        let num = |s: &str| -> Result<Option<u32>, ()> { if s.is_empty() { Ok(None) } else { s.parse().map(Some).map_err(|_| ()) } };
        let (Ok(year), Ok(track), Ok(disc)) = (num(&f[4]), num(&f[5]), num(&f[6])) else {
            ed.error = Some("Year, track and disc must be numbers".into());
            return;
        };
        let path = ed.path.clone();
        let Some(t) = self.tracks.iter_mut().find(|t| t.path == path).map(|t| &mut t.track) else { return };
        // An album or genre left as it was stays as it is in the file.
        let typed = [f[2] != ed.shown[0], f[3] != ed.shown[1]];
        for (i, in_file) in [(2, &t.album), (3, &t.genre)] {
            if !typed[i - 2] {
                f[i].clone_from(in_file);
            }
        }
        match crate::library::scanner::write_tags(&path, &f[0], &f[1], &f[2], &f[3], track, disc, None, year) {
            Ok(()) => {
                [&mut t.title, &mut t.artist, &mut t.album, &mut t.genre].into_iter().zip(&f).for_each(|(tag, text)| tag.clone_from(text));
                (t.year, t.track_number, t.disc_number) = (year, track, disc);
                for (typed, kind, name) in [(typed[0], Kind::Album, &f[2]), (typed[1], Kind::Genre, &f[3])] {
                    if typed {
                        catalog::typed(kind, name, [path.clone()]);
                    }
                }
                self.modal = None;
                self.rename_songs();
                self.look_up_albums();
                self.info("Tags saved");
            }
            Err(e) => ed.error = Some(format!("Couldn't save: {e}")),
        }
    }

    // ── Settings ─────────────────────────────────────────────────────────────

    pub const SETTINGS: [&'static str; 7] =
        ["Theme", "Visualiser", "Online lyrics", "Volume", "Bot data folder", "Look up albums and genres", "Deleted albums and genres"];

    pub fn settings_value(&self, row: usize) -> String {
        match row {
            0 => {
                if self.theme_mode == "manual" {
                    self.theme_preset.clone()
                } else {
                    "follow Omarchy".into()
                }
            }
            1 => if self.spectrum_mirrored { "mirrored" } else { "bottom" }.into(),
            2 => if self.lyrics_online { "on (lrclib.net)" } else { "off (local files only)" }.into(),
            3 => format!("{}%", (self.volume * 100.0).round()),
            4 => self.bot_data_dir.clone(),
            5 => if self.look_up { "on (Apple's music catalogue)" } else { "off" }.into(),
            _ => {
                let names = catalog::deleted();
                if names.is_empty() { "none".into() } else { names.join(", ") }
            }
        }
    }

    /// Changes a setting by one step (`dir` is ±1) and saves it.
    pub fn change_setting(&mut self, row: usize, dir: i32) {
        match row {
            0 => {
                let presets = crate::theme::AVAILABLE_PRESETS;
                let mut choices = vec!["auto".to_string()];
                choices.extend(presets.iter().map(|p| p.to_string()));
                let now = if self.theme_mode == "manual" { self.theme_preset.clone() } else { "auto".into() };
                let i = choices.iter().position(|c| *c == now).unwrap_or(0) as i32;
                let next = &choices[(i + dir).rem_euclid(choices.len() as i32) as usize];
                if next == "auto" {
                    self.theme_mode = "auto".into();
                } else {
                    self.theme_mode = "manual".into();
                    self.theme_preset = next.clone();
                }
                crate::theme::reload_with_mode(&self.theme_mode, &self.theme_preset);
            }
            1 => self.spectrum_mirrored = !self.spectrum_mirrored,
            2 => self.lyrics_online = !self.lyrics_online,
            3 => {
                self.volume_by(0.05 * dir as f32);
                return;
            }
            5 => self.look_up = !self.look_up,
            _ => return,
        }
        self.save_config();
    }

    /// Puts a setting back to its default and saves it.
    pub fn revert_setting(&mut self, row: usize) {
        let default = crate::config::Config::default();
        match row {
            0 => {
                (self.theme_mode, self.theme_preset) = (default.theme_mode, default.theme_preset);
                crate::theme::reload_with_mode(&self.theme_mode, &self.theme_preset);
            }
            1 => self.spectrum_mirrored = default.spectrum_style != "bottom",
            2 => self.lyrics_online = default.lyrics_online,
            3 => {
                self.volume_by(default.volume - self.volume);
                return;
            }
            4 => self.bot_data_dir = default.bot_data_dir,
            5 => self.look_up = default.look_up,
            _ => return,
        }
        self.save_config();
    }

    fn save_config(&mut self) {
        // Re-read the file so changes made by the GUI meanwhile are kept.
        let path = crate::config::config_path();
        let mut cfg: crate::config::Config = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_else(|| crate::config::Config::clone(&crate::config::get()));
        cfg.theme_mode = self.theme_mode.clone();
        cfg.theme_preset = self.theme_preset.clone();
        cfg.spectrum_style = if self.spectrum_mirrored { "mirrored" } else { "bottom" }.into();
        cfg.lyrics_online = self.lyrics_online;
        cfg.bot_data_dir = self.bot_data_dir.clone();
        let names_change = cfg.look_up != self.look_up;
        cfg.look_up = self.look_up;
        crate::config::set(cfg);
        if names_change {
            self.rename_songs();
            self.look_up_albums();
        }
    }

    // ── Phone ────────────────────────────────────────────────────────────────

    /// Starts the phone player's server if it isn't running.
    pub fn ensure_phone_server(&mut self) -> bool {
        if self.phone.is_some() {
            return true;
        }
        match crate::phone::Server::start(&self.rt, crate::config::get().phone_port, &self.tracks) {
            Ok(server) => {
                let (jobs, port) = (self.jobs.clone(), server.port);
                self.rt.spawn(async move {
                    let addresses = crate::phone::addresses(port).await;
                    let _ = jobs.send(Job::PhoneAddresses(addresses));
                });
                self.phone_addresses = vec![format!("http://localhost:{port}")];
                self.phone = Some(server);
                true
            }
            Err(e) => {
                self.error(e);
                false
            }
        }
    }

    /// Shows how to connect the phone, with a fresh pairing code.
    pub fn open_phone_dialog(&mut self) {
        if !self.ensure_phone_server() {
            return;
        }
        self.phone_code = self.phone.as_ref().map(|s| s.new_pairing_code());
        self.modal = Some(Modal::Phone);
    }

    /// Moves playback between the laptop and the phone, at the same spot.
    pub fn toggle_output(&mut self) {
        match self.output {
            Output::Laptop => {
                if !self.ensure_phone_server() {
                    return;
                }
                self.player.send(AudioCommand::Stop);
                self.output = Output::Phone;
                let play = self.state == PlaybackState::Playing;
                if self.current.is_some() {
                    if let Some(phone) = &self.phone {
                        phone.command(crate::phone::Cmd::Load { at: self.position.as_secs_f64(), play });
                    }
                }
                self.spectrum.iter_mut().for_each(|b| *b = 0.0);
                self.open_phone_dialog();
            }
            Output::Phone => {
                self.output = Output::Laptop;
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Release);
                }
                if let Some(track) = self.current_track().cloned() {
                    let was_playing = self.state == PlaybackState::Playing;
                    self.player.send(AudioCommand::Play(track.track.path));
                    self.player.send(AudioCommand::Seek(self.position));
                    if !was_playing {
                        self.player.send(AudioCommand::Pause);
                    }
                }
                self.info("Playing on this computer");
            }
        }
        self.phone_published = None;
    }

    /// Once per frame: handle the phone page's messages, publish changes.
    pub fn sync_phone(&mut self) {
        let mut events = Vec::new();
        if let Some(phone) = &mut self.phone {
            while let Some(ev) = phone.try_event() {
                events.push(ev);
            }
        }
        for ev in events {
            self.on_phone(ev);
        }
        let Some(phone) = &self.phone else { return };

        let id_of = |i: Option<usize>| i.and_then(|i| self.tracks.get(i)).map(|t| t.id);
        let now = if self.output == Output::Phone { id_of(self.current) } else { None };
        let next = if self.output == Output::Phone { id_of(self.up_next()) } else { None };
        let skip = if self.output == Output::Phone { id_of(self.skip_target()) } else { None };
        let playing = self.state == PlaybackState::Playing;
        phone.set_position(self.position.as_secs_f64());
        let key = (now, next, skip, playing);
        if self.phone_published != Some(key) {
            let track = if self.output == Output::Phone { self.current_track() } else { None };
            phone.set_now(track, next, skip, playing, self.output == Output::Phone);
            self.phone_published = Some(key);
        }

        // Lyrics for the page, with this song's timing fix applied.
        let lyrics_key = (now, self.lyrics_rev, (self.lyrics_offset * 10.0) as i64);
        if lyrics_key != self.phone_lyrics_published {
            let lines = self.shown_lines().filter(|_| now.is_some());
            let path = self.current_track().map(|t| t.path.as_path());
            let below = |i: usize| -> Vec<String> {
                let of = |l: Option<&[String]>| l.and_then(|l| l.get(i)).filter(|l| !l.is_empty()).cloned();
                path.into_iter().flat_map(|p| [of(self.book.pronunciation(p)), of(self.book.translation(p))]).flatten().collect()
            };
            let lines = lines.map(|(l, synced)| (l.iter().enumerate().map(|(i, l)| (l.clone(), below(i))).collect(), synced));
            phone.set_lyrics(now, lines, self.lyrics_offset as f64);
            self.phone_lyrics_published = lyrics_key;
        }
    }

    fn on_phone(&mut self, ev: crate::phone::Event) {
        use crate::phone::Event;
        self.phone_seen = Some(Instant::now());
        if self.output != Output::Phone {
            return;
        }
        let current_id = self.current_track().map(|t| t.id);
        match ev {
            Event::Report { id, at, playing } => {
                if Some(id) == current_id {
                    self.position = Duration::from_secs_f64(at.max(0.0));
                    let state = if playing { PlaybackState::Playing } else { PlaybackState::Paused };
                    if state != self.state {
                        self.state = state;
                        self.send_mpris(MprisUpdate::Status(if playing { PlaybackStatus::Playing } else { PlaybackStatus::Paused }));
                    }
                }
            }
            Event::Ended { id, next } => {
                if Some(id) != current_id {
                    return;
                }
                // The page has already started the song it was told comes next.
                match next.and_then(|n| self.tracks.iter().position(|t| t.id == n)) {
                    Some(i) => self.start_bookkeeping(i),
                    None => self.on_track_ended(),
                }
            }
            Event::Toggle => self.toggle_play(),
            Event::Play => self.resume(),
            Event::Pause => self.pause(),
            Event::Next => self.next(),
            Event::Previous => self.previous(),
            Event::Seek(at) => self.position = Duration::from_secs_f64(at.max(0.0)),
        }
    }

    /// Everything `start` does except telling a player to play.
    fn start_bookkeeping(&mut self, idx: usize) {
        let Some(track) = self.tracks.get(idx).cloned() else { return };
        self.current = Some(idx);
        if let Some(p) = self.queue.iter().position(|&i| i == idx) {
            self.queue_pos = p;
        }
        self.position = Duration::ZERO;
        self.duration = track.duration;
        self.state = PlaybackState::Playing;
        self.shuffle_next = self.pick_shuffle_next();
        crate::persist::increment_play_count(track.path.clone());
        crate::persist::add_to_recently_played(track.path.clone());
        self.lyrics_offset = crate::persist::lyrics_offset(&track.path);
        self.lyric_cursor = None;
        self.lyrics_rev += 1;
        self.ensure_lyrics();
        self.load_cover(&track.path);
        self.find_video();
        self.publish_track_mpris(&track, None);
        notify(&track.title, &display_artist(&track));
        // These lists change order as songs are played.
        if matches!(self.source, Source::Nav(Nav::Recent | Nav::MostPlayed)) {
            let keep = self.cursor;
            self.refresh_items();
            self.cursor = keep.min(self.items.len().saturating_sub(1));
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// The songs in the music folder, named as the desktop app names them.
fn songs_in(dir: &Path) -> Vec<Song> {
    let clean = crate::config::get().clean_titles;
    crate::library::scanner::scan_folder(dir).into_iter().map(|t| Song::new(t, clean)).collect()
}

pub fn fmt_time(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn display_artist(track: &Song) -> String {
    if track.artist.trim().is_empty() {
        "Unknown Artist".to_string()
    } else {
        track.artist.clone()
    }
}

fn cover_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var("HOME").ok()?).join(".cache/lavanda/cover.jpg"))
}

fn cover_file_url() -> Option<String> {
    let path = cover_file()?;
    path.exists().then(|| format!("file://{}", path.display()))
}

/// The same file the GUI writes, for MPRIS album art.
fn publish_cover_file(bytes: &[u8]) {
    if let Some(path) = cover_file() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(path, bytes).ok();
    }
}

/// Desktop notification for a new song. Waited on in a thread so the
/// process doesn't linger as a zombie.
fn notify(title: &str, artist: &str) {
    let child = std::process::Command::new("notify-send")
        .args([crate::audio::mpris::APP_NAME, &format!("{title} — {artist}"), "--icon=audio-x-generic", "--expire-time=3000", "--urgency=low"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// How long the lyrics stay where the listener scrolled them.
pub const LYRIC_PAUSE: Duration = Duration::from_secs(10);

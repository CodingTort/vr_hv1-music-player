//! State and behaviour of the terminal client. Drawing lives in `view.rs`,
//! key and mouse handling in `input.rs`, the phone player in `phone/mod.rs`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::audio::mpris::{LoopStatus, PlaybackStatus};
use crate::audio::{AudioCommand, AudioEvent, AudioPlayer, MprisCommand, MprisUpdate, PlaybackState, Tuning};
use crate::catalog::{self, Kind};
use crate::config::Config;
use crate::history::Listening;
use crate::library::models::{same_name, Song, Track};
use crate::lyrics::{Book, LyricLine, Offer, Query, Want};
use crate::phone;
use crate::playlist_io::{self, Row};
use crate::queue::{is_unwanted, Queue, Repeat, Sleep, SongRef, SLEEPY};
use crate::releases::Release;
use crate::search::{Field, Index};
use crate::stream;
use crate::youtube::YtResult;

// ── Background work ──────────────────────────────────────────────────────────

/// Results of work done off the UI thread.
pub enum Job {
    Lyrics(crate::lyrics::Done),
    LyricsFound(String, Result<Vec<Offer>, String>),
    YtResults(u64, Result<Vec<YtResult>, String>),
    YtResolved(u64, Result<crate::youtube::Resolved, String>),
    Releases(String, Result<Vec<Release>, String>),
    Newer(crate::update::Newer),
    ToolsHere(Result<(), String>),
    YtPreview(String, Option<image::RgbaImage>),
    YtDownloaded(String, Result<Option<PathBuf>, String>),
    ImportDownloaded(Result<Option<PathBuf>, String>),
    Scanned(Vec<SongRef>, Rescan),
    FolderLooked(bool),
    /// The sound outputs there are.
    Outputs(Vec<(String, String)>),
    /// The music catalogue was asked about some songs.
    LookedUp(Result<(), String>),
    Cover(PathBuf, Option<image::RgbaImage>),
    /// Where a video (by its id) can be streamed from.
    Video(String, Result<Arc<crate::video::Info>, String>),
    PhoneAddresses(Vec<String>),
    /// Names and lyrics, ready to be searched.
    Indexed(Index),
    /// A song has arrived from YouTube to be played, or not.
    Fetched(PathBuf, Result<(), String>),
    /// Which video a song is that a playlist waits for: to keep it, or to play.
    WantedFound(String, Row, bool, Result<Row, String>),
    /// Songs that go with one, to start now or to follow the queue.
    Radio(Result<Vec<SongRef>, String>, bool),
}

/// Why the library was scanned again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rescan {
    Manual,
    AfterDownload,
    AfterImport,
    AfterDelete,
    /// Files came into the music folder, or went.
    Noticed,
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
    /// One that makes itself.
    Mix,
}

impl Group {
    pub fn plural(self) -> &'static str {
        match self {
            Group::Artist => "Artists",
            Group::Album => "Albums",
            Group::Genre => "Genres",
            Group::Mix => "Mixes",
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
    /// What plays next.
    Queue,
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
            Nav::Queue => "Up Next".into(),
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
    /// Songs that are there more than once.
    Twice,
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
    /// Set the ID of the listener's application at Discord.
    DiscordApp,
}

pub struct Prompt {
    pub title: String,
    pub hint: String,
    pub input: Input,
    pub purpose: PlaylistPrompt,
}

/// What an artist brought out.
pub struct ReleaseList {
    pub of: String,
    /// With whether the library has it.
    pub all: Vec<(Release, bool)>,
    pub cursor: usize,
    /// What there is to say instead of a list.
    pub message: String,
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
    /// The results are the songs of a release: they follow one another.
    pub release: bool,
    /// They are the songs that this playlist waits for.
    pub wanted: Option<(String, Vec<Row>)>,
    /// Large cover of the selected result (16:9).
    pub preview: Option<(String, image::RgbaImage)>,
}

/// Lyrics to choose from, for one song.
pub struct LyricsDialog {
    song: Query,
    pub title: String,
    pub input: Input,
    pub found: Vec<Offer>,
    pub cursor: usize,
    /// The search box has the keyboard (else the list).
    pub typing: bool,
    pub message: &'static str,
    /// What was searched for last.
    asked: String,
}

impl LyricsDialog {
    pub fn secs(&self) -> f64 {
        self.song.duration.as_secs_f64()
    }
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
    /// What was listened to.
    Listening(crate::history::Period, crate::history::Figures),
    ConfirmDelete(String),
    /// Songs (path, title) waiting for the delete confirmation.
    ConfirmDeleteSongs(Vec<(PathBuf, String)>),
    /// An album or genre waiting for it.
    ConfirmDeleteGroup(Group, String),
    YouTube(YtDialog),
    Releases(ReleaseList),
    Lyrics(LyricsDialog),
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

/// A song of a list, as the YouTube dialog shows it.
fn as_result(row: &Row) -> YtResult {
    let duration = if row.secs > 0 { format!("{}:{:02}", row.secs / 60, row.secs % 60) } else { String::new() };
    let title = if row.title.is_empty() { row.id.clone() } else { row.title.clone() };
    YtResult { id: row.id.clone(), title, uploader: row.artist.clone(), duration, url: if row.id.is_empty() { String::new() } else { crate::youtube::link(&row.id) } }
}

struct ImportJob {
    name: String,
    pending: VecDeque<String>,
    total: usize,
    done: usize,
    failed: usize,
    /// Why none of them can be had.
    why: String,
}

// ── App ──────────────────────────────────────────────────────────────────────

/// What the phone page was last told: (song, next, skip, playing).
type PhoneKey = (Option<i64>, Option<i64>, Option<i64>, bool);

pub struct App {
    pub rt: Handle,
    jobs: UnboundedSender<Job>,

    // Library
    pub tracks: Vec<SongRef>,
    /// The last so many of them aren't in it: they are played from YouTube.
    guests: usize,
    mixes: Vec<crate::mixes::Mix>,
    index: Arc<Index>,
    indexed: bool,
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
    pub queue: Queue,
    tuning: Tuning,
    listening: Listening,
    pub sleep: Option<Sleep>,
    /// The music is fading out already.
    fading: bool,
    /// Songs in a row that couldn't be played.
    failed: usize,
    /// The queue's song is still on its way from YouTube.
    pub waiting: bool,
    /// This one takes over as soon as it is here; the music goes on meanwhile.
    coming: Option<SongRef>,
    /// Songs on their way; `None` when one couldn't be fetched.
    fetching: HashMap<PathBuf, Option<tokio::task::AbortHandle>>,
    /// When the place in the queue was last written down.
    kept: Instant,
    /// The sound outputs there are: the system's name for each, and one to show.
    outputs: Vec<(String, String)>,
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
    video_retries: u8,

    // Dialogs
    pub modal: Option<Modal>,
    import_job: Option<ImportJob>,
    /// The programs that YouTube needs are on their way.
    getting_tools: bool,
    yt_search_seq: u64,

    // Phone
    pub output: Output,
    pub phone: Option<crate::phone::Server>,
    phone_events: (UnboundedSender<phone::Event>, UnboundedReceiver<phone::Event>),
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
    /// The music folder, too. `None` while it is being looked at.
    folder_checked: Option<Instant>,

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
            guests: 0,
            mixes: Vec::new(),
            index: Arc::default(),
            indexed: false,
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
            queue: Queue::new(cfg.shuffle, if cfg.repeat { Repeat::One } else { Repeat::Off }),
            tuning: Tuning::from(&*cfg),
            listening: Listening::default(),
            sleep: None,
            fading: false,
            failed: 0,
            waiting: false,
            coming: None,
            fetching: HashMap::new(),
            kept: Instant::now(),
            outputs: Vec::new(),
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
            video_retries: 0,
            modal: None,
            import_job: None,
            getting_tools: false,
            yt_search_seq: 0,
            output: Output::Laptop,
            phone: None,
            phone_events: tokio::sync::mpsc::unbounded_channel(),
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
            folder_checked: Some(Instant::now()),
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
        if cfg.phone {
            // (The desktop player may have it already.)
            let _ = app.start_phone_server();
        }
        if cfg.carry_on {
            app.carry_on();
        }
        if cfg.updates {
            let jobs = app.jobs.clone();
            app.rt.spawn(async move {
                if let Some(newer) = crate::update::look("CodingTort/vr_hv1-music-player").await {
                    let _ = jobs.send(Job::Newer(newer));
                }
            });
        }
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
        self.keep_time();
        if let (true, Some(Modal::YouTube(d))) = (self.getting_tools, &mut self.modal) {
            d.message = Some(format!("Fetching: {} MB so far", crate::tools::arrived()));
        }
        if self.status.until.is_some_and(|t| Instant::now() >= t) {
            self.status = Status::default();
        }
        if self.lyric_cursor.is_some() && self.lyric_touched.is_none_or(|t| t.elapsed() >= LYRIC_PAUSE) {
            self.lyric_cursor = None;
        }
        if self.import_job.is_none() && self.folder_checked.is_some_and(|t| t.elapsed() >= Duration::from_secs(60)) {
            self.folder_checked = None;
            let (dir, jobs) = (crate::config::get().music_path(), self.jobs.clone());
            self.rt.spawn_blocking(move || {
                let _ = jobs.send(Job::FolderLooked(crate::library::has_changed(&dir)));
            });
        }
        if self.theme_checked.elapsed() >= Duration::from_secs(3) {
            self.theme_checked = Instant::now();
            // (The window may be open too.)
            if crate::persist::look_again() {
                self.rebuild_nav();
                self.refresh_items();
            }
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
            Nav::Groups(Group::Mix),
            Nav::Liked,
            Nav::Recent,
            Nav::MostPlayed,
            Nav::Queue,
        ];
        if !crate::config::get().mixes {
            self.nav.retain(|n| *n != Nav::Groups(Group::Mix));
        }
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
            if nav == Nav::Groups(Group::Mix) {
                self.mixes = crate::mixes::of(self.library());
            }
            self.nav_cursor = idx;
            self.source = Source::Nav(nav);
            self.query.clear();
            self.searching = false;
            self.cursor = 0;
            self.refresh_items();
        }
    }

    pub fn show_twice(&mut self) {
        self.modal = None;
        self.source = Source::Twice;
        self.query.clear();
        self.searching = false;
        self.cursor = 0;
        self.pane = Pane::List;
        self.refresh_items();
        if self.items.len() == 0 {
            self.select_nav(self.nav_cursor);
            self.info("Every song is there only once");
        }
    }

    fn group_key(t: &Song, g: Group) -> &str {
        match g {
            Group::Artist => &t.artist,
            Group::Album => &t.album,
            Group::Genre => &t.genre,
            Group::Mix => "",
        }
    }

    /// The songs of an artist, album or genre.
    pub fn songs_of(&self, g: Group, name: &str) -> Vec<&Song> {
        if g == Group::Mix {
            return self.mixes.iter().filter(|m| m.name == name).flat_map(|m| &m.songs).map(|s| &**s).collect();
        }
        self.library().iter().map(|t| &**t).filter(|t| same_name(Self::group_key(t, g), name)).collect()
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

    /// The songs without those that are only played from YouTube.
    pub fn library(&self) -> &[SongRef] {
        &self.tracks[..self.tracks.len() - self.guests]
    }

    pub fn begin_search(&mut self) {
        self.searching = true;
        self.make_index();
    }

    /// Gets names and lyrics ready to be searched.
    fn make_index(&mut self) {
        if !std::mem::replace(&mut self.indexed, true) {
            let (songs, jobs) = (self.library().to_vec(), self.jobs.clone());
            self.rt.spawn(async move {
                let _ = jobs.send(Job::Indexed(Index::build(songs).await));
            });
        }
    }

    /// Recomputes the middle list from `source` and the search text.
    pub fn refresh_items(&mut self) {
        let q = self.query.text.trim().to_string();
        let all: Vec<usize> = (0..self.library().len()).collect();
        // Best first; songs with the words only in their lyrics come last.
        let found: Vec<usize> = if q.is_empty() {
            all.clone()
        } else {
            let counts = crate::persist::get(|db| db.play_counts.clone());
            let found = self.index.find(self.library(), &q, Field::All, |p| counts.get(p).copied().unwrap_or(0));
            let place: HashMap<&Path, usize> = self.library().iter().enumerate().map(|(i, s)| (s.path(), i)).collect();
            let mut seen = HashSet::new();
            found.songs.iter().chain(found.lines.iter().map(|(s, _)| s)).filter_map(|s| place.get(s.path()).copied()).filter(|i| seen.insert(*i)).collect()
        };
        let is_found: HashSet<usize> = found.iter().copied().collect();
        let matches = |i: &usize| is_found.contains(i);
        self.items = match &self.source {
            Source::Nav(Nav::Songs) if !q.is_empty() => Items::Tracks(found),
            Source::Nav(Nav::Songs) => Items::Tracks(self.library_order(all)),
            Source::Nav(Nav::Groups(Group::Mix)) => {
                let words = q.to_lowercase();
                Items::Groups(Group::Mix, self.mixes.iter().filter(|m| m.name.to_lowercase().contains(&words)).map(|m| (m.name.clone(), m.songs.len())).collect())
            }
            Source::Group(Group::Mix, name) => {
                let paths: Vec<PathBuf> = self.songs_of(Group::Mix, name).iter().map(|s| s.path.clone()).collect();
                Items::Tracks(self.by_paths(&paths).into_iter().filter(matches).collect())
            }
            Source::Nav(Nav::Groups(g)) => {
                let g = *g;
                // "MYTH & ROID" and "Myth & Roid" are one artist.
                let mut found: HashMap<String, (String, usize)> = HashMap::new();
                for name in self.library().iter().map(|t| Self::group_key(t, g)) {
                    found.entry(name.to_lowercase()).or_insert_with(|| (name.to_string(), 0)).1 += 1;
                }
                let meant = self.index.meant(&q);
                let mut groups: Vec<(String, usize)> = found.into_iter().filter(|(key, _)| q.is_empty() || key.contains(&q.to_lowercase()) || meant(key)).map(|(_, group)| group).collect();
                groups.sort_by_key(|(name, _)| name.to_lowercase());
                Items::Groups(g, groups)
            }
            Source::Group(g, name) => {
                let (g, name) = (*g, name.to_lowercase());
                Items::Tracks(self.library_order(
                    all.into_iter().filter(|&i| Self::group_key(&self.tracks[i], g).to_lowercase() == name && matches(&i)).collect(),
                ))
            }
            Source::Twice => {
                let paths: Vec<PathBuf> = playlist_io::twice(self.library()).iter().map(|s| s.path.clone()).collect();
                Items::Tracks(self.by_paths(&paths).into_iter().filter(matches).collect())
            }
            Source::Nav(Nav::Liked) => {
                let liked = crate::persist::get(|db| db.favorites.clone());
                Items::Tracks(self.library_order(
                    all.into_iter().filter(|&i| liked.contains(&self.tracks[i].path) && matches(&i)).collect(),
                ))
            }
            Source::Nav(Nav::Recent) => {
                let paths: Vec<PathBuf> = crate::persist::get(|db| db.recently_played.iter().map(|(p, _)| p.clone()).collect());
                Items::Tracks(self.by_paths(&paths).into_iter().filter(matches).collect())
            }
            Source::Nav(Nav::MostPlayed) => {
                let counts = crate::persist::get(|db| db.play_counts.clone());
                let mut idx: Vec<usize> = all
                    .into_iter()
                    .filter(|&i| counts.get(&self.tracks[i].path).copied().unwrap_or(0) > 0 && matches(&i))
                    .collect();
                idx.sort_by_key(|&i| std::cmp::Reverse(counts.get(&self.tracks[i].path).copied().unwrap_or(0)));
                idx.truncate(100);
                Items::Tracks(idx)
            }
            Source::Nav(Nav::Queue) => {
                let paths: Vec<PathBuf> = self.queue.songs.iter().skip(self.queue.pos).map(|s| s.path.clone()).collect();
                Items::Tracks(self.by_paths(&paths))
            }
            Source::Nav(Nav::Playlist(name)) => {
                let paths = crate::persist::get(|db| db.playlists.get(name).cloned().unwrap_or_default());
                Items::Tracks(self.by_paths(&paths).into_iter().filter(matches).collect())
            }
        };
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
    }

    pub fn list_title(&self) -> String {
        match &self.source {
            Source::Nav(n) => n.label(),
            Source::Group(g, name) => format!("{} › {}", g.plural(), if name.is_empty() { "(none)" } else { name }),
            Source::Twice => "Songs you have twice".into(),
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
            Items::Tracks(_) if self.source == Source::Nav(Nav::Queue) => {
                if self.cursor > 0 && self.queue.pos + self.cursor < self.queue.songs.len() {
                    self.start(self.queue.pos + self.cursor);
                    self.cursor = 0;
                }
            }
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

    fn on_scanned(&mut self, tracks: Vec<SongRef>, why: Rescan) {
        let new = tracks.len().saturating_sub(self.library().len());
        // Keep the playing song, the queue and the selection by path.
        let current = self.current.and_then(|i| self.tracks.get(i)).map(|t| t.path.clone());
        let guests = self.tracks.split_off(self.tracks.len() - self.guests);
        self.tracks = tracks;
        self.tracks.retain(|s| !stream::is_guest(&s.path));
        self.indexed = false;
        // Songs from YouTube stay as long as they are in the queue, or
        // become the library's own if they are in it now.
        let ids: HashSet<&str> = self.tracks.iter().filter_map(|t| t.yt_id.as_deref()).collect();
        let guests: Vec<SongRef> = guests.into_iter().filter(|g| self.queue.songs.iter().any(|s| s.path == g.path) && !g.yt_id.as_deref().is_some_and(|id| ids.contains(id))).collect();
        self.guests = guests.len();
        self.tracks.extend(guests);
        self.renew_queue();
        self.current = current.and_then(|p| self.place_of(&p));
        playlist_io::fill(self.library());
        self.refresh_items();
        self.tell_library();
        match why {
            Rescan::Manual => {
                let n = self.tracks.len();
                self.info(format!("Library rescanned: {n} songs"));
            }
            Rescan::Noticed if new > 0 => self.info(format!("{new} new {} in your music folder", if new == 1 { "song" } else { "songs" })),
            Rescan::AfterDownload | Rescan::AfterDelete | Rescan::Noticed => {}
            Rescan::AfterImport => self.finish_import(),
        }
        self.look_up_albums();
    }

    /// Has the music catalogue asked about songs with no known album or
    /// genre, a few at a time so that they show up soon.
    fn look_up_albums(&mut self) {
        let some: Vec<_> = self.library().iter().filter_map(|t| t.ask.clone()).take(8).collect();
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
            *t = Arc::new(Song::new(t.track.clone(), clean));
        }
        self.renew_queue();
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
        self.tell_library();
    }

    // ── Playback ─────────────────────────────────────────────────────────────

    fn play_from(&mut self, songs: Vec<usize>, pos: usize) {
        let from = songs.get(pos).and_then(|i| self.tracks.get(*i)).cloned();
        let from = from.as_ref().map(|s| s.path.as_path());
        // Unwanted songs are heard only when they are picked themselves.
        let songs = songs.iter().map(|&i| self.tracks[i].clone()).filter(|s| from == Some(&s.path) || !is_unwanted(s)).collect();
        self.queue.fill(songs, from);
        self.queue.save();
        self.start(self.queue.pos);
    }

    /// Starts a song of the queue from its beginning, on the current output.
    fn start(&mut self, pos: usize) {
        self.queue.go_to(pos);
        let Some(path) = self.queue.current().map(|t| t.path.clone()) else { return };
        // What isn't wanted any more needn't be fetched.
        let coming = self.coming.as_ref().map(|s| s.path.clone());
        self.fetching.retain(|p, handle| match handle {
            Some(_) if *p == path || Some(p) == coming.as_ref() => true,
            Some(handle) => {
                handle.abort();
                false
            }
            None => false,
        });
        if !stream::is_here(&path) {
            self.stop();
            self.waiting = true;
            self.current = self.place_of(&path);
            if let Some(song) = self.queue.current().cloned() {
                self.info(format!("“{}” is on its way from YouTube…", song.title));
                self.duration = song.duration;
                self.publish_track_mpris(&song, None);
                self.fetch(song);
            }
            return;
        }
        self.waiting = false;
        self.start_bookkeeping();
        match self.output {
            Output::Laptop => self.player.send(AudioCommand::Play(path)),
            Output::Phone => {
                if let Some(phone) = &self.phone {
                    phone.command(crate::phone::Cmd::Load { at: 0.0, play: true });
                }
            }
        }
    }

    /// Has a song brought from YouTube, to be played.
    fn fetch(&mut self, song: SongRef) {
        let path = song.path.clone();
        if self.fetching.contains_key(&path) {
            return;
        }
        let (jobs, done) = (self.jobs.clone(), path.clone());
        let task = self.rt.spawn(async move {
            let _ = jobs.send(Job::Fetched(done, stream::fetch(song).await));
        });
        self.fetching.insert(path, Some(task.abort_handle()));
    }

    /// Songs that aren't in the library, as far as they are new.
    fn add_guests(&mut self, songs: &[SongRef]) -> Vec<usize> {
        let places = songs
            .iter()
            .map(|s| {
                self.place_of(&s.path).unwrap_or_else(|| {
                    self.tracks.push(s.clone());
                    self.guests += 1;
                    self.tracks.len() - 1
                })
            })
            .collect();
        self.tell_library();
        places
    }

    /// Plays one song, wherever it has to come from.
    fn play_song(&mut self, song: SongRef) {
        if self.state == PlaybackState::Playing && !stream::is_here(&song.path) {
            self.info(format!("“{}” starts in a few seconds", song.title));
            self.fetching.retain(|_, handle| handle.is_some());
            self.coming = Some(song.clone());
            return self.fetch(song);
        }
        let songs = self.add_guests(&[song]);
        self.play_from(songs, 0);
    }

    /// Plays the selected YouTube result without adding it to the library.
    pub fn youtube_play(&mut self) {
        if self.find_wanted(false) {
            return;
        }
        let Some(Modal::YouTube(d)) = &self.modal else { return };
        let Some(r) = d.results.get(d.cursor) else { return };
        match stream::songs(std::slice::from_ref(r), self.library()).pop() {
            Some(song) if d.release => {
                let songs = stream::songs(&d.results, self.library());
                let at = songs.iter().position(|s| s.path == song.path).unwrap_or(0);
                let songs = self.add_guests(&songs);
                self.play_from(songs, at);
            }
            Some(song) => self.play_song(song),
            None => self.error("That's too long to be a song"),
        }
    }

    pub fn show_listening(&mut self, period: crate::history::Period) {
        self.modal = Some(Modal::Listening(period, crate::history::figures(period, &self.tracks)));
    }

    /// Plays songs that go with the selected or the playing one.
    pub fn radio(&mut self) {
        let Some(song) = self.selected_track().or(self.current).map(|i| self.tracks[i].clone()) else { return self.info("Select a song first") };
        if song.yt_id.is_none() {
            return self.info("Only songs from YouTube have songs that go with them");
        }
        self.info(format!("Looking for songs that go with “{}”…", song.title));
        self.look_for_more(song, true);
    }

    fn look_for_more(&mut self, song: SongRef, now: bool) {
        let (library, jobs) = (self.library().to_vec(), self.jobs.clone());
        self.rt.spawn(async move {
            let _ = jobs.send(Job::Radio(stream::radio(song, library).await, now));
        });
    }

    /// The queue as it was when the player was closed, ready to go on.
    fn carry_on(&mut self) {
        let by_path: HashMap<&Path, &SongRef> = self.tracks.iter().map(|s| (s.path.as_path(), s)).collect();
        let Some(at) = self.queue.load(|p| by_path.get(p).copied().cloned().or_else(|| stream::remember(p))) else { return };
        let guests: Vec<SongRef> = self.queue.songs.iter().filter(|s| stream::is_guest(&s.path)).cloned().collect();
        self.add_guests(&guests);
        let Some(song) = self.queue.current().cloned() else { return };
        if !stream::is_here(&song.path) {
            self.current = self.place_of(&song.path);
            return;
        }
        self.player.send(AudioCommand::Load(song.path.clone(), at));
        self.listening.begin(&song, false);
        self.current = self.place_of(&song.path);
        (self.position, self.duration, self.state) = (at, song.duration, PlaybackState::Paused);
        self.lyrics_offset = crate::persist::lyrics_offset(&song.path);
        self.ensure_lyrics();
        self.load_cover(&song.path);
        self.send_mpris(MprisUpdate::Shuffle(self.queue.shuffle));
        self.send_mpris(MprisUpdate::Loop(self.loop_status()));
        self.publish_track_mpris(&song, None);
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Paused));
    }

    /// Once per frame: the position, what the sound engine should know, and
    /// what was listened to.
    fn keep_time(&mut self) {
        if self.output == Output::Laptop && self.state != PlaybackState::Stopped {
            let clock = &self.player.clock;
            self.position = clock.position();
            if clock.duration() > Duration::ZERO {
                self.duration = clock.duration();
            }
        }
        if let Some(order) = self.queue.news(self.sleep == Some(Sleep::EndOfSong)) {
            self.player.send(order);
        }
        // The next one, if it still has to come from YouTube.
        let next = self.queue.after(true).filter(|_| self.state == PlaybackState::Playing).and_then(|i| self.queue.songs.get(i));
        if let Some(next) = next.filter(|s| !self.fetching.contains_key(&s.path) && !stream::is_here(&s.path)).cloned() {
            self.fetch(next);
        }
        if let Some(song) = self.listening.just_counted() {
            if !stream::is_guest(&song.path) {
                crate::persist::increment_play_count(song.path.clone());
            }
            self.failed = 0;
        }
        if self.state == PlaybackState::Playing && self.kept.elapsed() > Duration::from_secs(5) {
            self.kept = Instant::now();
            self.queue.save_place(self.position);
        }
        if let Some(Sleep::At(at)) = self.sleep.filter(|_| self.state == PlaybackState::Playing) {
            match self.output {
                Output::Laptop if Instant::now() + SLEEPY >= at && !self.fading => {
                    self.fading = true;
                    self.player.send(AudioCommand::FadeOut(SLEEPY));
                }
                Output::Phone if Instant::now() >= at => {
                    self.sleep = None;
                    self.pause();
                }
                _ => {}
            }
        }
    }

    fn set_state(&mut self, state: PlaybackState) {
        self.listening.set_playing(state == PlaybackState::Playing);
        self.state = state;
    }

    fn place_of(&self, path: &Path) -> Option<usize> {
        self.tracks.iter().position(|t| t.path == path)
    }

    /// The queue's songs as they are named now.
    fn renew_queue(&mut self) {
        let by_path: HashMap<&Path, &SongRef> = self.tracks.iter().map(|s| (s.path.as_path(), s)).collect();
        // (Songs from YouTube that are in the library now become its own.)
        let own = &self.tracks[..self.tracks.len() - self.guests];
        let by_id: HashMap<&str, &SongRef> = own.iter().filter_map(|s| Some((s.yt_id.as_deref()?, s))).collect();
        self.queue.renew(|p| by_id.get(stream::id_of(p).unwrap_or_default()).or_else(|| by_path.get(p)).copied().cloned());
    }

    fn queue_changed(&mut self) {
        self.queue.save();
        self.queue.save_place(self.position);
        if self.source == Source::Nav(Nav::Queue) {
            self.refresh_items();
        }
    }

    fn loop_status(&self) -> LoopStatus {
        match self.queue.repeat {
            Repeat::Off => LoopStatus::None,
            Repeat::All => LoopStatus::Playlist,
            Repeat::One => LoopStatus::Track,
        }
    }

    /// The song that follows the current one at its end, if any.
    pub fn up_next(&self) -> Option<&SongRef> {
        self.queue.after(true).filter(|_| self.sleep != Some(Sleep::EndOfSong)).and_then(|i| self.queue.songs.get(i))
    }

    pub fn next(&mut self) {
        match self.queue.after(false) {
            Some(i) => self.start(i),
            None => self.play_selected_or_resume(),
        }
    }

    pub fn previous(&mut self) {
        match self.queue.before() {
            Some(i) if self.position <= Duration::from_secs(3) && self.queue.songs.len() > 1 => self.start(i),
            _ => self.seek_to(Duration::ZERO),
        }
    }

    fn on_track_ended(&mut self) {
        let sleeps = self.sleep.take_if(|s| *s == Sleep::EndOfSong).is_some();
        match self.queue.after(true).filter(|_| !sleeps) {
            Some(i) => self.start(i),
            None => self.stop(),
        }
    }

    /// Puts the selected song into the queue: right after this one, or last.
    pub fn enqueue(&mut self, next: bool) {
        let Some(song) = self.selected_track().map(|i| self.tracks[i].clone()) else { return self.info("Select a song first") };
        let title = song.title.clone();
        if next {
            self.queue.play_next(vec![song]);
        } else {
            self.queue.add(vec![song]);
        }
        self.queue_changed();
        self.info(if next { format!("“{title}” plays next") } else { format!("“{title}” added to the queue") });
    }

    /// Moves what is selected up or down: a playlist, or a song of one or of
    /// what plays next.
    pub fn move_selected(&mut self, by: isize) {
        if self.pane == Pane::Nav {
            let to = self.nav_cursor as isize + by;
            if let (Some(Nav::Playlist(name)), Some(Nav::Playlist(there))) = (self.nav.get(self.nav_cursor), self.nav.get(to.max(0) as usize)) {
                crate::persist::move_playlist(name, there);
                self.rebuild_nav();
            }
            return;
        }
        let (Some(name), true) = (self.current_playlist(), self.query.text.is_empty()) else { return self.move_in_queue(by) };
        let to = self.cursor as isize + by;
        let Items::Tracks(songs) = &self.items else { return };
        if let (Some(&song), Some(&there)) = (songs.get(self.cursor), songs.get(to.max(0) as usize).filter(|_| to >= 0)) {
            let (song, there) = (self.tracks[song].path.clone(), self.tracks[there].path.clone());
            crate::persist::move_in_playlist(&name, &[song], &there, by > 0);
            self.refresh_items();
            self.cursor = to as usize;
        }
    }

    fn move_in_queue(&mut self, by: isize) {
        let (from, to) = (self.cursor, self.cursor as isize + by);
        if self.source == Source::Nav(Nav::Queue) && from > 0 && to > 0 && (to as usize) < self.items.len() {
            self.queue.move_to(self.queue.pos + from, self.queue.pos + to as usize);
            self.cursor = to as usize;
            self.queue_changed();
        }
    }

    pub fn remove_from_queue(&mut self) {
        if self.source == Source::Nav(Nav::Queue) && self.cursor > 0 {
            self.queue.remove(self.queue.pos + self.cursor);
            self.queue_changed();
        }
    }

    /// The selected song isn't to be played any more, or again.
    pub fn toggle_unwanted(&mut self) {
        let Some(song) = self.selected_track().or(self.current).map(|i| self.tracks[i].clone()) else { return };
        let on = !is_unwanted(&song);
        let title = &song.title;
        self.info(if on { format!("“{title}” won't be played any more, unless you pick it") } else { format!("“{title}” is played again") });
        self.set_unwanted(&song, on);
    }

    fn set_unwanted(&mut self, song: &Song, on: bool) {
        crate::queue::set_unwanted(std::slice::from_ref(&song.path), (!on).then_some(song.artist.as_str()), on);
        if on {
            let playing = self.current_track().map(|t| t.path.clone());
            self.queue.forget(|s| s.path == song.path && Some(&s.path) != playing.as_ref());
            self.queue_changed();
            if playing.as_ref() == Some(&song.path) && self.state == PlaybackState::Playing {
                self.next();
            }
        }
    }

    /// The next choice of the sleep timer.
    pub fn turn_sleep(&mut self) {
        let left = |at: Instant| at.saturating_duration_since(Instant::now()).as_secs() / 60;
        let next = match self.sleep {
            None => Some(15),
            Some(Sleep::At(at)) => [30, 45, 60, 90].into_iter().find(|m| *m > left(at) + 1),
            Some(Sleep::EndOfSong) => None,
        };
        let was_minutes = matches!(self.sleep, Some(Sleep::At(_)));
        self.sleep = match next {
            Some(m) => Some(Sleep::At(Instant::now() + Duration::from_secs(m * 60))),
            None if was_minutes => Some(Sleep::EndOfSong),
            None => None,
        };
        if std::mem::take(&mut self.fading) && self.state == PlaybackState::Playing {
            self.player.send(AudioCommand::Resume);
        }
        self.info(match self.sleep {
            None => "Sleep timer off".to_string(),
            Some(Sleep::EndOfSong) => "The music stops after this song".into(),
            Some(Sleep::At(at)) => format!("The music stops in {} minutes", left(at) + 1),
        });
    }

    pub fn stop(&mut self) {
        self.player.send(AudioCommand::Stop);
        if let Some(phone) = &self.phone {
            phone.command(crate::phone::Cmd::Pause);
        }
        self.state = PlaybackState::Stopped;
        self.waiting = false;
        self.listening.end();
        self.position = Duration::ZERO;
        self.queue.save_place(Duration::ZERO);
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
            PlaybackState::Stopped if self.waiting => {
                self.waiting = false;
                self.info("Stopped");
            }
            PlaybackState::Stopped if self.queue.current().is_some() => self.start(self.queue.pos),
            PlaybackState::Stopped => self.play_selected_or_resume(),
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
        self.set_state(PlaybackState::Paused);
        self.queue.save_place(self.position);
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
        self.set_state(PlaybackState::Playing);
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
        self.queue.set_shuffle(!self.queue.shuffle);
        self.queue_changed();
        self.send_mpris(MprisUpdate::Shuffle(self.queue.shuffle));
        self.info(if self.queue.shuffle { "Shuffle on" } else { "Shuffle off" });
    }

    pub fn toggle_repeat(&mut self) {
        self.queue.repeat = self.queue.repeat.turn();
        self.queue_changed();
        self.send_mpris(MprisUpdate::Loop(self.loop_status()));
        self.info(match self.queue.repeat {
            Repeat::Off => "Repeat off",
            Repeat::All => "Repeating all songs",
            Repeat::One => "Repeating this song",
        });
    }

    pub fn toggle_like(&mut self) {
        let Some(idx) = self.selected_track().or(self.current) else { return };
        let path = self.tracks[idx].path.clone();
        let liked = crate::persist::toggle_favorite(path);
        Arc::make_mut(&mut self.tracks[idx]).track.liked = liked;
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
            AudioEvent::Advanced(path) => match self.queue.after(true).filter(|i| self.queue.songs[*i].path == path) {
                Some(i) => {
                    self.queue.go_to(i);
                    self.start_bookkeeping();
                }
                // (The queue changed at the last moment.)
                None => self.on_track_ended(),
            },
            AudioEvent::TrackEnded => self.on_track_ended(),
            AudioEvent::Failed(e) => {
                let title = self.current_track().map(|t| t.title.clone()).unwrap_or_default();
                self.error(format!("Can't play “{title}”: {e}"));
                // On to the next, unless none of them can be played.
                self.failed += 1;
                let on = self.failed < self.queue.songs.len() && self.queue.repeat != Repeat::One;
                if on && !crate::youtube::is_shut(&e) {
                    self.on_track_ended();
                } else if let Some(i) = self.queue.next_here().filter(|_| on) {
                    self.start(i);
                } else {
                    self.failed = 0;
                    self.stop();
                }
            }
            AudioEvent::Silent => {
                if self.state == PlaybackState::Playing && matches!(self.sleep, Some(Sleep::At(_))) {
                    self.sleep = None;
                    self.fading = false;
                    self.pause();
                }
            }
            AudioEvent::Error(e) => self.error(format!("There is no sound: {e}")),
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
        self.send_mpris(MprisUpdate::Shuffle(self.queue.shuffle));
        self.send_mpris(MprisUpdate::Loop(self.loop_status()));
        self.send_mpris(MprisUpdate::Status(PlaybackStatus::Stopped));
    }

    fn publish_track_mpris(&self, track: &Song, art_url: Option<String>) {
        crate::discord::now(track);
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
            MprisCommand::SeekTo(to) => self.seek_to(to),
            MprisCommand::SeekBy(secs) => self.seek_by(secs as f64),
            MprisCommand::Volume(v) => self.volume_by(v - self.volume),
            MprisCommand::Shuffle(on) => {
                if on != self.queue.shuffle {
                    self.toggle_shuffle();
                }
            }
            MprisCommand::Loop(l) => {
                self.queue.repeat = match l {
                    LoopStatus::None => Repeat::Off,
                    LoopStatus::Track => Repeat::One,
                    LoopStatus::Playlist => Repeat::All,
                };
                self.queue_changed();
                self.send_mpris(MprisUpdate::Loop(l));
            }
            MprisCommand::Raise => {}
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
        self.video_retries = 0;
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
                Some(id) => {
                    crate::video::forget(&id);
                    self.video_retries += 1;
                    if self.video_retries < crate::video::TRIES {
                        self.look_up_video();
                    } else {
                        self.video = Video::Missing(e);
                    }
                }
                None => self.video = Video::Missing(e),
            }
        }
        wait.map_or(calm, |w| w.min(calm))
    }

    // ── Lyrics ───────────────────────────────────────────────────────────────

    pub fn current_track(&self) -> Option<&Song> {
        self.current.and_then(|i| self.tracks.get(i)).map(|t| &**t)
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

    /// Opens the dialog to choose the playing song's lyrics.
    pub fn open_other_lyrics(&mut self) {
        let Some((song, title)) = self.current_track().map(|t| (Query::from(&t.track), t.title.clone())) else { return self.info("Play a song first") };
        let input = Input::new(crate::lyrics::search_words(&song));
        self.modal = Some(Modal::Lyrics(LyricsDialog { song, title, input, found: Vec::new(), cursor: 0, typing: true, message: "", asked: String::new() }));
        if crate::config::get().lyrics_online {
            self.search_lyrics();
        }
    }

    pub fn search_lyrics(&mut self) {
        let Some(Modal::Lyrics(d)) = &mut self.modal else { return };
        if d.input.text.trim().is_empty() {
            return;
        }
        (d.found, d.cursor, d.message, d.asked) = (Vec::new(), 0, "Looking…", d.input.text.clone());
        let (song, words, jobs) = (d.song.clone(), d.input.text.clone(), self.jobs.clone());
        self.rt.spawn(async move {
            let _ = jobs.send(Job::LyricsFound(words.clone(), crate::lyrics::offers_for(song, words).await));
        });
    }

    pub fn choose_lyrics(&mut self) {
        let Some(Modal::Lyrics(d)) = &self.modal else { return };
        let Some(offer) = d.found.get(d.cursor) else { return };
        crate::lyrics::choose(&d.song.path, offer);
        self.took_lyrics();
    }

    pub fn paste_lyrics(&mut self, text: &str) {
        let Some(Modal::Lyrics(d)) = &self.modal else { return };
        if crate::lyrics::choose_text(&d.song.path, text) {
            self.took_lyrics();
        } else {
            self.error("That doesn't look like lyrics");
        }
    }

    fn took_lyrics(&mut self) {
        let Some(Modal::Lyrics(d)) = self.modal.take() else { return };
        // (The others were timed differently.)
        crate::persist::set_lyrics_offset(d.song.path.clone(), 0.0);
        if self.current_track().is_some_and(|t| t.path == d.song.path) {
            self.lyrics_offset = 0.0;
        }
        self.read_lyrics_again(&d.song.path);
        self.info(format!("“{}” has these lyrics from now on", d.title));
    }

    /// Forgets the lyrics that were chosen, and finds some by itself again.
    pub fn usual_lyrics(&mut self) {
        let Some(Modal::Lyrics(d)) = self.modal.take() else { return };
        crate::lyrics::look_again(&d.song.path);
        self.read_lyrics_again(&d.song.path);
        self.info("Looking for its lyrics again");
    }

    fn read_lyrics_again(&mut self, path: &Path) {
        self.book.forget(path);
        self.lyrics_rev += 1;
        self.ensure_lyrics();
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
            Job::LyricsFound(words, found) => {
                let Some(Modal::Lyrics(d)) = self.modal.as_mut().filter(|m| matches!(m, Modal::Lyrics(d) if d.asked == words)) else { return };
                match found {
                    Ok(found) if found.is_empty() => d.message = "Nothing for these words. Try the title alone, or its name in its own language. Lyrics copied elsewhere can be pasted here.",
                    Ok(found) => (d.found, d.typing, d.message) = (found, false, ""),
                    Err(e) => {
                        d.message = "They couldn't be looked for.";
                        self.error(e);
                    }
                }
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
                if let Some(next) = self.up_next().and_then(|s| s.yt_id.clone()) {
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
            Job::Outputs(all) => self.outputs = all,
            Job::Indexed(index) => {
                self.index = Arc::new(index);
                if let Some(phone) = &self.phone {
                    phone.set_index(self.index.clone());
                }
                self.refresh_items();
            }
            Job::Fetched(path, result) => {
                let awaited = self.waiting && self.queue.current().is_some_and(|s| s.path == path);
                self.fetching.insert(path.clone(), None);
                let coming = self.coming.take_if(|s| s.path == path);
                match (result, coming) {
                    (Ok(()), coming) => {
                        self.fetching.remove(&path);
                        match coming {
                            Some(song) => self.play_song(song),
                            None if awaited => self.start(self.queue.pos),
                            None => {}
                        }
                    }
                    (Err(e), Some(_)) => self.error(format!("It can't be played: {e}")),
                    (Err(e), None) if awaited => self.on_audio(AudioEvent::Failed(e)),
                    // It is tried again when its turn comes.
                    (Err(_), None) => {}
                }
            }
            Job::Radio(Ok(songs), now) => {
                let playing = self.current_track().map(|t| t.path.clone());
                if now && (self.state != PlaybackState::Playing || playing.as_ref() != songs.first().map(|s| &s.path)) {
                    let songs = self.add_guests(&songs);
                    return self.play_from(songs, 0);
                }
                // The song goes on, others follow.
                if now {
                    self.queue.clear_rest();
                }
                let songs: Vec<SongRef> = songs.into_iter().filter(|s| !is_unwanted(s) && !self.queue.songs.iter().any(|q| q.path == s.path)).collect();
                self.add_guests(&songs);
                self.info(format!("{} songs up next", songs.len()));
                self.queue.add(songs);
                self.queue_changed();
            }
            Job::Radio(Err(e), now) => {
                if now {
                    self.error(format!("Couldn't find any: {e}"));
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
            Job::WantedFound(name, row, keep, found) => self.wanted_found(name, row, keep, found),
            Job::Newer(n) => {
                self.info(format!("Version {} is out: {}", n.version, n.link));
                self.status.until = Some(Instant::now() + Duration::from_secs(20));
            }
            Job::Releases(of, found) => {
                let library = self.library().to_vec();
                if let Some(Modal::Releases(l)) = self.modal.as_mut().filter(|m| matches!(m, Modal::Releases(l) if l.of == of)) {
                    match found {
                        Ok(all) if all.is_empty() => l.message = "Apple's music catalogue has nothing of theirs.".into(),
                        Ok(all) => l.all = all.into_iter().map(|r| (r.clone(), r.is_in(&library))).collect(),
                        Err(e) => l.message = format!("Couldn't ask the music catalogue: {e}"),
                    }
                }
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
            Job::ToolsHere(done) => {
                self.getting_tools = false;
                if let Some(Modal::YouTube(d)) = &mut self.modal {
                    d.message = None;
                }
                match done {
                    Ok(()) => self.info("Ready: songs from YouTube work now"),
                    Err(e) => self.error(e),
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
                        // The others wait in the playlist.
                        Err(e) if crate::youtube::is_shut(&e) => {
                            job.failed += 1 + job.pending.len();
                            job.pending.clear();
                            job.why = format!(": {e}");
                        }
                        Err(_) => job.failed += 1,
                    }
                }
                self.import_next();
            }
            Job::Scanned(tracks, why) => self.on_scanned(tracks, why),
            Job::FolderLooked(changed) => {
                self.folder_checked = Some(Instant::now());
                if changed {
                    self.rescan(Rescan::Noticed);
                }
            }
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
        let size = crate::tools::size(&crate::tools::missing()).unwrap_or(0);
        let message = crate::youtube::preflight().map(|e| format!("{e}. Press Enter to fetch what is missing from its makers (about {size} MB)."));
        self.modal = Some(Modal::YouTube(YtDialog {
            input: Input::default(),
            results: Vec::new(),
            cursor: 0,
            typing: true,
            searching: false,
            search_id: 0,
            message,
            downloading: HashSet::new(),
            saved: HashSet::new(),
            list_title: None,
            release: false,
            wanted: None,
            preview: None,
        }));
    }

    /// Everything the selected artist, or the one of the selected or playing
    /// song, brought out.
    pub fn open_releases(&mut self) {
        let artist = match &self.items {
            Items::Groups(Group::Artist, all) => all.get(self.cursor).map(|(name, _)| name.clone()),
            _ => self.selected_track().or(self.current).map(|i| self.tracks[i].artist.clone()),
        };
        let Some(artist) = artist.filter(|a| !a.is_empty()) else { return self.info("Select an artist or a song first") };
        let songs = self.library().iter().filter(|s| crate::library::models::same_name(&s.artist, &artist)).cloned().collect();
        self.modal = Some(Modal::Releases(ReleaseList { of: artist.clone(), all: Vec::new(), cursor: 0, message: "Looking for them…".into() }));
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let found = crate::releases::of(artist.clone(), songs).await;
            let _ = jobs.send(Job::Releases(artist, found));
        });
    }

    /// Opens the selected release: its songs, as YouTube has them.
    pub fn open_release(&mut self) {
        let Some(Modal::Releases(l)) = &self.modal else { return };
        let Some((r, _)) = l.all.get(l.cursor).cloned() else { return };
        if !r.is_out() {
            return self.info(format!("It comes out on {}", r.full_date()));
        }
        self.open_youtube();
        self.yt_search_seq += 1;
        let id = self.yt_search_seq;
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        if d.message.is_some() {
            return;
        }
        (d.input, d.typing, d.searching, d.search_id, d.release) = (Input::new(format!("{} {}", r.artist, r.name)), false, true, id, true);
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let _ = jobs.send(Job::YtResults(id, crate::releases::on_youtube(&r).await));
        });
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
        let rows: Vec<Row> =
            d.results.iter().map(|r| Row { id: r.id.clone(), title: r.title.clone(), artist: r.uploader.clone(), ..Default::default() }).collect();
        self.modal = None;
        self.begin_import(stem, rows, move |r| links.get(&r.id).cloned().unwrap_or_default());
    }

    pub fn youtube_search(&mut self) {
        self.yt_search_seq += 1;
        let id = self.yt_search_seq;
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        if crate::youtube::preflight().is_some() {
            if !std::mem::replace(&mut self.getting_tools, true) {
                d.message = Some("Fetching…".into());
                let jobs = self.jobs.clone();
                self.rt.spawn(async move {
                    let _ = jobs.send(Job::ToolsHere(crate::tools::fetch().await));
                });
            }
            return;
        }
        let query = d.input.text.trim().to_string();
        if query.is_empty() {
            d.message = Some("Type something to search for".into());
            return;
        }
        d.searching = true;
        d.search_id = id;
        d.message = None;
        (d.release, d.wanted) = (false, None);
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

    /// Songs of the opened playlist that the library doesn't have.
    pub fn open_wanted(&mut self) {
        let name = self.current_playlist().unwrap_or_default();
        let rows = crate::persist::get(|db| db.wanted.get(&name).cloned()).unwrap_or_default();
        if rows.is_empty() {
            return self.info("This lists the songs of a playlist from elsewhere that you don't have yet");
        }
        self.open_youtube();
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        if d.message.is_some() {
            return;
        }
        d.message = Some(format!("Songs of “{name}” that aren't in your music yet"));
        (d.typing, d.results) = (false, rows.iter().map(as_result).collect());
        d.wanted = Some((name, rows));
        self.youtube_preview();
    }

    /// Finds out which video the selected song is, if that isn't known.
    fn find_wanted(&mut self, keep: bool) -> bool {
        let Some(Modal::YouTube(d)) = &mut self.modal else { return false };
        let Some((name, row)) = d.wanted.as_ref().and_then(|(name, rows)| Some((name.clone(), rows.get(d.cursor)?.clone()))) else { return false };
        if !row.id.is_empty() {
            return false;
        }
        d.message = Some(format!("Looking for “{}” on YouTube…", row.title));
        let jobs = self.jobs.clone();
        self.rt.spawn(async move {
            let found = stream::find(row.clone()).await;
            let _ = jobs.send(Job::WantedFound(name, row, keep, found));
        });
        true
    }

    fn wanted_found(&mut self, name: String, row: Row, keep: bool, found: Result<Row, String>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => {
                if let Some(Modal::YouTube(d)) = &mut self.modal {
                    d.message = Some(format!("“{}”: {e}", row.title));
                }
                return;
            }
        };
        playlist_io::found(&name, &row, &found);
        // It may have another name in the library.
        let here = playlist_io::fill(self.library()) > 0;
        if here {
            self.refresh_items();
            self.info(format!("“{}” was in your music already", row.title));
        }
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        let Some(i) = d.wanted.as_ref().and_then(|(_, rows)| rows.iter().position(|r| *r == row)) else { return };
        let Some((_, rows)) = &mut d.wanted else { return };
        d.message = None;
        if here {
            rows.remove(i);
            d.results.remove(i);
            d.cursor = d.cursor.min(d.results.len().saturating_sub(1));
            return;
        }
        d.results[i] = as_result(&found);
        rows[i] = found;
        d.cursor = i;
        self.youtube_preview();
        if keep { self.youtube_download() } else { self.youtube_play() }
    }

    /// The playlist doesn't wait for the selected song any more.
    pub fn forget_wanted(&mut self) {
        let Some(Modal::YouTube(d)) = &mut self.modal else { return };
        let i = d.cursor;
        let Some((name, rows)) = d.wanted.as_mut().filter(|(_, rows)| i < rows.len()) else { return };
        playlist_io::forget(name, &rows.remove(i));
        d.results.remove(i);
        d.cursor = i.min(d.results.len().saturating_sub(1));
        self.youtube_preview();
    }

    pub fn youtube_download(&mut self) {
        if self.find_wanted(true) {
            return;
        }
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
            PlaylistPrompt::DiscordApp => self.set_config(|c| (c.discord, c.discord_app) = (true, text.chars().filter(char::is_ascii_digit).collect())),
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
                self.begin_import(name, rows, |r| crate::youtube::link(&r.id))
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
            let track = self.library().iter().map(|s| &s.track).find(|t| &t.path == path);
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
            self.listening.end();
            self.current = None;
            self.queue.fill(Vec::new(), None);
        }
        self.queue.forget(|s| deleted.contains(&s.path));
        self.queue.save();
        let remaining: Vec<SongRef> = self.tracks.iter().filter(|t| !deleted.contains(&t.path)).cloned().collect();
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
        let csv = playlist_io::to_csv(tracks);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        match std::fs::write(&path, csv) {
            Ok(()) => self.info(format!("Saved “{name}” to {}", path.display())),
            Err(e) => self.error(format!("Couldn't save {}: {e}", path.display())),
        }
    }

    fn import_playlist(&mut self, path: &str) {
        let path = crate::config::expand_tilde(path);
        match playlist_io::open(&path) {
            Ok(lists) => lists.into_iter().for_each(|l| self.begin_import(l.name, l.rows, |r| crate::youtube::link(&r.id))),
            Err(e) => self.error(e),
        }
    }

    /// Makes a playlist named after `stem` (never replacing one) from `rows`.
    /// Songs the library doesn't have are downloaded one by one from
    /// `link(row)`, if it is known which videos they are.
    fn begin_import(&mut self, stem: String, rows: Vec<Row>, link: impl Fn(&Row) -> String) {
        let existing: HashSet<String> = self.playlists().into_iter().collect();
        let name = (1..)
            .map(|n| if n == 1 { stem.clone() } else { format!("{stem} ({n})") })
            .find(|n| !existing.contains(n))
            .unwrap_or(stem);
        let have: HashSet<&str> = self.library().iter().filter_map(|t| t.yt_id.as_deref()).collect();
        let mut queued = HashSet::new();
        let pending: VecDeque<String> = rows
            .iter()
            .filter(|r| !r.id.is_empty() && !have.contains(r.id.as_str()) && queued.insert(r.id.clone()))
            .map(&link)
            .collect();
        let (found, missing) = playlist_io::make(&name, rows, self.library());
        let found = format!("{found} {}", if found == 1 { "song" } else { "songs" });
        self.rebuild_nav();
        if pending.is_empty() || self.import_job.is_some() {
            self.info(match missing {
                0 => format!("Imported “{name}” ({found})"),
                n => format!("Imported “{name}” ({found}). {n} more aren't in your music yet: open it and press W"),
            });
            return;
        }
        if crate::youtube::preflight().is_some() {
            self.error(format!("Imported “{name}” ({found}); to add the {} others, press y and fetch the YouTube programs", pending.len()));
            return;
        }
        let total = pending.len();
        self.import_job = Some(ImportJob { name, pending, total, done: 0, failed: 0, why: String::new() });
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
        // (They went into the playlist with the scan.)
        let count = crate::persist::get(|db| db.playlists.get(&job.name).map_or(0, Vec::len));
        match job.failed {
            0 => self.info(format!("Imported “{}” ({count} songs)", job.name)),
            n => self.error(format!("Imported “{}” ({count} songs; {n} couldn't be downloaded{})", job.name, job.why)),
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
        let Some(t) = self.tracks.iter_mut().find(|t| t.path == path).map(|t| &mut Arc::make_mut(t).track) else { return };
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

    pub const SETTINGS: [&'static str; 21] = [
        "Theme",
        "Visualiser",
        "Online lyrics",
        "Volume",
        "Bot data folder",
        "Look up albums and genres",
        "Deleted albums and genres",
        "Play on",
        "Songs flow into each other",
        "Same loudness",
        "Equaliser",
        "Speed",
        "Shuffle",
        "When the queue is over",
        "Carry on where I left off",
        "Open to your phone from the start",
        "Phone in the home network too",
        "Show songs on your Discord profile",
        "Discord Application ID",
        "Tell me about new versions",
        "Songs you have twice",
    ];

    pub fn settings_value(&self, row: usize) -> String {
        let cfg = crate::config::get();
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
            6 => {
                let names = catalog::deleted();
                if names.is_empty() { "none".into() } else { names.join(", ") }
            }
            7 if cfg.output.is_empty() => "the system's usual output".into(),
            7 => self.outputs.iter().find(|(id, _)| *id == cfg.output).map_or("not connected".into(), |(_, name)| name.clone()),
            8 if cfg.crossfade == 0.0 => "off".into(),
            8 => format!("{:.0} s", cfg.crossfade),
            9 => cfg.loudness.clone(),
            10 if !cfg.equalizer => "off".into(),
            10 => crate::audio::dsp::preset_name(&cfg.equalizer_bands).to_lowercase(),
            11 => format!("{}×", cfg.speed),
            12 => cfg.shuffle_style.clone(),
            13 => if cfg.when_over == "more" { "go on with similar songs" } else { "stop" }.into(),
            14 => if cfg.carry_on { "on" } else { "off" }.into(),
            15 => if cfg.phone { "on" } else { "off (O connects it)" }.into(),
            16 => if cfg.phone_wifi { "on" } else { "off (only with Tailscale)" }.into(),
            17 => match crate::discord::state() {
                _ if !cfg.discord => "off".into(),
                _ if cfg.discord_app.is_empty() => "on (needs the ID below)".into(),
                s if s.is_empty() => "on".into(),
                s => s.to_lowercase(),
            },
            18 if cfg.discord_app.is_empty() => "make one at discord.com/developers".into(),
            18 => cfg.discord_app.clone(),
            19 => if cfg.updates { "on (asks GitHub)" } else { "off" }.into(),
            _ => "look for them".into(),
        }
    }

    pub fn open_settings(&mut self) {
        self.modal = Some(Modal::Settings(Settings { cursor: 0 }));
        let jobs = self.jobs.clone();
        self.rt.spawn_blocking(move || jobs.send(Job::Outputs(crate::audio::output::outputs())));
    }

    /// Changes a setting by one step (`dir` is ±1) and saves it.
    pub fn change_setting(&mut self, row: usize, dir: i32) {
        match row {
            0 => {
                let presets = crate::theme::AVAILABLE_PRESETS;
                let mut choices = vec!["auto".to_string(), crate::theme::OWN.to_string()];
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
            15 | 16 => {
                self.set_config(|c| if row == 15 { c.phone = !c.phone } else { c.phone_wifi = !c.phone_wifi });
                self.restart_phone_server();
                return;
            }
            _ => {
                let outputs: Vec<String> = std::iter::once(String::new()).chain(self.outputs.iter().map(|(id, _)| id.clone())).collect();
                return self.set_config(|c| match row {
                    7 => turn(&mut c.output, &outputs, dir),
                    8 => c.crossfade = (c.crossfade + dir as f32).clamp(0.0, 12.0),
                    9 => turn(&mut c.loudness, &["off", "quiet", "normal", "loud"].map(String::from), dir),
                    10 => {
                        use crate::audio::dsp::{preset_name, PRESETS};
                        let names: Vec<String> = PRESETS.iter().map(|(name, _)| name.to_string()).collect();
                        // (Flat is the same as none.)
                        let mut now = if c.equalizer { preset_name(&c.equalizer_bands) } else { "Flat" }.to_string();
                        turn(&mut now, &names, dir);
                        if let Some((_, bands)) = PRESETS.iter().find(|(name, _)| *name == now) {
                            c.equalizer_bands = bands.to_vec();
                        }
                        c.equalizer = now != "Flat";
                    }
                    11 => {
                        let mut now = c.speed.to_string();
                        turn(&mut now, &["0.5", "0.8", "0.9", "1", "1.1", "1.25", "1.5", "2"].map(String::from), dir);
                        c.speed = now.parse().unwrap_or(1.0);
                    }
                    12 => turn(&mut c.shuffle_style, &["fair", "random"].map(String::from), dir),
                    13 => turn(&mut c.when_over, &["stop", "more"].map(String::from), dir),
                    14 => c.carry_on = !c.carry_on,
                    17 => c.discord = !c.discord,
                    19 => c.updates = !c.updates,
                    _ => {}
                });
            }
        }
        self.save_config();
    }

    /// Changes the settings file, and has the sound follow.
    fn set_config(&mut self, change: impl FnOnce(&mut Config)) {
        // Re-read the file so changes made by the GUI meanwhile are kept.
        let mut cfg: Config = std::fs::read_to_string(crate::config::config_path())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_else(|| Config::clone(&crate::config::get()));
        change(&mut cfg);
        crate::config::set(cfg);
        let tuning = Tuning::from(&*crate::config::get());
        if tuning != self.tuning {
            self.tuning = tuning.clone();
            self.player.send(AudioCommand::Tune(tuning));
        }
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
            15 | 16 => {
                self.set_config(|c| if row == 15 { c.phone = default.phone } else { c.phone_wifi = default.phone_wifi });
                self.restart_phone_server();
                return;
            }
            _ => {
                return self.set_config(|c| match row {
                    7 => c.output = default.output,
                    8 => c.crossfade = default.crossfade,
                    9 => c.loudness = default.loudness,
                    10 => (c.equalizer, c.equalizer_bands) = (default.equalizer, default.equalizer_bands),
                    11 => c.speed = default.speed,
                    12 => c.shuffle_style = default.shuffle_style,
                    13 => c.when_over = default.when_over,
                    14 => c.carry_on = default.carry_on,
                    17 => c.discord = default.discord,
                    18 => c.discord_app = default.discord_app,
                    19 => c.updates = default.updates,
                    _ => {}
                });
            }
        }
        self.save_config();
    }

    fn save_config(&mut self) {
        let names_change = crate::config::get().look_up != self.look_up;
        let (theme_mode, theme_preset, bot_data_dir) = (self.theme_mode.clone(), self.theme_preset.clone(), self.bot_data_dir.clone());
        let (mirrored, lyrics_online, look_up) = (self.spectrum_mirrored, self.lyrics_online, self.look_up);
        self.set_config(|cfg| {
            (cfg.theme_mode, cfg.theme_preset, cfg.bot_data_dir) = (theme_mode, theme_preset, bot_data_dir);
            cfg.spectrum_style = if mirrored { "mirrored" } else { "bottom" }.into();
            (cfg.lyrics_online, cfg.look_up) = (lyrics_online, look_up);
        });
        if names_change {
            self.rename_songs();
            self.look_up_albums();
        }
    }

    // ── Phone ────────────────────────────────────────────────────────────────

    /// Starts the phone player's server if it isn't running.
    fn start_phone_server(&mut self) -> Result<(), String> {
        if self.phone.is_some() {
            return Ok(());
        }
        let cfg = crate::config::get();
        let server = phone::Server::start(cfg.phone_port, cfg.phone_wifi, phone::Look::now(), self.phone_events.0.clone())?;
        let (jobs, port) = (self.jobs.clone(), server.port);
        self.rt.spawn(async move {
            let mut addresses = phone::addresses(port, cfg.phone_wifi).await;
            addresses.push(format!("http://localhost:{port}"));
            let _ = jobs.send(Job::PhoneAddresses(addresses));
        });
        self.phone_addresses = vec![format!("http://localhost:{port}")];
        self.phone = Some(server);
        self.phone_published = None;
        self.tell_library();
        Ok(())
    }

    /// The settings about it have changed.
    fn restart_phone_server(&mut self) {
        let wanted = self.output == Output::Phone || crate::config::get().phone;
        self.phone = None;
        if wanted {
            self.ensure_phone_server();
        }
    }

    pub fn ensure_phone_server(&mut self) -> bool {
        let started = self.start_phone_server();
        if let Err(e) = &started {
            self.error(e.clone());
        }
        started.is_ok()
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
        while let Ok(ev) = self.phone_events.1.try_recv() {
            self.on_phone(ev);
        }
        let Some(phone) = &self.phone else { return };

        let on_phone = |song: Option<&SongRef>| song.filter(|_| self.output == Output::Phone).map(|t| phone::id(&t.path));
        let song = self.current.and_then(|i| self.tracks.get(i));
        let now = on_phone(song);
        let next = on_phone(self.up_next());
        let skip = on_phone(self.queue.after(false).and_then(|i| self.queue.songs.get(i)));
        let playing = self.state == PlaybackState::Playing;
        phone.set_here(song, playing, self.position, self.volume, (&self.queue.songs, self.queue.pos));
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

    fn on_phone(&mut self, ev: phone::Event) {
        use phone::{Change, Event};
        self.phone_seen = Some(Instant::now());
        let current_id = self.current_track().map(|t| phone::id(&t.path));
        match ev {
            Event::Report { .. } | Event::Ended { .. } if self.output != Output::Phone => {}
            Event::Report { id, at, playing } => {
                if Some(id) == current_id {
                    self.position = Duration::from_secs_f64(at.max(0.0));
                    let state = if playing { PlaybackState::Playing } else { PlaybackState::Paused };
                    if state != self.state {
                        self.set_state(state);
                        self.send_mpris(MprisUpdate::Status(if playing { PlaybackStatus::Playing } else { PlaybackStatus::Paused }));
                    }
                }
            }
            Event::Ended { id, next } => {
                if Some(id) != current_id {
                    return;
                }
                // The page has already started the song it was told comes next.
                match self.queue.after(true).filter(|i| Some(phone::id(&self.queue.songs[*i].path)) == next) {
                    Some(i) => {
                        self.queue.go_to(i);
                        self.start_bookkeeping();
                    }
                    None => self.on_track_ended(),
                }
            }
            Event::Toggle => self.toggle_play(),
            Event::Play => self.resume(),
            Event::Pause => self.pause(),
            Event::Next => self.next(),
            Event::Previous => self.previous(),
            Event::Seek(at) if self.output == Output::Phone => self.position = Duration::from_secs_f64(at.max(0.0)),
            Event::Seek(at) => self.seek_to(Duration::from_secs_f64(at.max(0.0))),
            Event::Volume(v) => self.volume_by(v - self.volume),
            Event::Jump(i) if i < self.queue.songs.len() => self.start(i),
            Event::Jump(_) => {}
            Event::Sleep(minutes) => {
                self.sleep = match minutes {
                    0 => None,
                    m if m < 0 => Some(Sleep::EndOfSong),
                    m => Some(Sleep::At(Instant::now() + Duration::from_secs(m as u64 * 60))),
                }
            }
            Event::Songs { songs, at, from, play } => {
                let places = self.add_guests(&songs);
                self.play_from(places, at);
                if !from.is_zero() {
                    self.seek_to(from);
                }
                if !play {
                    self.pause();
                }
            }
            Event::Enqueue { songs, next } => {
                self.add_guests(&songs);
                if next { self.queue.play_next(songs) } else { self.queue.add(songs) }
                self.queue_changed();
            }
            Event::Unwanted(song, on) => self.set_unwanted(&song, on),
            Event::Like(path, on) => {
                crate::persist::write(|db| if on { db.favorites.insert(path.clone()) } else { db.favorites.remove(&path) });
                if let Some(i) = self.place_of(&path) {
                    Arc::make_mut(&mut self.tracks[i]).track.liked = on;
                }
                self.refresh_items();
            }
            Event::Playlist(name, change) => {
                let there = crate::persist::playlist_names();
                match change {
                    Change::New(songs) if !there.contains(&name) => crate::persist::write(|db| _ = db.playlists.insert(name, songs)),
                    Change::Add(songs) if there.contains(&name) => songs.into_iter().for_each(|s| crate::persist::add_to_playlist(name.clone(), s)),
                    Change::Remove(song) => crate::persist::write(|db| if let Some(l) = db.playlists.get_mut(&name) { l.retain(|p| *p != song) }),
                    Change::Rename(new) if there.contains(&name) && !there.contains(&new) => crate::persist::rename_playlist(name, new),
                    Change::Delete if there.contains(&name) => self.delete_playlist(&name),
                    _ => {}
                }
                self.rebuild_nav();
                self.refresh_items();
            }
            Event::Played(song, at, secs) => {
                crate::persist::increment_play_count(song.path.clone());
                crate::persist::add_to_recently_played(song.path.clone());
                crate::history::add(&song, at, secs);
                self.refresh_items();
            }
            Event::Added => self.rescan(Rescan::AfterDownload),
        }
    }

    /// The phone gets to know the songs, and what is needed to search them.
    fn tell_library(&mut self) {
        if let Some(phone) = &self.phone {
            phone.set_library(self.library(), &self.tracks[self.library().len()..]);
            self.make_index();
        }
    }

    /// Everything `start` does except telling a player to play.
    fn start_bookkeeping(&mut self) {
        let Some(track) = self.queue.current().cloned() else { return };
        self.current = self.place_of(&track.path);
        self.listening.begin(&track, true);
        let guest = stream::is_guest(&track.path);
        if crate::config::get().when_over == "more" && self.queue.after(true).is_none() {
            if guest {
                self.look_for_more(track.clone(), false);
            } else {
                let library = self.library().to_vec();
                self.queue.add_more(&library, is_unwanted);
                self.queue.save();
            }
        }
        self.queue.save_place(Duration::ZERO);
        self.position = Duration::ZERO;
        self.duration = track.duration;
        self.state = PlaybackState::Playing;
        if guest {
            stream::heard(&track.path);
        } else {
            crate::persist::add_to_recently_played(track.path.clone());
        }
        self.lyrics_offset = crate::persist::lyrics_offset(&track.path);
        self.lyric_cursor = None;
        self.lyrics_rev += 1;
        self.ensure_lyrics();
        self.load_cover(&track.path);
        self.find_video();
        self.publish_track_mpris(&track, None);
        notify(&track.title, &display_artist(&track));
        // These lists change order as songs are played.
        if matches!(self.source, Source::Nav(Nav::Recent | Nav::MostPlayed | Nav::Queue)) {
            let keep = self.cursor;
            self.refresh_items();
            self.cursor = keep.min(self.items.len().saturating_sub(1));
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// The songs in the music folder, named as the desktop app names them.
fn songs_in(dir: &Path) -> Vec<SongRef> {
    let clean = crate::config::get().clean_titles;
    crate::library::scanner::scan_folder(dir).into_iter().map(|t| Arc::new(Song::new(t, clean))).collect()
}

/// Goes to the next (or previous) one of some choices.
fn turn(now: &mut String, choices: &[String], dir: i32) {
    let i = choices.iter().position(|c| c == now).unwrap_or(0) as i32;
    now.clone_from(&choices[(i + dir).rem_euclid(choices.len() as i32) as usize]);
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
    Some(crate::system::cache_dir().join("cover.jpg"))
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

/// Desktop notification for a new song.
fn notify(title: &str, artist: &str) {
    crate::system::notify(crate::audio::mpris::APP_NAME, &format!("{title} — {artist}"), "audio-x-generic");
}

/// How long the lyrics stay where the listener scrolled them.
pub const LYRIC_PAUSE: Duration = Duration::from_secs(10);

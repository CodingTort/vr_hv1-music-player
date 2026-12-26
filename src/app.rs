//! The desktop app: what it knows, and what every click, key and finished
//! task does. What it looks like is in `ui/views`.
//!
//! Nothing here runs while a song merely plays: the progress bar, lyrics,
//! visualiser and video follow the playback clock by themselves (`clock.rs`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::futures::{SinkExt, Stream};
use iced::widget::image::Handle;
use iced::{keyboard, window, Point, Size, Subscription, Task, Theme};
use mpris_server::{LoopStatus, PlaybackStatus};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub use crate::audio::mpris::APP_NAME;
use crate::audio::spectrum::Live;
use crate::audio::{mpris, AudioCommand, AudioEvent, AudioPlayer, MprisCommand, MprisUpdate, PlaybackState};
use crate::catalog::{self, Kind};
use crate::clock::Clock;
use crate::config::{self, Config};
use crate::defaults::Part;
use crate::library::models::{same_name, Song, Track};
use crate::library::{load_cover, scan_folder};
use crate::lyrics::{self, Book, Query, Want};
use crate::persist::{self, TableColumn};
use crate::pictures::{self, Picture};
use crate::ui::glide::{Arrangement, Glide};
use crate::ui::views::sidebar::ICONS_WIDTH;
use crate::ui::{icons, theme};
use crate::video::{self, Pixels, Screen, Source};
use crate::youtube::{Resolved, YtResult};

/// The app icon: Tux by Larry Ewing (made with The GIMP).
const TUX_PNG: &[u8] = include_bytes!("../assets/tux.png");

// ── Songs ─────────────────────────────────────────────────────────────────────

pub type SongRef = Arc<Song>;

/// An artist, album or genre.
#[derive(Debug, Clone)]
pub struct Group {
    pub name: String,
    pub count: usize,
    /// What it is shown with: its picture, or else a song and its cover.
    pub cover: PathBuf,
    /// Its picture, which may still have to be fetched.
    pub picture: Option<Picture>,
    pub artist: String,
}

// ── Where you are ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Look,
    Layout,
    Lyrics,
    Video,
    Library,
    Bot,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Home,
    Songs,
    Artists,
    Albums,
    Genres,
    Artist(String),
    Album(String),
    Genre(String),
    Liked,
    Recent,
    MostPlayed,
    Playlist(String),
    Search,
    Settings(Section),
}

impl Page {
    /// Pages that are a list of songs.
    pub fn is_list(&self) -> bool {
        !matches!(self, Page::Home | Page::Artists | Page::Albums | Page::Genres | Page::Settings(_))
    }

    /// What this page's order is remembered under.
    fn key(&self) -> String {
        format!("{self:?}")
    }

    /// The album or genre it shows.
    pub fn album_or_genre(&self) -> Option<(Kind, &str)> {
        match self {
            Page::Album(a) => Some((Kind::Album, a)),
            Page::Genre(g) => Some((Kind::Genre, g)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Lyrics,
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    All,
    Title,
    Artist,
    Album,
    Genre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    Sidebar,
    Panel,
}

/// A menu at the pointer.
#[derive(Debug, Clone)]
pub enum Menu {
    Songs(Vec<PathBuf>),
    Group(Page),
    Playlist(String),
    Playlists,
    Columns,
    Quality,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    Playlist(PlaylistDialog),
    Youtube(YtSearch),
    Tags(TagEditor),
    Delete(Vec<PathBuf>),
    /// Deletes an album or genre.
    DeleteGroup(Page),
    Shortcuts,
}

#[derive(Debug, Clone)]
pub enum PlaylistDialog {
    /// A new playlist, starting with these songs.
    New { name: String, songs: Vec<PathBuf> },
    Rename { old: String, name: String },
    Delete { name: String },
    Add { songs: Vec<PathBuf> },
}

/// The dialog that adds music from YouTube.
#[derive(Debug, Clone, Default)]
pub struct YtSearch {
    pub query: String,
    pub results: Vec<YtResult>,
    /// Index of the highlighted result.
    pub selected: Option<usize>,
    pub searching: bool,
    /// Set when a search or download fails.
    pub error: Option<String>,
    /// Transient progress/success line.
    pub status: Option<String>,
    /// Index of the result currently downloading.
    pub downloading: Option<usize>,
    /// yt-dlp missing/unusable, shown before any search is attempted.
    pub preflight_error: Option<String>,
    /// Result thumbnails by video id, as they arrive.
    pub thumbs: HashMap<String, Handle>,
    /// Results downloaded since the dialog opened.
    pub saved: HashSet<usize>,
    /// Large cover of the selected result.
    pub preview: Option<(String, Handle)>,
    /// Set when the results are a pasted playlist or album: its name.
    pub list_title: Option<String>,
    /// The text the shown results are for: Enter on the same text downloads
    /// the selected result instead of searching again.
    pub searched: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    Title,
    Artist,
    Album,
    Genre,
    Year,
    Track,
    Disc,
    Cover,
}

pub const TAGS: [(Tag, &str); 8] = [
    (Tag::Title, "Title"),
    (Tag::Artist, "Artist"),
    (Tag::Album, "Album"),
    (Tag::Genre, "Genre"),
    (Tag::Year, "Year"),
    (Tag::Track, "Track number"),
    (Tag::Disc, "Disc number"),
    (Tag::Cover, "Cover image"),
];

#[derive(Debug, Clone)]
pub struct TagEditor {
    pub songs: Vec<PathBuf>,
    pub values: HashMap<Tag, String>,
    /// Fields that will be written.
    pub changed: HashSet<Tag>,
    pub whole_album: bool,
}

/// A playlist import that downloads the songs it is missing.
struct ImportJob {
    name: String,
    rows: Vec<crate::playlist_io::Row>,
    /// Links of the songs still to download.
    pending: VecDeque<String>,
    total: usize,
    done: usize,
    failed: usize,
}

/// The playing song's video.
#[derive(Debug, Clone)]
pub enum VideoState {
    Idle,
    Loading,
    Ready(Arc<video::Info>),
    Failed(String),
}

/// The playing song's cover, made off the window's thread.
#[derive(Debug, Clone)]
pub struct Cover {
    pub art: Handle,
    /// Small and blurred, for the background.
    pub backdrop: Handle,
    pub tone: CoverTone,
    url: Option<String>,
}

/// A change in the settings.
#[derive(Debug, Clone)]
pub enum Set {
    FollowSystem(bool),
    Preset(String),
    Accent(String),
    Font(String),
    Scale(f32),
    Compact(bool),
    Radius(f32),
    Glass(bool),
    Background(String),
    BackgroundColor(String),
    GradientFrom(String),
    GradientTo(String),
    GradientAngle(f32),
    BackgroundImage(String),
    Sidebar(String),
    PlayerTop(bool),
    PanelLeft(bool),
    EdgeProgress(bool),
    Visualizer(bool),
    VisualizerInBar(bool),
    Mirrored(bool),
    CoverSize(f32),
    CleanTitles(bool),
    HomeSection(String, bool),
    HomeUp(String),
    Notifications(bool),
    LookUp(bool),
    LyricsOnline(bool),
    LyricsSize(f32),
    LyricsCentered(bool),
    Extra(Want, bool),
    TranslateTo(String),
    VideoQuality(u32),
    VideoHardware(bool),
    VideoDelay(i32),
    MusicDir(String),
    DownloadFormat(String),
    DownloadQuality(String),
    SeekStep(u64),
    BotDir(String),
    /// Back to the defaults, and undoing that.
    Revert(&'static [Part]),
    UndoRevert,
}

/// The settings a "Revert to default" replaced, to undo it.
pub struct Reverted {
    pub parts: &'static [Part],
    cfg: Config,
    columns: Vec<TableColumn>,
    widths: (f32, f32),
}

// ── Messages ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Message {
    // Playback
    PlayPause,
    Next,
    Previous,
    Seek(Duration),
    SeekBy(i64),
    Volume(f32),
    VolumeBy(f32),
    SaveState,
    Mute,
    Shuffle,
    CycleRepeat,
    /// Plays a page's songs from this one on (or from the top).
    PlayFrom(Page, Option<PathBuf>),
    ShufflePage(Page),
    PlayNext(Vec<PathBuf>),
    Enqueue(Vec<PathBuf>),
    QueueJump(usize),
    QueueRemove(usize),
    QueueClear,

    // Getting around
    Go(Page),
    Back,
    Forward,
    ToggleNowPlaying,
    ShowPanel(Panel),
    Search(String),
    SearchIn(Field),
    FocusSearch,
    Resized(Size),
    /// The window is drawn again, while the layout glides.
    Frame(Instant),
    DragStart(Drag),
    DragTo(f32),
    DragEnd,
    Scrolled(f32),
    Key(keyboard::Key, keyboard::Modifiers),
    Modifiers(keyboard::Modifiers),
    Escape,
    OpenMenu(Menu),
    CloseMenu,
    OpenDialog(Dialog),
    CloseDialog,

    // Library
    Scanned(Vec<Track>),
    Rescan,
    Languages(Vec<(&'static str, usize)>),
    Click(PathBuf),
    SelectAll,
    Like(Vec<PathBuf>),
    SortBy(TableColumn),
    GroupByAlbum,
    ToggleColumn(TableColumn),
    MoveColumn(TableColumn, bool),
    Hide(Page),
    Unhide,
    OpenFolder(PathBuf),
    CopyLink(String),
    AskDelete(Vec<PathBuf>),
    Delete,
    /// The album or genre in the dialog; with its songs, if true.
    DeleteGroup(bool),
    BringBackDeleted,
    /// The card of an artist or album that has this one came into view.
    PictureWanted(Picture),
    PictureReady(Picture),
    /// Whether an artist is shown with a song's cover.
    ShowCover(String, bool),
    /// The music catalogue was asked about some songs.
    LookedUp(Result<(), String>),
    EveryHour,
    ThumbWanted(PathBuf, bool),
    ThumbReady(PathBuf, bool, Option<Handle>),
    CoverReady(PathBuf, Option<Cover>),
    /// The line at the bottom has been there long enough.
    ClearStatus,

    // Playlists
    PlaylistName(String),
    PlaylistSubmit,
    AddTo(String),
    RemoveFrom(String, Vec<PathBuf>),
    AskDeletePlaylist(String),
    AskNew(Vec<PathBuf>),
    AskAdd(Vec<PathBuf>),
    AskRename(String),
    Export(String),
    ExportTo(String, Option<PathBuf>),
    Import,
    ImportFrom(Option<PathBuf>),
    ImportNext,
    ImportDownloaded(Result<Option<PathBuf>, String>),
    ImportScanned(Vec<Track>),
    /// The Discord bot's saved queue, both ways.
    SendToBot(String),
    GetFromBot,

    // Tags
    EditTags(Vec<PathBuf>),
    TagValue(Tag, String),
    TagOn(Tag, bool),
    TagAlbum(bool),
    TagSearchCover,
    TagSave,

    // Adding from YouTube
    OpenYoutube,
    YtChecked(Option<String>),
    YtQuery(String),
    YtSubmit,
    YtResolved(Result<Resolved, String>),
    YtSearched(Result<Vec<YtResult>, String>),
    YtSelect(usize),
    YtDownload(usize),
    YtDownloaded(Result<Option<PathBuf>, String>),
    YtDownloadAll,
    YtThumb(String, Option<Handle>),
    YtPreview(String, Option<Handle>),

    // Lyrics
    LyricsReady(lyrics::Done),
    LyricsSyncLine(Duration),
    LyricsNudge(f32),
    LyricsReset,
    LyricsReload,
    RemoveLanguage(&'static str),

    // Video
    ShowVideo(bool),
    /// The pointer is on the Video button: get a head start.
    VideoSoon,
    VideoFound(String, Result<Arc<video::Info>, String>),
    VideoFailed(String),
    Fullscreen,
    PointerMoved,
    HideControls,

    // Settings
    Set(Set),
    PickFolder,
    PickedFolder(Option<PathBuf>),
    PickBackground,
    PickedBackground(Option<PathBuf>),
    Fonts(Vec<String>),
    Loaded,

    // The rest of the desktop
    Audio(AudioEvent),
    Mpris(MprisCommand),
    Tray(crate::tray::TrayCommand),
    CheckTheme,
}

// ── State ─────────────────────────────────────────────────────────────────────

type Shared<T> = Arc<Mutex<Option<UnboundedReceiver<T>>>>;

pub struct App {
    pub cfg: Config,

    audio: AudioPlayer,
    pub clock: Arc<Clock>,
    pub live: Arc<Live>,
    pub screen: Arc<Screen>,

    pub state: PlaybackState,
    pub current: Option<SongRef>,
    /// What plays, in the order it plays.
    pub queue: Vec<SongRef>,
    pub pos: usize,
    /// The queue's order from before it was shuffled.
    unshuffled: Option<Vec<SongRef>>,
    pub volume: f32,
    unmuted: f32,
    pub shuffle: bool,
    pub repeat: Repeat,

    pub library: Vec<SongRef>,
    pub scanned: bool,
    liked: HashSet<PathBuf>,
    plays: HashMap<PathBuf, u32>,
    pub hidden: Vec<(String, bool)>,
    /// The music catalogue is being asked about songs.
    pub looking_up: bool,
    pub languages: Vec<(&'static str, usize)>,

    pub page: Page,
    /// The settings last looked at: they open there again.
    pub section: Section,
    back: Vec<Page>,
    forward: Vec<Page>,
    /// The page's songs, in the order shown.
    pub list: Vec<SongRef>,
    pub artists: Vec<Group>,
    pub albums: Vec<Group>,
    pub genres: Vec<Group>,
    pub query: String,
    pub field: Field,
    pub sort: Option<(TableColumn, bool)>,
    pub grouped: bool,
    pub scroll: f32,

    pub selected: Vec<PathBuf>,
    anchor: Option<PathBuf>,
    last_click: Option<(PathBuf, Instant)>,
    modifiers: keyboard::Modifiers,

    pub now_open: bool,
    pub panel: Option<Panel>,
    pub panel_width: f32,
    pub sidebar_width: f32,
    pub dragging: Option<Drag>,
    pub window: Size,
    pub fullscreen: bool,
    pub controls: bool,
    pointer: Instant,
    pub menu: Option<(Menu, Point)>,
    pub dialog: Option<Dialog>,
    status: Option<(String, Instant)>,
    import_job: Option<ImportJob>,

    pub book: Book,
    pub lyrics_offset: f32,
    pub cover: Option<Cover>,
    thumbs: HashMap<(PathBuf, bool), Option<Handle>>,
    /// Pictures asked for in the last hour.
    asked: HashSet<Picture>,
    thumb_order: VecDeque<(PathBuf, bool)>,

    pub video_on: bool,
    pub video: VideoState,
    video_retry: bool,

    /// The layout as it is drawn, on its way to what the settings say.
    pub glide: Glide,
    /// How wide the cards were when it set off.
    pub card_size: f32,
    /// What the side panel shows, or showed until it was closed.
    pub last_panel: Panel,
    /// Until the next change of a setting.
    pub reverted: Option<Reverted>,
    pub fonts: Vec<String>,
    pub logo: Handle,
    pub iced_theme: Theme,
    theme_name: String,

    audio_events: Shared<AudioEvent>,
    mpris_cmds: Shared<MprisCommand>,
    mpris_tx: UnboundedSender<MprisUpdate>,
    tray_cmds: Shared<crate::tray::TrayCommand>,
    /// "Title — Artist" for the tray icon's tooltip.
    tray_tx: UnboundedSender<String>,
}

pub const SEARCH_ID: &str = "search";
pub const DIALOG_ID: &str = "dialog";
pub const LIST_ID: &str = "list";

/// Where the pointer is, for menus. Kept outside the app: as a message, every
/// movement would rebuild the window.
static POINTER: Mutex<Point> = Mutex::new(Point::ORIGIN);

impl App {
    fn new() -> (Self, Task<Message>) {
        crate::deleted::purge_expired();
        crate::state::migrate();
        let cfg = Config::clone(&config::get());
        let saved = crate::state::load();

        let mut audio = AudioPlayer::spawn();
        let audio_events = Arc::new(Mutex::new(Some(audio.take_events())));
        let clock = audio.clock.clone();
        let live = audio.live.clone();
        let (mpris_cmd_tx, mpris_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (mpris_tx, mpris_rx) = tokio::sync::mpsc::unbounded_channel();
        mpris::launch(mpris_cmd_tx, mpris_rx);
        let (tray_cmd_tx, tray_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        crate::tray::launch(tray_cmd_tx, tray_rx);

        let volume = saved.volume.unwrap_or(cfg.volume).clamp(0.0, 1.0);
        audio.send(AudioCommand::SetVolume(volume));
        let (liked, plays, hidden) = persist::get(|db| (db.favorites.clone(), db.play_counts.clone(), db.hidden_artists_albums.clone()));
        let repeat = if cfg.repeat { Repeat::One } else { Repeat::Off };

        let mut app = App {
            audio,
            screen: Arc::new(Screen::new(clock.clone())),
            clock,
            live,
            state: PlaybackState::Stopped,
            current: None,
            queue: Vec::new(),
            pos: 0,
            unshuffled: None,
            volume,
            unmuted: if volume > 0.0 { volume } else { 0.5 },
            shuffle: cfg.shuffle,
            repeat,
            library: Vec::new(),
            scanned: false,
            liked,
            plays,
            hidden,
            looking_up: false,
            languages: Vec::new(),
            page: Page::Home,
            section: Section::Look,
            back: Vec::new(),
            forward: Vec::new(),
            list: Vec::new(),
            artists: Vec::new(),
            albums: Vec::new(),
            genres: Vec::new(),
            query: String::new(),
            field: Field::All,
            sort: None,
            grouped: persist::get(|db| db.group_by_album),
            scroll: 0.0,
            selected: Vec::new(),
            anchor: None,
            last_click: None,
            modifiers: Default::default(),
            now_open: false,
            panel: saved.show_lyrics.unwrap_or(true).then_some(Panel::Lyrics),
            panel_width: saved.lyrics_width.unwrap_or(WIDTHS.1).clamp(280.0, 720.0),
            sidebar_width: saved.sidebar_width.unwrap_or(WIDTHS.0).clamp(180.0, 400.0),
            dragging: None,
            window: saved.window.map_or(START, |(w, h)| Size::new(w as f32, h as f32)),
            fullscreen: false,
            controls: true,
            pointer: Instant::now(),
            menu: None,
            dialog: None,
            status: None,
            import_job: None,
            book: Book::default(),
            lyrics_offset: 0.0,
            cover: None,
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            thumb_order: VecDeque::new(),
            video_on: false,
            video: VideoState::Idle,
            video_retry: false,
            glide: Glide::new(Arrangement::default()),
            card_size: 0.0,
            last_panel: Panel::Lyrics,
            reverted: None,
            fonts: Vec::new(),
            logo: Handle::from_bytes(TUX_PNG),
            iced_theme: Theme::Dark,
            theme_name: theme::read_current_theme_name(),
            audio_events,
            mpris_cmds: Arc::new(Mutex::new(Some(mpris_cmd_rx))),
            mpris_tx,
            tray_cmds: Arc::new(Mutex::new(Some(tray_cmd_rx))),
            tray_tx,
            cfg,
        };
        app.apply_look();
        app.tell(MprisUpdate::Volume(volume as f64));
        app.tell(MprisUpdate::Shuffle(app.shuffle));
        app.tell(MprisUpdate::Loop(app.loop_status()));
        app.tell(MprisUpdate::Status(PlaybackStatus::Stopped));
        app.glide = Glide::new(app.arrangement());
        let scan = app.scan();
        (app, scan)
    }

    // ── What the views ask ───────────────────────────────────────────────────

    pub fn song(&self, path: &Path) -> Option<&SongRef> {
        self.library.iter().find(|s| s.path() == path)
    }

    pub fn is_liked(&self, path: &Path) -> bool {
        self.liked.contains(path)
    }

    pub fn play_count(&self, path: &Path) -> u32 {
        self.plays.get(path).copied().unwrap_or(0)
    }

    pub fn is_playing(&self) -> bool {
        self.state == PlaybackState::Playing
    }

    pub fn is_current(&self, path: &Path) -> bool {
        self.current.as_ref().is_some_and(|c| c.path() == path)
    }

    pub fn thumb(&self, path: &Path, large: bool) -> Option<&Handle> {
        // (A lookup by reference would need a borrowed pair as the key.)
        self.thumbs.get(&(path.to_path_buf(), large))?.as_ref()
    }

    pub fn thumb_known(&self, path: &Path, large: bool) -> bool {
        self.thumbs.contains_key(&(path.to_path_buf(), large))
    }

    /// Whether panels are see-through. A background picture forces it, or the
    /// picture would be covered.
    pub fn glass(&self) -> bool {
        self.cfg.use_glassmorphism && self.cfg.background_kind != "none"
            || self.cfg.background_kind == "image" && !self.cfg.background_image.trim().is_empty()
    }

    pub fn status(&self) -> Option<String> {
        if let Some(job) = &self.import_job {
            return Some(format!("Importing “{}”: {} of {}", job.name, (job.done + job.failed + 1).min(job.total), job.total));
        }
        self.status.as_ref().filter(|(_, until)| Instant::now() < *until).map(|(s, _)| s.clone())
    }

    /// Whether these settings are as they were when the player was new.
    pub fn is_default(&self, parts: &[Part]) -> bool {
        let mut cfg = self.cfg.clone();
        parts.iter().for_each(|p| p.copy(&Config::default(), &mut cfg));
        cfg == self.cfg
            && (!parts.contains(&Part::Lists) || persist::get(|db| db.table_columns == persist::default_columns()))
            && (!parts.contains(&Part::Window) || (self.sidebar_width, self.panel_width) == WIDTHS)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The artist or album a page shows, unless it is hidden.
    pub fn group_of(&self, page: &Page) -> Option<&Group> {
        let (all, name) = match page {
            Page::Artist(name) => (&self.artists, name),
            Page::Album(name) => (&self.albums, name),
            _ => return None,
        };
        all.iter().find(|g| same_name(&g.name, name))
    }

    /// The songs a page is made of, in its natural order.
    pub fn songs_of(&self, page: &Page) -> Vec<SongRef> {
        let by_path: HashMap<&Path, &SongRef> = match page {
            Page::Recent | Page::Playlist(_) => self.library.iter().map(|s| (s.path(), s)).collect(),
            _ => HashMap::new(),
        };
        let pick = |f: &dyn Fn(&SongRef) -> bool| self.library.iter().filter(|s| f(s)).cloned().collect::<Vec<_>>();
        match page {
            Page::Artist(a) => pick(&|s| same_name(artist_of(s), a)),
            Page::Album(a) => pick(&|s| same_name(&s.album, a)),
            Page::Genre(g) => pick(&|s| same_name(&s.genre, g)),
            Page::Liked => pick(&|s| self.is_liked(s.path())),
            Page::MostPlayed => {
                let mut l = pick(&|s| self.play_count(s.path()) > 0);
                l.sort_by_key(|s| std::cmp::Reverse(self.play_count(s.path())));
                l
            }
            Page::Recent => persist::get(|db| db.recently_played.iter().filter_map(|(p, _)| by_path.get(p.as_path()).map(|s| (*s).clone())).collect()),
            Page::Playlist(name) => {
                // Each song once, skipping ones no longer in the library.
                let paths = persist::get(|db| db.playlists.get(name).cloned().unwrap_or_default());
                let mut seen = HashSet::new();
                paths.iter().filter(|p| seen.insert(p.as_path())).filter_map(|p| by_path.get(p.as_path()).map(|s| (*s).clone())).collect()
            }
            Page::Search => {
                let q = self.query.trim().to_lowercase();
                if q.is_empty() {
                    return Vec::new();
                }
                let has = |s: &str| s.to_lowercase().contains(&q);
                pick(&|s| {
                    let t = &s.track;
                    let title = has(&s.title) || has(&t.title);
                    let artist = has(&s.artist) || has(&t.artist);
                    match self.field {
                        Field::All => title || artist || has(&s.album) || has(&s.genre),
                        Field::Title => title,
                        Field::Artist => artist,
                        Field::Album => has(&s.album),
                        Field::Genre => has(&s.genre),
                    }
                })
            }
            _ => self.library.clone(),
        }
    }

    pub fn last_played(&self, path: &Path) -> String {
        persist::get(|db| db.recently_played.iter().find(|(p, _)| p == path).map(|(_, d)| d.clone()).unwrap_or_default())
    }

    /// Colour for the lyrics: tinted with the cover when that is bright
    /// (white would wash out on it), the theme's text colour otherwise.
    pub fn lyrics_color(&self) -> iced::Color {
        match &self.cover {
            Some(c) if self.cfg.background_kind == "album" && c.tone.is_bright() && !theme::is_light() => c.tone.lyrics_tint(),
            _ => theme::text(),
        }
    }

    /// Height of the video in pixels, for choosing a quality automatically.
    pub fn video_height(&self) -> f32 {
        self.window.height * self.cfg.ui_scale * if self.fullscreen { 1.0 } else { 0.62 }
    }

    /// Width over height of the video.
    pub fn video_aspect(&self) -> f32 {
        match &self.video {
            VideoState::Ready(info) => info.formats.first().map_or(16.0 / 9.0, |f| f.width as f32 / f.height.max(1) as f32),
            _ => 16.0 / 9.0,
        }
    }

    /// Whether the playing song has a video at all; else why not.
    pub fn video_reason(&self) -> Option<&'static str> {
        match &self.current {
            Some(s) if s.track.yt_id.is_none() => Some("This song didn't come from YouTube, so there is no video for it"),
            Some(_) => None,
            None => Some("Nothing is playing"),
        }
    }

    /// Whether the video takes the cover's place. A song without one shows its
    /// cover, and videos go on with the next song that has one.
    pub fn shows_video(&self) -> bool {
        self.video_on && self.video_reason().is_none()
    }

    // ── Small steps ──────────────────────────────────────────────────────────

    fn tell(&self, update: MprisUpdate) {
        let _ = self.mpris_tx.send(update);
    }

    fn loop_status(&self) -> LoopStatus {
        match self.repeat {
            Repeat::Off => LoopStatus::None,
            Repeat::All => LoopStatus::Playlist,
            Repeat::One => LoopStatus::Track,
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), Instant::now() + Duration::from_secs(6)));
    }

    fn save_state(&self) {
        crate::state::save(&crate::state::SavedState {
            volume: Some(self.volume),
            show_lyrics: Some(self.panel == Some(Panel::Lyrics)),
            lyrics_width: Some(self.panel_width),
            sidebar_width: Some(self.sidebar_width),
            window: (!self.fullscreen).then_some((self.window.width as u32, self.window.height as u32)),
            lyrics_romaji: None,
        });
    }

    fn scan(&self) -> Task<Message> {
        let dir = self.cfg.music_path();
        Task::perform(async move { tokio::task::spawn_blocking(move || scan_folder(&dir)).await.unwrap_or_default() }, Message::Scanned)
    }

    /// Puts the theme, accent, corners and font from the settings into use.
    fn apply_look(&mut self) {
        theme::reload_with_mode(&self.cfg.theme_mode, &self.cfg.theme_preset);
        theme::set_corner_radius(self.cfg.corner_radius);
        theme::set_accent(match self.cfg.accent.as_str() {
            "theme" => None,
            "cover" => self.cover.as_ref().map(|c| theme::readable(c.tone.accent)),
            hex => theme::parse_color_str(hex),
        });
        icons::set_ui_font(&self.cfg.ui_font);
        self.iced_theme = Theme::custom(
            "player",
            iced::theme::Palette {
                background: theme::base(),
                text: theme::text(),
                primary: theme::accent(),
                success: theme::green(),
                warning: theme::accent(),
                danger: theme::red(),
            },
        );
    }

    /// Works out the page's list again after something changed.
    fn refresh(&mut self) {
        let mut list = if self.page.is_list() { self.songs_of(&self.page) } else { Vec::new() };
        if let Some((col, up)) = self.sort {
            let key = |s: &SongRef| s.title.to_lowercase();
            list.sort_by(|a, b| {
                let (x, y) = (&a.track, &b.track);
                let by = match col {
                    TableColumn::TrackNumber => x.track_number.unwrap_or(u32::MAX).cmp(&y.track_number.unwrap_or(u32::MAX)),
                    TableColumn::Title => key(a).cmp(&key(b)),
                    TableColumn::Artist => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
                    TableColumn::Album => a.album.to_lowercase().cmp(&b.album.to_lowercase()),
                    TableColumn::Genre => a.genre.to_lowercase().cmp(&b.genre.to_lowercase()),
                    TableColumn::Year => x.year.cmp(&y.year),
                    TableColumn::DiscNumber => x.disc_number.unwrap_or(u32::MAX).cmp(&y.disc_number.unwrap_or(u32::MAX)),
                    TableColumn::Duration => x.duration.cmp(&y.duration),
                    TableColumn::Plays => self.play_count(a.path()).cmp(&self.play_count(b.path())),
                    TableColumn::DatePlayed => self.last_played(a.path()).cmp(&self.last_played(b.path())),
                };
                if up { by } else { by.reverse() }
            });
        }
        if self.grouped {
            list.sort_by_cached_key(|s| s.album.to_lowercase());
        }
        self.list = list;
    }

    /// Artists, albums and genres, after the library changed.
    fn regroup(&mut self) {
        let hidden = |name: &str, artist: bool| self.hidden.iter().any(|(n, a)| *a == artist && n == name);
        let group = |name_of: &dyn Fn(&SongRef) -> String, picture_of: &dyn Fn(&SongRef) -> Option<Picture>| -> Vec<Group> {
            let mut order: Vec<String> = Vec::new();
            let mut found: HashMap<String, Group> = HashMap::new();
            for s in &self.library {
                let name = name_of(s);
                if name.trim().is_empty() {
                    continue;
                }
                // "MYTH & ROID" and "Myth & Roid" are one artist.
                let g = found.entry(name.to_lowercase()).or_insert_with_key(|k| {
                    order.push(k.clone());
                    Group { name, count: 0, cover: s.path().to_path_buf(), picture: None, artist: s.artist.clone() }
                });
                g.count += 1;
                if !same_name(&g.artist, &s.artist) {
                    g.artist = "Various artists".into();
                }
                if g.picture.is_none() {
                    g.picture = picture_of(s);
                }
            }
            order.sort();
            let with_picture = |mut g: Group| {
                if let Some(p) = g.picture.as_ref().filter(|p| p.is_here()) {
                    g.cover = p.file();
                }
                g
            };
            order.into_iter().filter_map(|k| found.remove(&k)).map(with_picture).collect()
        };
        let has_own = |artist: &str| self.cfg.look_up && !artist.is_empty() && artist != crate::locale::get().unknown && !shows_cover(artist);
        let mut artists = group(&|s| artist_of(s).to_string(), &|s| has_own(&s.artist).then(|| Picture::Artist(s.artist.to_lowercase())));
        let mut albums = group(&|s| s.album.clone(), &|s| (!s.album_art.is_empty()).then(|| Picture::Album(s.album_art.clone())));
        let genres = group(&|s| s.genre.clone(), &|_| None);
        artists.retain(|g| !hidden(&g.name, true));
        albums.retain(|g| !hidden(&g.name, false));
        (self.artists, self.albums, self.genres) = (artists, albums, genres);
    }

    fn set_library(&mut self, tracks: Vec<Track>) -> Task<Message> {
        let shown = self.list.first().map(|s| s.path().to_path_buf());
        self.library = tracks.into_iter().map(|t| Arc::new(Song::new(t, self.cfg.clean_titles))).collect();
        self.scanned = true;
        // The queue and the playing song keep their place, with new names.
        let by_path: HashMap<PathBuf, SongRef> = self.library.iter().map(|s| (s.path().to_path_buf(), s.clone())).collect();
        let renew = |s: &mut SongRef| {
            if let Some(new) = by_path.get(s.path()) {
                *s = new.clone();
            }
        };
        self.queue.iter_mut().for_each(renew);
        self.unshuffled.iter_mut().flatten().for_each(renew);
        self.current.iter_mut().for_each(renew);
        self.regroup();
        self.refresh();
        // An open album that has another name now stays open.
        let shown = shown.and_then(|p| self.song(&p).cloned());
        match (&mut self.page, shown) {
            (Page::Album(name), Some(s)) if self.list.is_empty() && !s.album.is_empty() => name.clone_from(&s.album),
            (Page::Genre(name), Some(s)) if self.list.is_empty() && !s.genre.is_empty() => name.clone_from(&s.genre),
            _ => return self.leave_empty_groups(),
        }
        self.refresh();
        self.leave_empty_groups()
    }

    /// The library again, after something changed about the names shown.
    fn rename_songs(&mut self) -> Task<Message> {
        self.set_library(self.library.iter().map(|s| s.track.clone()).collect())
    }

    /// Leaves the page of an album or genre that has no songs any more.
    fn leave_empty_groups(&mut self) -> Task<Message> {
        let is_there = |p: &Page| match p.album_or_genre() {
            Some((Kind::Album, name)) => self.library.iter().any(|s| same_name(&s.album, name)),
            Some((Kind::Genre, name)) => self.library.iter().any(|s| same_name(&s.genre, name)),
            None => true,
        };
        self.back.retain(is_there);
        self.forward.retain(is_there);
        self.menu.take_if(|(m, _)| matches!(m, Menu::Group(p) if !is_there(p)));
        self.dialog.take_if(|d| matches!(d, Dialog::DeleteGroup(p) if !is_there(p)));
        if is_there(&self.page) {
            return Task::none();
        }
        self.page = self.back.pop().unwrap_or(Page::Home);
        self.arrived()
    }

    /// Has the music catalogue asked about songs with no known album or
    /// genre, a few at a time so that they show up soon.
    fn look_up_albums(&mut self) -> Task<Message> {
        let some: Vec<_> = self.library.iter().filter_map(|s| s.ask.clone()).take(8).collect();
        if self.looking_up || some.is_empty() {
            return Task::none();
        }
        self.looking_up = true;
        Task::perform(catalog::look_up(some), Message::LookedUp)
    }

    /// Looks through the library for its languages, and fetches a font for
    /// any the system can't show.
    fn survey(&self) -> Task<Message> {
        let songs: Vec<Query> = self.library.iter().map(|s| Query::from(&s.track)).collect();
        Task::perform(async move { tokio::task::spawn_blocking(move || lyrics::languages_of(&songs)).await.unwrap_or_default() }, Message::Languages)
    }

    // ── Playing ──────────────────────────────────────────────────────────────

    fn play_list(&mut self, songs: Vec<SongRef>, from: Option<&Path>, shuffled: bool) -> Task<Message> {
        if songs.is_empty() {
            return Task::none();
        }
        self.unshuffled = None;
        self.queue = songs;
        let start = from.and_then(|p| self.queue.iter().position(|s| s.path() == p));
        if shuffled || self.shuffle {
            self.shuffle = true;
            self.tell(MprisUpdate::Shuffle(true));
            self.shuffle_rest(start);
            return self.start(0);
        }
        self.start(start.unwrap_or(0))
    }

    /// Shuffles the queue behind `first` (a song that plays at once), or all
    /// of it, remembering the order it had.
    fn shuffle_rest(&mut self, first: Option<usize>) {
        use rand::seq::SliceRandom;
        self.unshuffled = Some(self.queue.clone());
        let head = first.map(|i| self.queue.remove(i));
        self.queue.shuffle(&mut rand::thread_rng());
        if let Some(h) = head {
            self.queue.insert(0, h);
        }
        self.pos = 0;
    }

    fn start(&mut self, pos: usize) -> Task<Message> {
        let Some(song) = self.queue.get(pos).cloned() else { return Task::none() };
        self.pos = pos;
        let path = song.path().to_path_buf();
        self.audio.send(AudioCommand::Play(path.clone()));
        self.state = PlaybackState::Playing;
        self.lyrics_offset = persist::lyrics_offset(&path);
        self.screen.blank();
        self.video = VideoState::Idle;
        self.video_retry = false;

        persist::add_to_recently_played(path.clone());
        self.plays.insert(path.clone(), persist::increment_play_count(path.clone()));
        if matches!(self.page, Page::Recent | Page::MostPlayed) {
            self.refresh();
        }

        self.current = Some(song.clone());
        self.tell_track(None);
        self.tell(MprisUpdate::Status(PlaybackStatus::Playing));
        let _ = self.tray_tx.send(format!("{} — {}", song.title, song.artist));
        if self.cfg.notifications {
            spawn_detached(std::process::Command::new("notify-send").args([
                APP_NAME,
                &format!("{} — {}", song.title, song.artist),
                "--icon=tort-music-player",
                "--expire-time=3000",
                "--urgency=low",
            ]));
        }
        Task::batch([find_cover(path), self.find_lyrics(), self.sync_video()])
    }

    fn tell_track(&self, art_url: Option<String>) {
        if let Some(s) = &self.current {
            self.tell(MprisUpdate::Metadata {
                title: s.title.clone(),
                artist: s.artist.clone(),
                album: s.album.clone(),
                duration_us: s.track.duration.as_micros() as i64,
                art_url,
            });
        }
    }

    fn pause(&mut self) {
        self.audio.send(AudioCommand::Pause);
        self.state = PlaybackState::Paused;
        self.tell(MprisUpdate::Status(PlaybackStatus::Paused));
    }

    fn resume(&mut self) {
        self.audio.send(AudioCommand::Resume);
        self.state = PlaybackState::Playing;
        self.tell(MprisUpdate::Status(PlaybackStatus::Playing));
    }

    fn stop(&mut self) {
        self.audio.send(AudioCommand::Stop);
        self.state = PlaybackState::Stopped;
        self.tell(MprisUpdate::Status(PlaybackStatus::Stopped));
    }

    fn toggle_play(&mut self) -> Task<Message> {
        match self.state {
            PlaybackState::Playing => self.pause(),
            PlaybackState::Paused => self.resume(),
            PlaybackState::Stopped if !self.queue.is_empty() => return self.start(self.pos),
            PlaybackState::Stopped => {
                let songs = if self.list.is_empty() { self.library.clone() } else { self.list.clone() };
                let from = self.selected.first().cloned();
                return self.play_list(songs, from.as_deref(), false);
            }
        }
        Task::none()
    }

    /// The next song; `by_itself` when the last one ended.
    fn next(&mut self, by_itself: bool) -> Task<Message> {
        if by_itself && self.repeat == Repeat::One {
            return self.start(self.pos);
        }
        if self.pos + 1 < self.queue.len() {
            return self.start(self.pos + 1);
        }
        if self.queue.is_empty() || (by_itself && self.repeat == Repeat::Off) {
            self.stop();
            return Task::none();
        }
        self.start(0)
    }

    fn previous(&mut self) -> Task<Message> {
        // As everywhere: back to the start of the song first.
        if self.clock.position() > Duration::from_secs(3) || self.queue.len() < 2 {
            self.audio.send(AudioCommand::Seek(Duration::ZERO));
            return Task::none();
        }
        self.start(if self.pos == 0 { self.queue.len() - 1 } else { self.pos - 1 })
    }

    fn set_volume(&mut self, v: f32) {
        self.volume = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if self.volume > 0.0 {
            self.unmuted = self.volume;
        }
        self.audio.send(AudioCommand::SetVolume(self.volume));
        self.tell(MprisUpdate::Volume(self.volume as f64));
    }

    /// Everything the lyrics view still needs for the playing song.
    fn find_lyrics(&mut self) -> Task<Message> {
        let Some(song) = &self.current else { return Task::none() };
        if self.panel != Some(Panel::Lyrics) && !self.now_open {
            return Task::none();
        }
        let q = Query::from(&song.track);
        Task::batch(self.book.needed(&q).into_iter().map(|job| Task::perform(job.run(), Message::LyricsReady)))
    }

    fn set_offset(&mut self, secs: f32) {
        let Some(path) = self.current.as_ref().map(|s| s.path().to_path_buf()) else { return };
        if self.book.sheet(&path).is_some_and(|s| s.lyrics.is_synced()) {
            // Tenths of a second: finer than anyone can hear, and tidy to show.
            self.lyrics_offset = (secs * 10.0).round() / 10.0;
            persist::set_lyrics_offset(path, self.lyrics_offset);
        }
    }

    // ── Video ────────────────────────────────────────────────────────────────

    /// Brings the picture in line with what is asked for: on, off, which
    /// quality. Decodes only while it can be seen.
    fn sync_video(&mut self) -> Task<Message> {
        if !(self.video_on && self.sees_now_playing()) {
            self.screen.play(None);
            return Task::none();
        }
        let Some(id) = self.current.as_ref().and_then(|s| s.track.yt_id.clone()) else {
            self.screen.play(None);
            return Task::none();
        };
        match &self.video {
            VideoState::Ready(info) => {
                if let Some(format) = video::pick(&info.formats, self.cfg.video_quality, self.video_height()) {
                    self.screen.play(Some(Source {
                        format: format.clone(),
                        pixels: Pixels::Nv12,
                        hardware: self.cfg.video_hardware,
                        delay_ms: self.cfg.video_delay_ms,
                    }));
                } else {
                    self.video = VideoState::Failed("This song has no video".into());
                }
                Task::none()
            }
            VideoState::Idle => {
                self.video = VideoState::Loading;
                look_up_video(id)
            }
            VideoState::Loading | VideoState::Failed(_) => Task::none(),
        }
    }

    // ── Songs by path ────────────────────────────────────────────────────────

    fn songs(&self, paths: &[PathBuf]) -> Vec<SongRef> {
        paths.iter().filter_map(|p| self.song(p).cloned()).collect()
    }

    fn go(&mut self, page: Page) -> Task<Message> {
        self.menu = None;
        self.now_open = false;
        let video = self.sync_video();
        if page == self.page {
            return video;
        }
        // Moving within the settings, or typing a search, isn't a step.
        if !matches!((&self.page, &page), (Page::Settings(_), Page::Settings(_)) | (Page::Search, Page::Search)) {
            self.back.push(std::mem::replace(&mut self.page, page));
            self.forward.clear();
        } else {
            self.page = page;
        }
        Task::batch([video, self.arrived()])
    }

    fn arrived(&mut self) -> Task<Message> {
        self.reverted = None;
        self.selected.clear();
        self.sort = persist::get(|db| db.sorts.get(&self.page.key()).copied());
        if self.page != Page::Search {
            self.query.clear();
        }
        self.refresh();
        let top = self.to_the_top();
        if let Page::Settings(section) = self.page {
            self.section = section;
            if self.fonts.is_empty() {
                return Task::batch([top, Task::perform(installed_fonts(), Message::Fonts)]);
            }
        }
        top
    }

    fn to_the_top(&mut self) -> Task<Message> {
        self.scroll = 0.0;
        iced::widget::operation::scroll_to(LIST_ID, iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 })
    }

    fn click(&mut self, path: PathBuf) -> Task<Message> {
        let double = self.last_click.take().is_some_and(|(p, at)| p == path && at.elapsed() < Duration::from_millis(350));
        if double {
            return self.update(Message::PlayFrom(self.page.clone(), Some(path)));
        }
        self.last_click = Some((path.clone(), Instant::now()));
        if self.modifiers.command() {
            match self.selected.iter().position(|p| *p == path) {
                Some(i) => {
                    self.selected.remove(i);
                }
                None => self.selected.push(path.clone()),
            }
        } else if self.modifiers.shift() {
            let at = |p: &Path| self.list.iter().position(|s| s.path() == p);
            if let (Some(a), Some(b)) = (self.anchor.as_deref().and_then(at), at(&path)) {
                self.selected = self.list[a.min(b)..=a.max(b)].iter().map(|s| s.path().to_path_buf()).collect();
                return Task::none();
            }
            self.selected = vec![path.clone()];
        } else {
            self.selected = vec![path.clone()];
        }
        self.anchor = Some(path);
        Task::none()
    }

    /// Moves the selection up or down the list and keeps it in view.
    fn step_selection(&mut self, by: isize) -> Task<Message> {
        if self.list.is_empty() || self.now_open {
            return Task::none();
        }
        let at = self.selected.last().and_then(|p| self.list.iter().position(|s| s.path() == p));
        let to = at.map_or(0, |i| (i as isize + by).clamp(0, self.list.len() as isize - 1) as usize);
        let path = self.list[to].path().to_path_buf();
        self.selected = vec![path.clone()];
        self.anchor = Some(path);
        let (top, bottom) = crate::ui::views::songs::row_span(self, to);
        let height = crate::ui::views::songs::list_height(self);
        let y = if top < self.scroll {
            top
        } else if bottom > self.scroll + height {
            bottom - height
        } else {
            return Task::none();
        };
        self.scroll = y;
        iced::widget::operation::scroll_to(LIST_ID, iced::widget::scrollable::AbsoluteOffset { x: 0.0, y })
    }

    // ── Playlist imports ─────────────────────────────────────────────────────

    /// Makes a playlist named after `stem` (never replacing one) from `rows`:
    /// songs already in the library are added now, the rest are downloaded
    /// one by one from `link(row)` and added when all are done.
    fn begin_import(&mut self, stem: String, rows: Vec<crate::playlist_io::Row>, link: impl Fn(&crate::playlist_io::Row) -> String) -> Task<Message> {
        if self.import_job.is_some() {
            self.say("An import is already running");
            return Task::none();
        }
        let existing: HashSet<String> = persist::playlist_names().into_iter().collect();
        let name = (1..).map(|n| if n == 1 { stem.clone() } else { format!("{stem} ({n})") }).find(|n| !existing.contains(n)).unwrap_or(stem);
        let have: HashSet<&str> = self.library.iter().filter_map(|s| s.track.yt_id.as_deref()).collect();
        let mut queued = HashSet::new();
        let pending: VecDeque<String> =
            rows.iter().filter(|r| !r.id.is_empty() && !have.contains(r.id.as_str()) && queued.insert(r.id.clone())).map(&link).collect();
        let paths = self.import_paths(&rows);
        let found = paths.len();
        persist::write(|db| db.playlists.insert(name.clone(), paths));
        if pending.is_empty() {
            self.say(format!("Imported “{name}” ({found} songs)"));
            return self.go(Page::Playlist(name));
        }
        let total = pending.len();
        self.import_job = Some(ImportJob { name, rows, pending, total, done: 0, failed: 0 });
        Task::done(Message::ImportNext)
    }

    /// A playlist file's songs, in file order: matched by YouTube id, or by
    /// title and artist for songs that didn't come from YouTube.
    fn import_paths(&self, rows: &[crate::playlist_io::Row]) -> Vec<PathBuf> {
        rows.iter()
            .filter_map(|r| {
                self.library.iter().map(|s| &s.track).find(|t| {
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

    /// Loads the large cover of the selected YouTube result, if not shown yet.
    fn yt_preview(&self) -> Task<Message> {
        let Some(Dialog::Youtube(d)) = &self.dialog else { return Task::none() };
        let Some(r) = d.selected.and_then(|i| d.results.get(i)) else { return Task::none() };
        if d.preview.as_ref().is_some_and(|(id, _)| *id == r.id) {
            return Task::none();
        }
        let id = r.id.clone();
        Task::perform(
            async move {
                let bytes = crate::youtube::thumbnail_large(id.clone()).await;
                (id, tokio::task::spawn_blocking(move || bytes.as_deref().and_then(|b| wide_image(b, 640, 360))).await.ok().flatten())
            },
            |(id, handle)| Message::YtPreview(id, handle),
        )
    }

    // ── Update ───────────────────────────────────────────────────────────────

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // ── Playback ──
            Message::PlayPause => return self.toggle_play(),
            Message::Next => return self.next(false),
            Message::Previous => return self.previous(),
            Message::Seek(to) => self.audio.send(AudioCommand::Seek(to)),
            Message::SeekBy(secs) => {
                let Some(song) = &self.current else { return Task::none() };
                let total = Some(self.clock.duration()).filter(|d| !d.is_zero()).unwrap_or(song.track.duration);
                let at = self.clock.position().as_secs_f64() + secs as f64;
                self.audio.send(AudioCommand::Seek(Duration::from_secs_f64(at.clamp(0.0, (total.as_secs_f64() - 0.5).max(0.0)))));
            }
            Message::Volume(v) => self.set_volume(v),
            Message::VolumeBy(d) => {
                self.set_volume(self.volume + d);
                self.save_state();
            }
            Message::SaveState => self.save_state(),
            Message::Mute => self.set_volume(if self.volume > 0.0 { 0.0 } else { self.unmuted }),
            Message::Shuffle => {
                self.shuffle = !self.shuffle;
                if self.shuffle {
                    if !self.queue.is_empty() {
                        let playing = self.pos;
                        self.shuffle_rest(Some(playing));
                    }
                } else if let Some(order) = self.unshuffled.take() {
                    // Songs added meanwhile stay, at the end.
                    let extra: Vec<SongRef> = self.queue.iter().filter(|s| !order.iter().any(|o| o.path() == s.path())).cloned().collect();
                    let kept = |s: &SongRef| self.queue.iter().any(|q| q.path() == s.path());
                    let order: Vec<SongRef> = order.into_iter().filter(kept).chain(extra).collect();
                    self.pos = self.current.as_ref().and_then(|c| order.iter().position(|s| s.path() == c.path())).unwrap_or(0);
                    self.queue = order;
                }
                self.tell(MprisUpdate::Shuffle(self.shuffle));
            }
            Message::CycleRepeat => {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.tell(MprisUpdate::Loop(self.loop_status()));
            }
            Message::PlayFrom(page, path) => {
                self.menu = None;
                let songs = if page == self.page { self.list.clone() } else { self.songs_of(&page) };
                return self.play_list(songs, path.as_deref(), false);
            }
            Message::ShufflePage(page) => {
                self.menu = None;
                let songs = self.songs_of(&page);
                return self.play_list(songs, None, true);
            }
            Message::PlayNext(paths) => {
                self.menu = None;
                let songs = self.songs(&paths);
                if self.current.is_none() {
                    return self.play_list(songs, None, false);
                }
                let at = (self.pos + 1).min(self.queue.len());
                self.say(count(songs.len(), "song plays next", "songs play next"));
                self.queue.splice(at..at, songs);
            }
            Message::Enqueue(paths) => {
                self.menu = None;
                let songs = self.songs(&paths);
                if self.current.is_none() {
                    return self.play_list(songs, None, false);
                }
                self.say(count(songs.len(), "song added to the queue", "songs added to the queue"));
                self.queue.extend(songs);
            }
            Message::QueueJump(i) => return self.start(i),
            Message::QueueRemove(i) => {
                if i != self.pos && i < self.queue.len() {
                    self.queue.remove(i);
                    if i < self.pos {
                        self.pos -= 1;
                    }
                }
            }
            Message::QueueClear => self.queue.truncate(self.pos + 1),

            // ── Getting around ──
            Message::Go(page) => return self.go(page),
            Message::Back => {
                if self.now_open {
                    return self.update(Message::ToggleNowPlaying);
                }
                if let Some(page) = self.back.pop() {
                    self.forward.push(std::mem::replace(&mut self.page, page));
                    return self.arrived();
                }
            }
            Message::Forward => {
                if let Some(page) = self.forward.pop() {
                    self.back.push(std::mem::replace(&mut self.page, page));
                    return self.arrived();
                }
            }
            Message::ToggleNowPlaying => {
                self.menu = None;
                if !self.now_open && self.current.is_none() {
                    return Task::none();
                }
                self.now_open = !self.now_open;
                if self.now_open && self.panel.is_none() {
                    self.panel = Some(Panel::Lyrics);
                }
                let leave = if self.fullscreen && !self.now_open { self.set_fullscreen(false) } else { Task::none() };
                return Task::batch([leave, self.sync_video(), self.find_lyrics()]);
            }
            Message::ShowPanel(_) if self.current.is_none() => {}
            Message::ShowPanel(p) => {
                self.panel = if self.panel == Some(p) { None } else { Some(p) };
                self.save_state();
                return self.find_lyrics();
            }
            Message::Search(q) => {
                self.query = q;
                if self.query.trim().is_empty() {
                    if self.page == Page::Search {
                        return self.update(Message::Back);
                    }
                    return Task::none();
                }
                if self.page != Page::Search {
                    self.now_open = false;
                    self.back.push(std::mem::replace(&mut self.page, Page::Search));
                    self.forward.clear();
                    self.sort = None;
                }
                self.refresh();
                return Task::batch([self.to_the_top(), self.sync_video()]);
            }
            Message::SearchIn(f) => {
                self.field = f;
                self.refresh();
            }
            Message::FocusSearch => {
                let back = if self.now_open { self.update(Message::ToggleNowPlaying) } else { Task::none() };
                return Task::batch([back, iced::widget::operation::focus(SEARCH_ID), iced::widget::operation::select_all(SEARCH_ID)]);
            }
            Message::Resized(size) => {
                self.window = size;
                self.save_state();
                return self.sync_video();
            }
            Message::DragStart(d) => self.dragging = Some(d),
            Message::DragTo(x) => {
                let from_right = self.window.width - x;
                match self.dragging {
                    Some(Drag::Sidebar) => self.sidebar_width = x.clamp(180.0, 400.0),
                    Some(Drag::Panel) => {
                        let left = self.cfg.panel_side == "left" && !self.now_open;
                        let w = if left { x - self.sidebar_space() } else { from_right };
                        self.panel_width = w.clamp(280.0, (self.window.width * 0.6).max(300.0));
                    }
                    None => {}
                }
            }
            Message::DragEnd => {
                self.dragging = None;
                self.save_state();
            }
            Message::Scrolled(y) => self.scroll = y,
            Message::Modifiers(m) => self.modifiers = m,
            Message::Key(key, mods) => {
                self.modifiers = mods;
                return self.key(key, mods);
            }
            Message::Escape => {
                if self.menu.take().is_some() {
                } else if self.dialog.take().is_some() {
                } else if self.fullscreen {
                    return self.set_fullscreen(false);
                } else if self.now_open {
                    return self.update(Message::ToggleNowPlaying);
                } else if self.page == Page::Search {
                    return self.update(Message::Search(String::new()));
                } else {
                    self.selected.clear();
                }
            }
            Message::OpenMenu(menu) => {
                // A right click on a song outside the selection moves it there.
                let menu = match menu {
                    Menu::Songs(paths) => {
                        if paths.iter().any(|p| self.selected.contains(p)) {
                            Menu::Songs(self.selected.clone())
                        } else {
                            if self.page.is_list() && !self.now_open {
                                self.selected = paths.clone();
                            }
                            Menu::Songs(paths)
                        }
                    }
                    m => m,
                };
                self.menu = Some((menu, *POINTER.lock().unwrap()));
            }
            Message::CloseMenu => self.menu = None,
            Message::OpenDialog(d) => {
                self.menu = None;
                self.dialog = Some(d);
                return iced::widget::operation::focus(DIALOG_ID);
            }
            Message::CloseDialog => self.dialog = None,

            // ── Library ──
            Message::Scanned(tracks) => {
                let page = self.set_library(tracks);
                return Task::batch([page, self.survey(), self.look_up_albums()]);
            }
            Message::Rescan => {
                self.say("Looking for new songs…");
                return self.scan();
            }
            Message::Languages(found) => {
                // Kanji in titles alone: whichever the library has more of.
                let songs = |l: &str| found.iter().find(|(c, _)| *c == l).map_or(0, |(_, n)| *n);
                icons::set_default_han(if songs("zh") > songs("ja") { icons::Han::Chinese } else { icons::Han::Japanese });
                self.languages = found.clone();
                return Task::batch(found.into_iter().map(|(l, _)| {
                    Task::perform(crate::lang::missing_font(l), |f| f).then(|font| match font {
                        Some(bytes) => iced::font::load(bytes).map(|_| Message::Loaded),
                        None => Task::none(),
                    })
                }));
            }
            Message::Click(path) => return self.click(path),
            Message::SelectAll => self.selected = self.list.iter().map(|s| s.path().to_path_buf()).collect(),
            Message::Like(paths) => {
                self.menu = None;
                // Several at once: like them all unless all are liked.
                let on = !paths.iter().all(|p| self.is_liked(p));
                persist::write(|db| {
                    for p in &paths {
                        if on { db.favorites.insert(p.clone()) } else { db.favorites.remove(p) };
                    }
                });
                for p in paths {
                    if on { self.liked.insert(p) } else { self.liked.remove(&p) };
                }
                if self.page == Page::Liked {
                    self.refresh();
                }
            }
            Message::SortBy(col) => {
                self.sort = match self.sort {
                    Some((c, true)) if c == col => Some((col, false)),
                    Some((c, false)) if c == col => None,
                    _ => Some((col, true)),
                };
                if self.page != Page::Search {
                    let key = self.page.key();
                    persist::write(|db| match self.sort {
                        Some(sort) => db.sorts.insert(key, sort),
                        None => db.sorts.remove(&key),
                    });
                }
                self.refresh();
            }
            Message::GroupByAlbum => {
                self.menu = None;
                self.grouped = !self.grouped;
                persist::write(|db| db.group_by_album = self.grouped);
                self.refresh();
            }
            Message::ToggleColumn(col) => persist::write(|db| {
                if !db.table_columns.contains(&col) {
                    db.table_columns.push(col);
                } else if db.table_columns.len() > 1 {
                    db.table_columns.retain(|&c| c != col);
                }
            }),
            Message::MoveColumn(col, left) => persist::write(|db| {
                let cols = &mut db.table_columns;
                if let Some(i) = cols.iter().position(|&c| c == col) {
                    let j = if left { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < cols.len()) };
                    if let Some(j) = j {
                        cols.swap(i, j);
                    }
                }
            }),
            Message::Hide(page) => {
                self.menu = None;
                let entry = match page {
                    Page::Artist(a) => (a, true),
                    Page::Album(a) => (a, false),
                    _ => return Task::none(),
                };
                persist::write(|db| db.hidden_artists_albums.push(entry.clone()));
                self.hidden.push(entry);
                self.regroup();
            }
            Message::Unhide => {
                self.hidden.clear();
                persist::write(|db| db.hidden_artists_albums.clear());
                self.regroup();
            }
            Message::OpenFolder(path) => {
                self.menu = None;
                if let Some(dir) = path.parent() {
                    spawn_detached(std::process::Command::new("xdg-open").arg(dir));
                }
            }
            Message::CopyLink(link) => {
                self.menu = None;
                self.say("Link copied");
                return iced::clipboard::write(link);
            }
            Message::AskDelete(paths) => {
                self.menu = None;
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::Delete(paths));
                }
            }
            Message::Delete => {
                let Some(Dialog::Delete(paths)) = self.dialog.take() else { return Task::none() };
                return self.delete(paths);
            }
            Message::DeleteGroup(songs_too) => {
                let Some(Dialog::DeleteGroup(page)) = self.dialog.take() else { return Task::none() };
                if songs_too {
                    let paths = self.songs_of(&page).iter().map(|s| s.path().to_path_buf()).collect();
                    return self.delete(paths);
                }
                let Some((kind, name)) = page.album_or_genre() else { return Task::none() };
                catalog::delete(kind, name);
                self.say(format!("Deleted “{name}”. Its songs are still in your library."));
                return self.rename_songs();
            }
            Message::BringBackDeleted => {
                catalog::bring_back_deleted();
                return self.rename_songs();
            }
            Message::LookedUp(result) => {
                self.looking_up = false;
                let page = self.rename_songs();
                // Without a connection, an hour later or after the next scan.
                let more = if result.is_ok() { self.look_up_albums() } else { Task::none() };
                return Task::batch([page, more]);
            }
            Message::EveryHour => {
                crate::deleted::purge_expired();
                self.asked.clear();
                return self.look_up_albums();
            }
            Message::PictureWanted(picture) => {
                if !picture.is_due() || !self.asked.insert(picture.clone()) {
                    return Task::none();
                }
                return Task::perform(picture.clone().fetch(), move |_| Message::PictureReady(picture.clone()));
            }
            Message::PictureReady(picture) => {
                for large in [false, true] {
                    self.thumbs.remove(&(picture.file(), large));
                }
                self.regroup();
            }
            Message::ShowCover(artist, on) => {
                self.menu = None;
                persist::write(|db| {
                    let artist = artist.to_lowercase();
                    if on { db.covers_for_artists.insert(artist) } else { db.covers_for_artists.remove(&artist) }
                });
                self.regroup();
            }
            Message::ThumbWanted(path, large) => {
                let key = (path.clone(), large);
                if self.thumbs.contains_key(&key) {
                    return Task::none();
                }
                self.thumbs.insert(key.clone(), None);
                self.thumb_order.push_back(key);
                // Some 130 MB, enough for several screens; the oldest go first.
                // (A large one takes as much room as 14 small ones.)
                let room = |(_, large): &(PathBuf, bool)| if *large { 14 } else { 1 };
                while self.thumb_order.iter().map(room).sum::<usize>() > 3500 {
                    if let Some(old) = self.thumb_order.pop_front() {
                        self.thumbs.remove(&old);
                    }
                }
                return Task::perform(
                    async move {
                        static A_FEW: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
                        let _turn = A_FEW.acquire().await;
                        let p = path.clone();
                        (path, tokio::task::spawn_blocking(move || make_thumb(&p, large)).await.ok().flatten())
                    },
                    move |(path, handle)| Message::ThumbReady(path, large, handle),
                );
            }
            Message::ThumbReady(path, large, handle) => {
                if let Some(slot) = self.thumbs.get_mut(&(path, large)) {
                    *slot = handle;
                }
            }
            Message::CoverReady(path, cover) => {
                if self.is_current(&path) {
                    self.tell_track(cover.as_ref().and_then(|c| c.url.clone()));
                    self.cover = cover;
                    if self.cfg.accent == "cover" {
                        self.apply_look();
                    }
                }
            }

            Message::ClearStatus => {
                if self.status.as_ref().is_some_and(|(_, until)| Instant::now() >= *until) {
                    self.status = None;
                }
            }

            // ── Playlists ──
            Message::AskNew(songs) => {
                let name = match &songs[..] {
                    [one] => self.song(one).map(|s| s.title.clone()).unwrap_or_default(),
                    _ => String::new(),
                };
                return self.update(Message::OpenDialog(Dialog::Playlist(PlaylistDialog::New { name, songs })));
            }
            Message::AskAdd(songs) => {
                if persist::playlist_names().is_empty() {
                    return self.update(Message::AskNew(songs));
                }
                return self.update(Message::OpenDialog(Dialog::Playlist(PlaylistDialog::Add { songs })));
            }
            Message::AskDeletePlaylist(name) => return self.update(Message::OpenDialog(Dialog::Playlist(PlaylistDialog::Delete { name }))),
            Message::AskRename(old) => return self.update(Message::OpenDialog(Dialog::Playlist(PlaylistDialog::Rename { name: old.clone(), old }))),
            Message::PlaylistName(v) => {
                if let Some(Dialog::Playlist(PlaylistDialog::New { name, .. } | PlaylistDialog::Rename { name, .. })) = &mut self.dialog {
                    *name = v;
                }
            }
            Message::PlaylistSubmit => {
                let Some(Dialog::Playlist(d)) = self.dialog.clone() else { return Task::none() };
                let taken = |n: &str| persist::playlist_names().iter().any(|p| p == n);
                match d {
                    PlaylistDialog::New { name, songs } => {
                        let name = name.trim().to_string();
                        if name.is_empty() {
                            return Task::none();
                        }
                        if taken(&name) {
                            self.say(format!("There is already a playlist called “{name}”"));
                            return Task::none();
                        }
                        persist::write(|db| db.playlists.insert(name.clone(), songs));
                        self.dialog = None;
                        return self.go(Page::Playlist(name));
                    }
                    PlaylistDialog::Rename { old, name } => {
                        let name = name.trim().to_string();
                        if name.is_empty() || (name != old && taken(&name)) {
                            return Task::none();
                        }
                        persist::rename_playlist(old.clone(), name.clone());
                        for p in self.back.iter_mut().chain(&mut self.forward).chain([&mut self.page]) {
                            if *p == Page::Playlist(old.clone()) {
                                *p = Page::Playlist(name.clone());
                            }
                        }
                        self.dialog = None;
                        self.refresh();
                    }
                    PlaylistDialog::Delete { name } => {
                        self.dialog = None;
                        persist::delete_playlist(name.clone());
                        self.back.retain(|p| *p != Page::Playlist(name.clone()));
                        self.forward.retain(|p| *p != Page::Playlist(name.clone()));
                        self.say(format!("Deleted the playlist “{name}”"));
                        if self.page == Page::Playlist(name) {
                            self.page = self.back.pop().unwrap_or(Page::Home);
                            return self.arrived();
                        }
                    }
                    PlaylistDialog::Add { .. } => {}
                }
            }
            Message::AddTo(playlist) => {
                let Some(Dialog::Playlist(PlaylistDialog::Add { songs })) = self.dialog.take() else { return Task::none() };
                self.say(format!("{} to “{playlist}”", count(songs.len(), "song added", "songs added")));
                for s in songs {
                    persist::add_to_playlist(playlist.clone(), s);
                }
                self.refresh();
            }
            Message::RemoveFrom(playlist, paths) => {
                self.menu = None;
                persist::write(|db| {
                    if let Some(l) = db.playlists.get_mut(&playlist) {
                        l.retain(|p| !paths.contains(p));
                    }
                });
                self.selected.clear();
                self.refresh();
            }
            Message::Export(name) => {
                self.menu = None;
                let songs = self.songs_of(&Page::Playlist(name.clone()));
                let csv = crate::playlist_io::to_csv(songs.iter().map(|s| &s.track));
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new().set_file_name(format!("{name}.csv")).add_filter("Playlist (CSV)", &["csv"]).save_file().await;
                        (csv, picked.map(|h| h.path().to_path_buf()))
                    },
                    |(csv, path)| Message::ExportTo(csv, path),
                );
            }
            Message::ExportTo(csv, path) => {
                if let Some(path) = path {
                    let shown = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.say(match std::fs::write(&path, csv) {
                        Ok(()) => format!("Saved {shown}"),
                        Err(e) => format!("Couldn't save {shown}: {e}"),
                    });
                }
            }
            Message::Import => {
                self.menu = None;
                return Task::perform(
                    async { rfd::AsyncFileDialog::new().add_filter("Playlist (CSV)", &["csv", "txt"]).pick_file().await.map(|h| h.path().to_path_buf()) },
                    Message::ImportFrom,
                );
            }
            Message::ImportFrom(path) => {
                let Some(path) = path else { return Task::none() };
                let rows = match std::fs::read_to_string(&path) {
                    Ok(text) => crate::playlist_io::parse_csv(&text),
                    Err(e) => {
                        self.say(format!("Couldn't read that file: {e}"));
                        return Task::none();
                    }
                };
                if rows.is_empty() {
                    self.say("No songs in that file");
                    return Task::none();
                }
                // Named after the file, never replacing an existing playlist.
                let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Imported".into());
                return self.begin_import(stem, rows, |r| format!("https://www.youtube.com/watch?v={}", r.id));
            }
            Message::ImportNext => {
                let Some(job) = self.import_job.as_mut() else { return Task::none() };
                return match job.pending.pop_front() {
                    Some(link) => Task::perform(async move { crate::youtube::download(&link).await }, Message::ImportDownloaded),
                    // All fetched: rescan, then link the new files.
                    None => {
                        let dir = self.cfg.music_path();
                        Task::perform(async move { tokio::task::spawn_blocking(move || scan_folder(&dir)).await.unwrap_or_default() }, Message::ImportScanned)
                    }
                };
            }
            Message::ImportDownloaded(result) => {
                if let Some(job) = self.import_job.as_mut() {
                    match result {
                        Ok(_) => job.done += 1,
                        Err(_) => job.failed += 1,
                    }
                }
                return Task::done(Message::ImportNext);
            }
            Message::ImportScanned(tracks) => {
                let survey = self.update(Message::Scanned(tracks));
                if let Some(job) = self.import_job.take() {
                    let paths = self.import_paths(&job.rows);
                    let n = paths.len();
                    persist::write(|db| db.playlists.insert(job.name.clone(), paths));
                    self.say(match job.failed {
                        0 => format!("Imported “{}” ({n} songs)", job.name),
                        f => format!("Imported “{}” ({n} songs; {f} couldn't be downloaded)", job.name),
                    });
                    self.refresh();
                }
                return survey;
            }
            Message::SendToBot(name) => {
                self.menu = None;
                let songs = self.songs_of(&Page::Playlist(name.clone()));
                let tracks: Vec<&Track> = songs.iter().map(|s| &s.track).collect();
                let dir = config::expand_tilde(&self.cfg.bot_data_dir);
                self.say(match crate::bot_exchange::export_playlist(&dir, &name, &tracks) {
                    Ok(r) if r.skipped > 0 => {
                        format!("Sent “{name}” to the Discord bot: {} songs ({} skipped: not from YouTube). It loads when the bot next starts.", r.written, r.skipped)
                    }
                    Ok(r) => format!("Sent “{name}” to the Discord bot: {} songs. It loads when the bot next starts.", r.written),
                    Err(e) => e,
                });
            }
            Message::GetFromBot => {
                self.menu = None;
                match crate::bot_exchange::read_queue(&config::expand_tilde(&self.cfg.bot_data_dir)) {
                    Ok((name, rows)) if !rows.is_empty() => return self.begin_import(name, rows, |r| format!("https://www.youtube.com/watch?v={}", r.id)),
                    Ok(_) => self.say("The Discord bot's queue is empty"),
                    Err(e) => self.say(e),
                }
            }

            // ── Tags ──
            Message::EditTags(paths) => {
                let songs = self.songs(&paths);
                let Some(first) = songs.first() else { return Task::none() };
                let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                let of = |s: &SongRef, tag: Tag| match tag {
                    Tag::Title => s.track.title.clone(),
                    Tag::Artist => s.track.artist.clone(),
                    Tag::Album => s.album.clone(),
                    Tag::Genre => s.genre.clone(),
                    Tag::Year => number(s.track.year),
                    Tag::Track => number(s.track.track_number),
                    Tag::Disc => number(s.track.disc_number),
                    Tag::Cover => String::new(),
                };
                // For several songs, only what they have in common.
                let values = TAGS.iter().map(|&(t, _)| (t, if songs.iter().all(|s| of(s, t) == of(first, t)) { of(first, t) } else { String::new() })).collect();
                return self.update(Message::OpenDialog(Dialog::Tags(TagEditor { songs: paths, values, changed: HashSet::new(), whole_album: false })));
            }
            Message::TagValue(tag, v) => {
                if let Some(Dialog::Tags(d)) = &mut self.dialog {
                    d.values.insert(tag, v);
                    d.changed.insert(tag);
                }
            }
            Message::TagOn(tag, on) => {
                if let Some(Dialog::Tags(d)) = &mut self.dialog {
                    if on { d.changed.insert(tag) } else { d.changed.remove(&tag) };
                }
            }
            Message::TagAlbum(on) => {
                if let Some(Dialog::Tags(d)) = &mut self.dialog {
                    d.whole_album = on;
                }
            }
            Message::TagSearchCover => {
                if let Some(Dialog::Tags(d)) = &self.dialog {
                    let q = url_encode(&format!("{} {} album art", d.values[&Tag::Artist], d.values[&Tag::Album]));
                    spawn_detached(std::process::Command::new("xdg-open").arg(format!("https://www.google.com/search?q={q}&tbm=isch")));
                }
            }
            Message::TagSave => match self.dialog.take() {
                Some(Dialog::Tags(d)) if !d.changed.is_empty() => return self.save_tags(d),
                nothing_to_save => self.dialog = nothing_to_save,
            },

            // ── YouTube ──
            Message::OpenYoutube => {
                self.menu = None;
                self.dialog = Some(Dialog::Youtube(YtSearch { query: self.query.clone(), ..YtSearch::default() }));
                // Checked in the background: the first time takes a moment.
                return Task::batch([
                    iced::widget::operation::focus(DIALOG_ID),
                    Task::perform(
                        async { tokio::task::spawn_blocking(|| crate::youtube::preflight(&config::get())).await.ok().flatten() },
                        Message::YtChecked,
                    ),
                ]);
            }
            m @ (Message::YtChecked(_)
            | Message::YtQuery(_)
            | Message::YtSubmit
            | Message::YtResolved(_)
            | Message::YtSearched(_)
            | Message::YtSelect(_)
            | Message::YtDownload(_)
            | Message::YtDownloaded(_)
            | Message::YtDownloadAll
            | Message::YtThumb(..)
            | Message::YtPreview(..)) => return self.youtube(m),

            // ── Lyrics ──
            Message::LyricsReady(done) => {
                self.book.finish(done);
                return self.find_lyrics();
            }
            Message::LyricsSyncLine(line) => {
                // Delay everything so that this line starts now. Fixes lyrics
                // timed for a cut without the music video's intro.
                self.set_offset((self.clock.position().as_secs_f64() - line.as_secs_f64()) as f32);
            }
            Message::LyricsNudge(d) => self.set_offset(self.lyrics_offset + d),
            Message::LyricsReset => self.set_offset(0.0),
            Message::LyricsReload => {
                self.menu = None;
                if let Some(s) = &self.current {
                    self.book.forget(s.path());
                }
                return self.find_lyrics();
            }
            Message::RemoveLanguage(lang) => crate::lang::remove_download(lang),

            // ── Video ──
            Message::ShowVideo(on) => {
                if let (true, Some(why)) = (on, self.video_reason()) {
                    self.say(why);
                    return Task::none();
                }
                self.video_on = on;
                self.now_open = self.now_open || on;
                if on && matches!(self.video, VideoState::Failed(_)) {
                    self.video = VideoState::Idle; // asked for again: try again
                }
                return self.sync_video();
            }
            Message::VideoSoon => {
                if let (VideoState::Idle, Some(id)) = (&self.video, self.current.as_ref().and_then(|s| s.track.yt_id.clone())) {
                    self.video = VideoState::Loading;
                    return look_up_video(id);
                }
            }
            Message::VideoFound(id, result) => {
                if self.current.as_ref().and_then(|s| s.track.yt_id.as_ref()) != Some(&id) {
                    return Task::none();
                }
                self.video = match result {
                    Ok(info) if info.formats.is_empty() => VideoState::Failed("This song has no video".into()),
                    Ok(info) => VideoState::Ready(info),
                    Err(e) => VideoState::Failed(e),
                };
                let show = self.sync_video();
                // Have the next song's links at hand, so its video starts at once.
                let next = self.queue.get(self.pos + 1).and_then(|s| s.track.yt_id.clone());
                let ahead = match next.filter(|_| self.video_on) {
                    Some(id) => Task::perform(async move { video::info(&id).await.map(|_| ()) }, |_| Message::Loaded),
                    None => Task::none(),
                };
                return Task::batch([show, ahead]);
            }
            Message::VideoFailed(e) => {
                // Links go stale; new ones usually work.
                if let (false, Some(id)) = (self.video_retry, self.current.as_ref().and_then(|s| s.track.yt_id.clone())) {
                    self.video_retry = true;
                    video::forget(&id);
                    self.video = VideoState::Loading;
                    return look_up_video(id);
                }
                self.video = VideoState::Failed(e);
            }
            Message::Fullscreen => {
                if !self.now_open && self.current.is_some() {
                    self.now_open = true;
                }
                let full = self.set_fullscreen(!self.fullscreen);
                return Task::batch([full, self.sync_video(), self.find_lyrics()]);
            }
            Message::PointerMoved => {
                let was = std::mem::replace(&mut self.pointer, Instant::now());
                if !self.controls || was.elapsed() > Duration::from_millis(800) {
                    self.controls = true;
                    return hide_controls_later();
                }
            }
            Message::HideControls => {
                if self.fullscreen && self.pointer.elapsed() < Duration::from_millis(2400) {
                    return hide_controls_later();
                }
                self.controls = !self.fullscreen;
            }

            // ── Settings ──
            Message::Set(s) => return self.set(s),
            Message::PickFolder => {
                return Task::perform(async { rfd::AsyncFileDialog::new().pick_folder().await.map(|h| h.path().to_path_buf()) }, Message::PickedFolder)
            }
            Message::PickedFolder(Some(p)) => return self.set(Set::MusicDir(p.to_string_lossy().into())),
            Message::PickBackground => {
                return Task::perform(
                    async { rfd::AsyncFileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"]).pick_file().await.map(|h| h.path().to_path_buf()) },
                    Message::PickedBackground,
                )
            }
            Message::PickedBackground(Some(p)) => return self.set(Set::BackgroundImage(p.to_string_lossy().into())),
            Message::PickedFolder(None) | Message::PickedBackground(None) => {}
            Message::Fonts(f) => self.fonts = f,
            Message::Loaded | Message::Frame(_) => {}

            // ── The desktop ──
            Message::Audio(event) => match event {
                AudioEvent::TrackEnded => return self.next(true),
                AudioEvent::Error(e) => self.say(format!("Can't play this: {e}")),
                _ => {}
            },
            Message::Mpris(cmd) => match cmd {
                MprisCommand::Play if self.state == PlaybackState::Paused => self.resume(),
                MprisCommand::Play if self.state == PlaybackState::Stopped => return self.toggle_play(),
                MprisCommand::Pause if self.is_playing() => self.pause(),
                MprisCommand::PlayPause => return self.toggle_play(),
                MprisCommand::Next => return self.next(false),
                MprisCommand::Previous => return self.previous(),
                MprisCommand::Stop => self.stop(),
                _ => {}
            },
            Message::Tray(command) => {
                use crate::tray::TrayCommand;
                match command {
                    TrayCommand::PlayPause => return self.toggle_play(),
                    TrayCommand::Next => return self.next(false),
                    TrayCommand::Previous => return self.previous(),
                    TrayCommand::ShowWindow => return show_window(),
                    TrayCommand::Quit => return iced::exit(),
                }
            }
            Message::CheckTheme => {
                let now = theme::read_current_theme_name();
                if !now.is_empty() && now != self.theme_name {
                    self.theme_name = now;
                    self.apply_look();
                }
            }
        }
        Task::none()
    }

    /// The sidebar as it is shown: in a narrow window, only its icons.
    pub fn sidebar(&self) -> &str {
        match self.cfg.sidebar.as_str() {
            "full" if self.window.width < 940.0 => "icons",
            s => s,
        }
    }

    pub fn sidebar_space(&self) -> f32 {
        match self.sidebar() {
            "hidden" => 0.0,
            "icons" => ICONS_WIDTH + theme::GAP,
            _ => self.sidebar_width + theme::GAP,
        }
    }

    /// The side panel. It has nothing to show until something plays.
    pub fn side_panel(&self) -> Option<Panel> {
        self.panel.filter(|_| self.current.is_some())
    }

    /// Width of the side panel beside the page, as wide as was asked for if
    /// that leaves enough of the page. Without room for both it covers it.
    pub fn panel_beside(&self) -> Option<f32> {
        self.panel_beside_in(self.sidebar_space(), self.glide.now.panel_width)
    }

    fn panel_beside_in(&self, sidebar_space: f32, width: f32) -> Option<f32> {
        let room = self.window.width - sidebar_space - 3.0 * theme::GAP - 380.0;
        (room >= 280.0).then(|| width.min(room))
    }

    /// Width of the page, for deciding how much goes on a row: as it will be
    /// once the layout has stopped gliding.
    pub fn page_width(&self) -> f32 {
        self.page_width_in(&self.glide.to)
    }

    pub fn page_width_in(&self, at: &Arrangement) -> f32 {
        let sidebar = at.sidebar * (at.sidebar_width + theme::GAP);
        let panel = at.panel * self.panel_beside_in(sidebar, at.panel_width).map_or(0.0, |w| w + theme::GAP);
        self.window.width - sidebar - panel - 2.0 * theme::GAP
    }

    /// How the window's parts should lie.
    fn arrangement(&self) -> Arrangement {
        let when = |yes: bool| if yes { 1.0 } else { 0.0 };
        Arrangement {
            sidebar: when(self.sidebar() != "hidden"),
            sidebar_width: if self.sidebar() == "icons" { ICONS_WIDTH } else { self.sidebar_width },
            panel: when(self.side_panel().is_some()),
            panel_width: self.panel_width,
            panel_left: when(self.cfg.panel_side == "left"),
            bar_top: when(self.cfg.player_position == "top" && !self.now_open),
            edge: when(self.cfg.progress_style == "edge"),
            now_playing: when(self.now_open),
            now_panel: when(self.side_panel().is_some()),
        }
    }

    /// Handles a message, then lets the layout glide on.
    fn step(&mut self, message: Message) -> Task<Message> {
        let time = if let Message::Frame(at) = message { at } else { Instant::now() };
        let card_size = crate::ui::views::home::card_size(self);
        let was_seen = self.sees_now_playing();
        let task = self.update(message);
        self.last_panel = self.side_panel().unwrap_or(self.last_panel);
        if self.glide.follow(self.arrangement(), self.dragging.is_some(), time) {
            self.card_size = card_size;
        }
        if was_seen && !self.sees_now_playing() {
            return Task::batch([task, self.sync_video()]);
        }
        task
    }

    /// Whether the Now Playing page is there, or still on its way out.
    fn sees_now_playing(&self) -> bool {
        self.now_open || self.glide.now.now_playing > 0.0
    }

    fn set_fullscreen(&mut self, on: bool) -> Task<Message> {
        self.fullscreen = on;
        self.controls = true;
        self.pointer = Instant::now();
        let mode = if on { window::Mode::Fullscreen } else { window::Mode::Windowed };
        Task::batch([window::latest().and_then(move |id| window::set_mode(id, mode)), if on { hide_controls_later() } else { Task::none() }])
    }

    fn key(&mut self, key: keyboard::Key, mods: keyboard::Modifiers) -> Task<Message> {
        use keyboard::key::Named;
        use keyboard::Key;
        // Dialogs have their own few keys; the shortcuts below are the player's.
        match (&self.dialog, &key) {
            (_, Key::Named(Named::Escape)) => return self.update(Message::Escape),
            (Some(Dialog::Youtube(d)), Key::Named(k)) => {
                let last = d.results.len().saturating_sub(1);
                return match k {
                    Named::Enter => match d.selected {
                        Some(i) => self.update(Message::YtDownload(i)),
                        None => self.update(Message::YtSubmit),
                    },
                    Named::ArrowDown if !d.results.is_empty() => {
                        let i = d.selected.map_or(0, |i| (i + 1).min(last));
                        self.update(Message::YtSelect(i))
                    }
                    Named::ArrowUp if !d.results.is_empty() => {
                        let i = d.selected.map_or(0, |i| i.saturating_sub(1));
                        self.update(Message::YtSelect(i))
                    }
                    _ => Task::none(),
                };
            }
            (Some(Dialog::Tags(_)), Key::Named(Named::Enter)) => return self.update(Message::TagSave),
            (Some(Dialog::Playlist(_)), Key::Named(Named::Enter)) => return self.update(Message::PlaylistSubmit),
            (Some(Dialog::Delete(_)), Key::Named(Named::Enter)) => return self.update(Message::Delete),
            (Some(Dialog::DeleteGroup(_)), Key::Named(Named::Enter)) => return self.update(Message::DeleteGroup(false)),
            (Some(_), _) => return Task::none(),
            _ => {}
        }
        let step = self.cfg.seek_step as i64;
        let message = match key.as_ref() {
            Key::Named(Named::Space) => Message::PlayPause,
            Key::Named(Named::ArrowRight) if mods.alt() => Message::Forward,
            Key::Named(Named::ArrowLeft) if mods.alt() => Message::Back,
            Key::Named(Named::ArrowRight) => Message::SeekBy(step),
            Key::Named(Named::ArrowLeft) => Message::SeekBy(-step),
            Key::Named(Named::ArrowDown) => return self.step_selection(1),
            Key::Named(Named::ArrowUp) => return self.step_selection(-1),
            Key::Named(Named::Enter) => match self.selected.last().cloned() {
                Some(p) if self.page.is_list() => Message::PlayFrom(self.page.clone(), Some(p)),
                _ => return Task::none(),
            },
            Key::Named(Named::F5) => Message::Rescan,
            Key::Named(Named::F11) => Message::Fullscreen,
            Key::Named(Named::Delete) => Message::AskDelete(self.selected.clone()),
            Key::Character(c) => {
                let c = c.to_lowercase();
                if mods.command() {
                    match c.as_str() {
                        "f" => Message::FocusSearch,
                        "a" => Message::SelectAll,
                        "k" => Message::OpenDialog(Dialog::Shortcuts),
                        "," => Message::Go(Page::Settings(self.section)),
                        "q" => return iced::exit(),
                        _ => return Task::none(),
                    }
                } else {
                    let playing = self.current.as_ref().map(|s| vec![s.path().to_path_buf()]).unwrap_or_default();
                    let chosen = if self.selected.is_empty() { playing.clone() } else { self.selected.clone() };
                    match c.as_str() {
                        "n" => Message::Next,
                        "p" => Message::Previous,
                        "s" => Message::Shuffle,
                        "r" => Message::CycleRepeat,
                        "+" | "=" => Message::VolumeBy(self.cfg.volume_step),
                        "-" => Message::VolumeBy(-self.cfg.volume_step),
                        "m" => Message::Mute,
                        "/" => Message::FocusSearch,
                        "l" | "f" if !playing.is_empty() => Message::Like(playing),
                        "e" if !chosen.is_empty() => Message::EditTags(chosen),
                        "a" if !chosen.is_empty() => Message::AskAdd(chosen),
                        "c" => Message::AskNew(Vec::new()),
                        "t" => Message::ToggleNowPlaying,
                        "v" => Message::ShowVideo(!(self.shows_video() && self.now_open)),
                        "k" => Message::ShowPanel(Panel::Lyrics),
                        "u" => Message::ShowPanel(Panel::Queue),
                        "j" => Message::Set(Set::Extra(Want::Pronunciation, !self.cfg.lyrics_pronunciation)),
                        "g" => Message::Set(Set::Extra(Want::Translation, !self.cfg.lyrics_translation)),
                        "b" => Message::Set(Set::Visualizer(!self.cfg.show_visualizer)),
                        "[" => Message::LyricsNudge(-0.5),
                        "]" => Message::LyricsNudge(0.5),
                        "y" => Message::OpenYoutube,
                        "?" => Message::OpenDialog(Dialog::Shortcuts),
                        _ => return Task::none(),
                    }
                }
            }
            _ => return Task::none(),
        };
        self.update(message)
    }

    fn set(&mut self, s: Set) -> Task<Message> {
        let before = self.cfg.clone();
        let undo = self.reverted.take();
        let c = &mut self.cfg;
        let mut after = Task::none();
        match s {
            Set::Revert(parts) => {
                let columns = persist::get(|db| db.table_columns.clone());
                self.reverted = Some(Reverted { parts, cfg: before.clone(), columns, widths: (self.sidebar_width, self.panel_width) });
                self.take_over(parts, &Config::default(), persist::default_columns(), WIDTHS);
            }
            Set::UndoRevert => {
                if let Some(r) = undo {
                    self.take_over(r.parts, &r.cfg, r.columns, r.widths);
                }
            }
            Set::FollowSystem(on) => c.theme_mode = if on { "auto" } else { "manual" }.into(),
            Set::Preset(p) => (c.theme_mode, c.theme_preset) = ("manual".into(), p),
            Set::Accent(a) => c.accent = a,
            Set::Font(f) => c.ui_font = f,
            Set::Scale(v) => c.ui_scale = v.clamp(0.7, 1.6),
            Set::Compact(on) => c.density = if on { "compact" } else { "comfortable" }.into(),
            Set::Radius(v) => c.corner_radius = v,
            Set::Glass(on) => c.use_glassmorphism = on,
            Set::Background(k) => c.background_kind = k,
            Set::BackgroundColor(v) => c.background_color = v,
            Set::GradientFrom(v) => c.background_gradient_from = v,
            Set::GradientTo(v) => c.background_gradient_to = v,
            Set::GradientAngle(v) => c.background_gradient_angle = v,
            Set::BackgroundImage(p) => c.background_image = p,
            Set::Sidebar(k) => c.sidebar = k,
            Set::PlayerTop(on) => c.player_position = if on { "top" } else { "bottom" }.into(),
            Set::PanelLeft(on) => c.panel_side = if on { "left" } else { "right" }.into(),
            Set::EdgeProgress(on) => c.progress_style = if on { "edge" } else { "center" }.into(),
            Set::Visualizer(on) => c.show_visualizer = on,
            Set::VisualizerInBar(on) => c.visualizer_in_bar = on,
            Set::Mirrored(on) => c.spectrum_style = if on { "mirrored" } else { "bottom" }.into(),
            Set::CoverSize(v) => c.cover_size = v,
            Set::CleanTitles(on) => c.clean_titles = on,
            Set::HomeSection(name, on) => {
                c.home_sections.retain(|s| *s != name);
                if on {
                    c.home_sections.push(name);
                }
            }
            Set::HomeUp(name) => {
                if let Some(i) = c.home_sections.iter().position(|s| *s == name).filter(|i| *i > 0) {
                    c.home_sections.swap(i, i - 1);
                }
            }
            Set::Notifications(on) => c.notifications = on,
            Set::LookUp(on) => c.look_up = on,
            Set::LyricsOnline(on) => c.lyrics_online = on,
            Set::LyricsSize(v) => c.lyrics_size = v,
            Set::LyricsCentered(on) => c.lyrics_align = if on { "center" } else { "left" }.into(),
            Set::Extra(want, on) => want.set(c, on),
            Set::TranslateTo(l) => c.translate_to = l,
            Set::VideoQuality(q) => {
                c.video_quality = q;
                self.menu = None;
            }
            Set::VideoHardware(on) => c.video_hardware = on,
            Set::VideoDelay(ms) => c.video_delay_ms = ms,
            Set::MusicDir(d) => {
                c.music_dir = d;
                after = Task::done(Message::Rescan);
            }
            Set::DownloadFormat(f) => c.yt_dlp_format = f,
            Set::DownloadQuality(q) => c.yt_dlp_quality = q,
            Set::SeekStep(n) => c.seek_step = n,
            Set::BotDir(d) => c.bot_data_dir = d,
        }
        if self.cfg.translate_to != before.translate_to {
            self.book.forget_translations();
        }
        config::set(self.cfg.clone());
        self.apply_look();
        if (self.cfg.clean_titles, self.cfg.look_up) != (before.clean_titles, before.look_up) {
            after = Task::batch([after, self.rename_songs(), self.look_up_albums()]);
        }
        Task::batch([after, self.find_lyrics(), self.sync_video()])
    }

    /// These parts of the settings from elsewhere: the defaults, or how they were.
    fn take_over(&mut self, parts: &[Part], from: &Config, columns: Vec<TableColumn>, widths: (f32, f32)) {
        for part in parts {
            part.copy(from, &mut self.cfg);
            match part {
                Part::Lists => persist::write(|db| db.table_columns.clone_from(&columns)),
                Part::Window => {
                    (self.sidebar_width, self.panel_width) = widths;
                    self.save_state();
                }
                _ => {}
            }
        }
    }

    fn delete(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        let mut gone = Vec::new();
        let mut failed = Vec::new();
        for s in self.songs(&paths) {
            match crate::deleted::move_to_dump(s.path(), &s.track.title, &s.track.artist, s.track.yt_id.as_deref()) {
                Ok(_) => gone.push(s.path().to_path_buf()),
                Err(e) => failed.push(e),
            }
        }
        persist::forget(&gone);
        self.selected.clear();
        let is_gone = |s: &SongRef| gone.iter().any(|p| p == s.path());
        self.liked.retain(|p| !gone.contains(p));
        self.library.retain(|s| !is_gone(s));
        // The playing song too: go on with the one that follows it.
        let playing = self.current.as_ref().is_some_and(is_gone);
        let before = self.queue[..self.pos.min(self.queue.len())].iter().filter(|s| is_gone(s)).count();
        self.queue.retain(|s| !is_gone(s));
        self.unshuffled.iter_mut().for_each(|q| q.retain(|s| !is_gone(s)));
        self.pos = self.pos.saturating_sub(before);
        self.regroup();
        self.refresh();
        let page = self.leave_empty_groups();
        self.say(match (gone.len(), failed.first()) {
            (n, None) => format!("{} (kept for 3 days)", count(n, "song deleted", "songs deleted")),
            (0, Some(e)) => format!("Couldn't delete: {e}"),
            (n, Some(e)) => format!("{}; {} failed: {e}", count(n, "song deleted", "songs deleted"), failed.len()),
        });
        if playing {
            if self.pos < self.queue.len() && self.is_playing() {
                return Task::batch([page, self.start(self.pos)]);
            }
            self.stop();
            self.current = None;
            self.cover = None;
            self.now_open = false;
            return Task::batch([page, self.sync_video()]);
        }
        page
    }

    fn save_tags(&mut self, d: TagEditor) -> Task<Message> {
        let mut songs = self.songs(&d.songs);
        if d.whole_album {
            let albums: Vec<String> = songs.iter().map(|s| s.album.clone()).filter(|a| !a.is_empty()).collect();
            songs = self.library.iter().filter(|s| albums.iter().any(|a| same_name(a, &s.album)) || d.songs.iter().any(|p| p == s.path())).cloned().collect();
        }
        let text = |tag: Tag, old: &str| if d.changed.contains(&tag) { d.values[&tag].clone() } else { old.to_string() };
        let number = |tag: Tag, old: Option<u32>| if d.changed.contains(&tag) { d.values[&tag].trim().parse().ok() } else { old };
        let cover = d.changed.contains(&Tag::Cover).then(|| config::expand_tilde(d.values[&Tag::Cover].trim()).to_string_lossy().to_string());
        let (mut done, mut errors) = (Vec::new(), Vec::new());
        let mut tracks: Vec<Track> = self.library.iter().map(|s| s.track.clone()).collect();
        for s in &songs {
            let Some(t) = tracks.iter_mut().find(|t| t.path == s.track.path) else { continue };
            let new = Track {
                title: text(Tag::Title, &t.title),
                artist: text(Tag::Artist, &t.artist),
                album: text(Tag::Album, &t.album),
                genre: text(Tag::Genre, &t.genre),
                track_number: number(Tag::Track, t.track_number),
                disc_number: number(Tag::Disc, t.disc_number),
                year: number(Tag::Year, t.year),
                ..t.clone()
            };
            match crate::library::write_tags(&new.path, &new.title, &new.artist, &new.album, &new.genre, new.track_number, new.disc_number, cover.as_deref(), new.year) {
                Ok(()) => {
                    done.push(new.path.clone());
                    *t = new;
                }
                Err(e) => errors.push(format!("{}: {e}", s.title)),
            }
            if cover.is_some() {
                for large in [false, true] {
                    self.thumbs.remove(&(s.path().to_path_buf(), large));
                }
            }
        }
        for (tag, kind) in [(Tag::Album, Kind::Album), (Tag::Genre, Kind::Genre)] {
            if d.changed.contains(&tag) {
                catalog::typed(kind, &d.values[&tag], done.iter().cloned());
            }
        }
        let page = self.set_library(tracks);
        self.say(match errors.first() {
            None => count(songs.len(), "song updated", "songs updated"),
            Some(e) => format!("{} couldn't be changed ({e})", count(errors.len(), "song", "songs")),
        });
        let cover = match songs.iter().find(|s| self.is_current(s.path())) {
            Some(playing) => find_cover(playing.path().to_path_buf()),
            None => Task::none(),
        };
        Task::batch([page, cover, self.look_up_albums()])
    }

    fn youtube(&mut self, message: Message) -> Task<Message> {
        // Downloads may finish after the dialog was closed.
        if let Message::YtDownloaded(result) = message {
            let failed = result.as_ref().err().cloned();
            if let Some(Dialog::Youtube(d)) = &mut self.dialog {
                let i = d.downloading.take();
                match result {
                    Ok(path) => {
                        d.saved.extend(i);
                        let name = path.and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()));
                        d.status = Some(format!("Added {}", name.map_or("the song".into(), |n| format!("“{}”", n.chars().take(48).collect::<String>()))));
                    }
                    Err(e) => d.error = Some(e),
                }
            }
            return if failed.is_some() { Task::none() } else { self.scan() };
        }
        let radius_free = |bytes: &[u8]| wide_image(bytes, 192, 108);
        let Some(Dialog::Youtube(d)) = &mut self.dialog else { return Task::none() };
        match message {
            Message::YtChecked(err) => d.preflight_error = err,
            Message::YtQuery(v) => d.query = v,
            Message::YtSubmit => {
                let query = d.query.trim().to_string();
                if query.is_empty() {
                    return Task::none();
                }
                if !d.results.is_empty() && query == d.searched {
                    if let Some(i) = d.selected {
                        return self.youtube(Message::YtDownload(i));
                    }
                }
                d.searched = query.clone();
                (d.searching, d.error, d.status) = (true, None, None);
                if crate::youtube::looks_like_url(&query) {
                    return Task::perform(async move { crate::youtube::resolve(&query).await }, Message::YtResolved);
                }
                let n = self.cfg.yt_search_results;
                return Task::perform(async move { crate::youtube::search(&query, n).await }, Message::YtSearched);
            }
            Message::YtResolved(res) => {
                let title = res.as_ref().ok().and_then(|r| r.list_title.clone());
                let task = self.youtube(Message::YtSearched(res.map(|r| r.items)));
                if let Some(Dialog::Youtube(d)) = &mut self.dialog {
                    d.list_title = title;
                }
                return task;
            }
            Message::YtSearched(Err(e)) => (d.searching, d.error) = (false, Some(e)),
            Message::YtSearched(Ok(results)) => {
                (d.searching, d.preflight_error, d.list_title, d.preview, d.status) = (false, None, None, None, None);
                d.thumbs.clear();
                d.saved.clear();
                if results.is_empty() {
                    d.error = Some("Nothing found".into());
                }
                d.selected = (!results.is_empty()).then_some(0);
                d.results = results;
                // Thumbnails load in the background, all at once.
                let thumbs: Vec<Task<Message>> = d
                    .results
                    .iter()
                    .map(|r| {
                        let id = r.id.clone();
                        Task::perform(
                            async move {
                                let bytes = crate::youtube::thumbnail(id.clone()).await;
                                (id, tokio::task::spawn_blocking(move || bytes.as_deref().and_then(radius_free)).await.ok().flatten())
                            },
                            |(id, h)| Message::YtThumb(id, h),
                        )
                    })
                    .collect();
                return Task::batch(thumbs.into_iter().chain([self.yt_preview()]));
            }
            Message::YtSelect(i) => {
                d.selected = Some(i);
                return self.yt_preview();
            }
            Message::YtDownload(i) => {
                if d.downloading.is_some() || d.saved.contains(&i) {
                    return Task::none();
                }
                let Some(r) = d.results.get(i) else { return Task::none() };
                let url = r.url.clone();
                (d.error, d.status, d.downloading) = (None, Some(format!("Adding “{}”…", r.title)), Some(i));
                return Task::perform(async move { crate::youtube::download(&url).await }, Message::YtDownloaded);
            }
            Message::YtDownloadAll => {
                let stem = d.list_title.clone().unwrap_or_else(|| "Imported".into());
                let links: HashMap<String, String> = d.results.iter().map(|r| (r.id.clone(), r.url.clone())).collect();
                let rows = d.results.iter().map(|r| crate::playlist_io::Row { id: r.id.clone(), title: r.title.clone(), artist: r.uploader.clone() }).collect();
                self.dialog = None;
                return self.begin_import(stem, rows, move |r| links.get(&r.id).cloned().unwrap_or_default());
            }
            Message::YtThumb(id, Some(h)) => {
                d.thumbs.insert(id, h);
            }
            Message::YtPreview(id, Some(h)) => {
                if d.selected.and_then(|i| d.results.get(i)).is_some_and(|r| r.id == id) {
                    d.preview = Some((id, h));
                }
            }
            _ => {}
        }
        Task::none()
    }

    // ── Subscription ─────────────────────────────────────────────────────────

    fn subscription(&self) -> Subscription<Message> {
        use iced::event::{listen_with, Status};
        use iced::keyboard::Event as Key;
        use iced::mouse::Event as Mouse;
        use iced::Event;

        let mut subs = vec![
            channel("audio", &self.audio_events, |e| match e {
                // The clock has these already.
                AudioEvent::Progress { .. } | AudioEvent::Playing | AudioEvent::Paused | AudioEvent::Stopped => None,
                e => Some(Message::Audio(e)),
            }),
            channel("mpris", &self.mpris_cmds, |c| Some(Message::Mpris(c))),
            channel("tray", &self.tray_cmds, |c| Some(Message::Tray(c))),
            window::resize_events().map(|(_, size)| Message::Resized(size)),
            iced::time::every(Duration::from_secs(3600)).map(|_| Message::EveryHour),
            listen_with(|event, status, _| match (event, status) {
                (Event::Mouse(Mouse::CursorMoved { position }), _) => {
                    *POINTER.lock().unwrap() = position;
                    None
                }
                (Event::Keyboard(Key::ModifiersChanged(m)), _) => Some(Message::Modifiers(m)),
                (Event::Keyboard(Key::KeyPressed { key, modifiers, .. }), Status::Ignored) => Some(Message::Key(key, modifiers)),
                // Text boxes keep Esc for themselves (they only lose the focus).
                (Event::Keyboard(Key::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. }), Status::Captured) => Some(Message::Escape),
                (Event::Mouse(Mouse::ButtonPressed(iced::mouse::Button::Back)), _) => Some(Message::Back),
                (Event::Mouse(Mouse::ButtonPressed(iced::mouse::Button::Forward)), _) => Some(Message::Forward),
                _ => None,
            }),
        ];
        if self.cfg.theme_mode == "auto" {
            subs.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::CheckTheme));
        }
        if self.status.is_some() {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::ClearStatus));
        }
        if self.glide.is_moving() {
            subs.push(window::frames().map(Message::Frame));
        }
        if self.dragging.is_some() {
            subs.push(listen_with(|event, _, _| match event {
                Event::Mouse(Mouse::CursorMoved { position }) => Some(Message::DragTo(position.x)),
                Event::Mouse(Mouse::ButtonReleased(iced::mouse::Button::Left)) => Some(Message::DragEnd),
                _ => None,
            }));
        }
        Subscription::batch(subs)
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// The size a new window has.
const START: Size = Size::new(1180.0, 760.0);
/// The sidebar and the side panel, until they are dragged wider or narrower.
const WIDTHS: (f32, f32) = (232.0, 380.0);

/// Whether the listener wants an artist shown with a song's cover.
pub fn shows_cover(artist: &str) -> bool {
    persist::get(|db| db.covers_for_artists.contains(&artist.to_lowercase()))
}

pub fn artist_of(s: &Song) -> &str {
    if s.artist.trim().is_empty() { "Unknown artist" } else { &s.artist }
}

/// "1 song", "3 songs".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn look_up_video(id: String) -> Task<Message> {
    Task::perform(
        async move {
            let found = video::info(&id).await;
            (id, found)
        },
        |(id, found)| Message::VideoFound(id, found),
    )
}

fn hide_controls_later() -> Task<Message> {
    Task::perform(tokio::time::sleep(Duration::from_millis(2500)), |_| Message::HideControls)
}

/// Messages from a channel another thread writes to.
fn channel<T: Send + 'static>(name: &'static str, holder: &Shared<T>, map: fn(T) -> Option<Message>) -> Subscription<Message> {
    struct Data<T>(&'static str, Shared<T>, fn(T) -> Option<Message>);
    impl<T> std::hash::Hash for Data<T> {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }
    fn stream<T: Send + 'static>(d: &Data<T>) -> impl Stream<Item = Message> {
        let (holder, map) = (d.1.clone(), d.2);
        iced::stream::channel(64, async move |mut output| {
            let Some(mut rx) = holder.lock().unwrap().take() else { return };
            while let Some(item) = rx.recv().await {
                if let Some(m) = map(item) {
                    if output.send(m).await.is_err() {
                        break;
                    }
                }
            }
        })
    }
    Subscription::run_with(Data(name, holder.clone(), map), stream::<T>)
}

fn show_window() -> Task<Message> {
    // Hyprland can bring it to the front itself; elsewhere the window asks.
    spawn_detached(std::process::Command::new("hyprctl").args(["dispatch", "focuswindow", "class:lavanda"]).stdout(std::process::Stdio::null()));
    window::latest().and_then(|id| Task::batch([window::minimize(id, false), window::gain_focus(id)]))
}

/// The families of the installed fonts.
async fn installed_fonts() -> Vec<String> {
    let out = tokio::process::Command::new("fc-list").args([":", "family"]).output().await;
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let mut names: Vec<String> = text.lines().filter_map(|l| l.split(',').next()).map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !n.starts_with('.')).collect();
    names.push("Inter".into());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn cache_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(".cache/lavanda")
}

fn find_cover(path: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let made = {
                let path = path.clone();
                tokio::task::spawn_blocking(move || make_cover(&path)).await.ok().flatten()
            };
            (path, made)
        },
        |(path, cover)| Message::CoverReady(path, cover),
    )
}

/// The playing song's cover in the sizes it is shown at, and as a file for
/// the desktop's media controls.
fn make_cover(path: &Path) -> Option<Cover> {
    const SIZE: u32 = 640;
    let bytes = load_cover(path)?;
    let img = image::load_from_memory(&bytes).ok()?;
    let art = crate::cover::square_cover(&img, SIZE);
    // Tiny and blurred: stretched over the window it becomes a soft wash of
    // the cover's colours, far cheaper than blurring at full size.
    let small = image::imageops::blur(&img.thumbnail(64, 64), 3.0);
    let tone = CoverTone::measure(&small);
    let file = cache_dir().join("cover.jpg");
    let url = std::fs::create_dir_all(cache_dir()).and_then(|_| std::fs::write(&file, &bytes)).is_ok().then(|| format!("file://{}", file.display()));
    Some(Cover {
        art: Handle::from_rgba(SIZE, SIZE, art.into_raw()),
        backdrop: Handle::from_rgba(small.width(), small.height(), small.into_raw()),
        tone,
        url,
    })
}

/// A small cover for lists or a larger one for cards, kept on disk: reading
/// it back is a hundred times faster than taking it out of the song again.
fn make_thumb(path: &Path, large: bool) -> Option<Handle> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let size = if large { 360 } else { 96 };
    let mut h = DefaultHasher::new();
    (path, std::fs::metadata(path).ok()?.modified().ok()).hash(&mut h);
    let file = cache_dir().join(format!("thumbs/{:016x}-{size}.jpg", h.finish()));
    if let Some(px) = std::fs::read(&file).ok().and_then(|b| image::load_from_memory(&b).ok()) {
        let px = px.to_rgba8();
        return Some(Handle::from_rgba(px.width(), px.height(), px.into_raw()));
    }
    let px = if path.starts_with(pictures::dir()) {
        // Square already, and what is plain at a logo's edges belongs there.
        image::load_from_memory(&std::fs::read(path).ok()?).ok()?.resize_to_fill(size, size, image::imageops::FilterType::Triangle).to_rgba8()
    } else {
        crate::cover::square_cover(&image::load_from_memory(&load_cover(path)?).ok()?, size)
    };
    let _ = std::fs::create_dir_all(file.parent()?);
    let _ = image::DynamicImage::ImageRgba8(px.clone()).to_rgb8().save(&file);
    Some(Handle::from_rgba(size, size, px.into_raw()))
}

/// A YouTube thumbnail, cut to 16:9.
fn wide_image(bytes: &[u8], w: u32, h: u32) -> Option<Handle> {
    let px = image::load_from_memory(bytes).ok()?.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8();
    Some(Handle::from_rgba(w, h, px.into_raw()))
}

/// Percent-encodes `text` for a URL query (`&`, `#`, `/`, … in names
/// would otherwise cut the query short). Spaces become `+`.
pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// How bright a cover is, and its most vivid colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverTone {
    /// Average luminance, 0 (black) – 1 (white).
    pub luminance: f32,
    pub accent: iced::Color,
    pub darkest: iced::Color,
    pub lightest: iced::Color,
}

impl CoverTone {
    fn measure(px: &image::RgbaImage) -> Self {
        let colours: Vec<[f32; 3]> = px.pixels().map(|p| [p[0], p[1], p[2]].map(|c| c as f32 / 255.0)).collect();
        let luma = |c: &[f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let luminance = colours.iter().map(luma).sum::<f32>() / colours.len().max(1) as f32;
        // Accent: the average of the most vivid tenth (saturation × value).
        let vivid = |c: &[f32; 3]| {
            let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
            if max == 0.0 { 0.0 } else { (max - min) / max * max }
        };
        let mut ranked = colours;
        if ranked.is_empty() {
            return CoverTone { luminance: 0.0, accent: iced::Color::WHITE, darkest: iced::Color::BLACK, lightest: iced::Color::BLACK };
        }
        ranked.sort_by(|a, b| luma(a).total_cmp(&luma(b)));
        let [darkest, lightest] = [0.05, 0.95].map(|part| iced::Color::from(ranked[((ranked.len() - 1) as f32 * part) as usize]));
        ranked.sort_by(|a, b| vivid(b).total_cmp(&vivid(a)));
        let top = &ranked[..(ranked.len() / 10).max(1)];
        let sum = top.iter().fold([0.0; 3], |s, c| [s[0] + c[0], s[1] + c[1], s[2] + c[2]]);
        let n = top.len() as f32;
        CoverTone { luminance, accent: iced::Color::from_rgb(sum[0] / n, sum[1] / n, sum[2] / n), darkest, lightest }
    }

    /// Covers bright enough that white text on them is hard to read.
    pub fn is_bright(self) -> bool {
        self.luminance > 0.55
    }

    /// How much of the theme's background goes over the blurred cover: as
    /// little as leaves the theme's text readable everywhere on it.
    pub fn veil(self) -> f32 {
        let hardest = if theme::is_light() { self.darkest } else { self.lightest };
        let readable = |veil: &f32| theme::contrast(theme::text(), theme::lerp_color(hardest, theme::base(), *veil)) >= 6.0;
        (0..12).map(|i| 0.42 + 0.04 * i as f32).find(readable).unwrap_or(0.9)
    }

    /// The cover's colour, made light enough to read on the dimmed backdrop.
    pub fn lyrics_tint(self) -> iced::Color {
        let c = self.accent;
        let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let lightness = (max + min) / 2.0;
        // Blend towards white until light enough (≥ 0.8), keeping the hue.
        let toward_white = ((0.8 - lightness) / (1.0 - lightness).max(0.01)).clamp(0.0, 1.0);
        let lift = |v: f32| v + (1.0 - v) * toward_white;
        iced::Color::from_rgb(lift(c.r), lift(c.g), lift(c.b))
    }
}

/// Starts a helper program without waiting for it, but reaps it once it
/// exits; a child nobody waits for lingers as a zombie process (one per
/// track change, for notify-send). Returns whether it started.
fn spawn_detached(cmd: &mut std::process::Command) -> bool {
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(_) => false,
    }
}

pub fn run() -> iced::Result {
    let saved = crate::state::load().window.map_or(START, |(w, h)| Size::new(w as f32, h as f32));
    let mut app = iced::application(App::new, App::step, crate::ui::views::root)
        .title(|app: &App| match &app.current {
            Some(s) => format!("{} — {} · {APP_NAME}", s.title, s.artist),
            None => APP_NAME.to_string(),
        })
        .subscription(App::subscription)
        .theme(|app: &App| app.iced_theme.clone())
        .scale_factor(|app: &App| app.cfg.ui_scale)
        .default_font(iced::Font::with_name("Inter"))
        .window(window::Settings {
            size: saved,
            min_size: Some(Size::new(700.0, 480.0)),
            // Shown on X11; Wayland compositors take the icon from the
            // .desktop file matching the application id.
            icon: window::icon::from_file_data(TUX_PNG, None).ok(),
            platform_specific: window::settings::PlatformSpecific { application_id: "lavanda".into(), ..Default::default() },
            ..Default::default()
        });
    for font in icons::FONT_FILES {
        app = app.font(font);
    }
    let result = app.run();
    persist::flush();
    result
}

#[cfg(test)]
mod tests {
    use super::{theme, CoverTone};

    #[test]
    fn url_encoding_keeps_the_whole_query() {
        assert_eq!(super::url_encode("AC/DC & Friends #1"), "AC%2FDC+%26+Friends+%231");
        assert_eq!(super::url_encode("夜"), "%E5%A4%9C");
    }

    #[test]
    fn text_is_readable_on_every_cover() {
        let cover = |px: &[[u8; 3]]| CoverTone::measure(&image::RgbaImage::from_fn(px.len() as u32, 8, |x, _| image::Rgba([px[x as usize][0], px[x as usize][1], px[x as usize][2], 255])));
        let white = cover(&[[245, 245, 245]; 8]);
        let pink = cover(&[[250, 170, 200], [240, 120, 170], [250, 200, 220], [230, 90, 150]]);
        let dark = cover(&[[20, 20, 60], [30, 40, 120], [10, 10, 20], [25, 50, 150]]);
        let both = cover(&[[250, 250, 250], [5, 5, 5], [200, 40, 40], [40, 40, 200]]);
        assert!(white.is_bright() && pink.is_bright() && !dark.is_bright());
        let _one = theme::TESTS.lock();
        for name in theme::AVAILABLE_PRESETS {
            theme::set_manual_preset(name);
            for c in [white, pink, dark, both] {
                for colour in [c.darkest, c.lightest] {
                    let behind = theme::lerp_color(colour, theme::base(), c.veil());
                    assert!(theme::contrast(theme::text(), behind) >= 4.5, "{name}: {c:?}");
                }
            }
        }
        // The tint stays pink but becomes light enough to read.
        let t = pink.lyrics_tint();
        assert!((t.r.max(t.g).max(t.b) + t.r.min(t.g).min(t.b)) / 2.0 >= 0.79);
        assert!(t.r > t.g && t.b > t.g);
    }
}

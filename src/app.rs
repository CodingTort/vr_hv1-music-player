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
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub use crate::audio::mpris::APP_NAME;
use crate::audio::spectrum::Live;
use crate::audio::mpris::{LoopStatus, PlaybackStatus};
use crate::audio::{mpris, AudioCommand, AudioEvent, AudioPlayer, MprisCommand, MprisUpdate, PlaybackState, Tuning};
use crate::catalog::{self, Kind};
use crate::clock::Clock;
use crate::config::{self, Config};
use crate::defaults::Part;
use crate::history::{Figures, Listening, Period};
use crate::library::models::{same_name, Song, Track};
use crate::library::{has_changed, load_cover, scan_folder};
use crate::lyrics::{self, Book, Lyrics, Query, Want};
use crate::mixes::Mix;
use crate::persist::{self, TableColumn};
use crate::phone;
use crate::pictures::{self, Picture};
use crate::playlist_io;
use crate::queue::{is_unwanted, is_unwanted_artist, Queue, SLEEPY};
use crate::releases::{self, Release};
use crate::search;
use crate::stream;
use crate::ui::glide::{Arrangement, Glide};
use crate::ui::views::mini;
use crate::ui::views::share::{self, Share};
use crate::ui::views::sidebar::ICONS_WIDTH;
use crate::ui::widgets::Mark;
use crate::ui::{icons, keys, theme};
use crate::update::{self, Newer};
use crate::video::{self, Pixels, Screen, Source};
use crate::youtube::{Resolved, YtResult};

/// The app icon: Tux by Larry Ewing (made with The GIMP).
pub const TUX_PNG: &[u8] = include_bytes!("../assets/tux.png");

// ── Songs ─────────────────────────────────────────────────────────────────────

pub use crate::queue::{Repeat, Sleep, SongRef};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Section {
    Look,
    Layout,
    Sound,
    Lyrics,
    Video,
    Library,
    Phone,
    Bot,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// Songs that are there more than once.
    Twice,
    /// How much, what and when.
    Listening,
    /// One that makes itself, by its name.
    Mix(String),
    Playlist(String),
    /// Everything an artist brought out.
    Releases(String),
    /// One of those, or a new one.
    Release(Box<Release>),
    Search,
    Settings(Section),
}

impl Page {
    /// Pages that are a list of songs.
    pub fn is_list(&self) -> bool {
        !matches!(self, Page::Home | Page::Artists | Page::Albums | Page::Genres | Page::Listening | Page::Releases(_) | Page::Release(_) | Page::Settings(_))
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

    /// What a picture chosen for it is kept under.
    pub fn pictured(&self) -> Option<String> {
        match self {
            Page::Playlist(n) => Some(pictures::of_playlist(n)),
            Page::Artist(n) => Some(format!("artist/{}", n.to_lowercase())),
            Page::Album(n) => Some(format!("album/{}", n.to_lowercase())),
            Page::Genre(n) => Some(format!("genre/{}", n.to_lowercase())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Lyrics,
    Queue,
}

pub use crate::search::Field;

/// The programs that YouTube needs (`tools.rs`).
#[derive(Default)]
pub struct Tools {
    pub missing: Vec<&'static str>,
    pub getting: bool,
    pub error: Option<String>,
}

/// What YouTube has for the words in the search box.
#[derive(Default)]
pub struct Found {
    pub query: String,
    pub songs: Vec<SongRef>,
    pub searching: bool,
    pub error: Option<String>,
}

/// What an artist brought out.
#[derive(Default)]
pub struct Releases {
    pub of: String,
    /// With whether the library has it.
    pub all: Vec<(Release, bool)>,
    /// Only the albums, or only the others.
    pub albums: Option<bool>,
    pub asking: bool,
    pub error: Option<String>,
}

/// The songs of the release that is open.
#[derive(Default)]
pub struct Opened {
    pub id: u64,
    pub songs: Vec<SongRef>,
    pub asking: bool,
    /// To be played as soon as they are found.
    play: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    Sidebar,
    Panel,
}

/// Something that is being dragged to another place.
#[derive(Debug, Clone)]
pub struct Lifted {
    pub what: What,
    pub over: Option<Spot>,
}

#[derive(Debug, Clone)]
pub enum What {
    /// Songs, and where the one is that was picked up.
    Songs(Vec<PathBuf>, Spot),
    Playlist(String),
}

/// A place where it can be dropped.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Playlist(String),
    Liked,
    /// A row of the shown list.
    Row(usize),
    Queue(usize),
}

/// A menu at the pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum Menu {
    Songs(Vec<PathBuf>),
    Group(Page),
    Mix(String),
    Playlist(String),
    Playlists,
    Columns,
    Quality,
    /// The sound output, the equaliser and the sleep timer.
    Sound,
    /// Three sliders that make a colour.
    Color(ColorOf),
    /// A line of the lyrics, and where the song was then.
    Words { line: usize, heard: Duration },
}

/// A colour in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorOf {
    /// Of the listener's own theme.
    Base,
    Panels,
    Text,
    Accent,
    Background,
    GradientFrom,
    GradientTo,
    Lyrics,
}

impl ColorOf {
    fn field(self, c: &mut Config) -> &mut String {
        match self {
            ColorOf::Base => &mut c.own_base,
            ColorOf::Panels => &mut c.own_panels,
            ColorOf::Text => &mut c.own_text,
            ColorOf::Accent => &mut c.accent,
            ColorOf::Background => &mut c.background_color,
            ColorOf::GradientFrom => &mut c.background_gradient_from,
            ColorOf::GradientTo => &mut c.background_gradient_to,
            ColorOf::Lyrics => &mut c.lyrics_color,
        }
    }

    pub fn text(self, c: &Config) -> String {
        self.field(&mut c.clone()).clone()
    }

    /// The colour in use where none was chosen.
    pub fn color(self, c: &Config) -> iced::Color {
        theme::parse_color_str(&self.text(c)).unwrap_or_else(|| match self {
            ColorOf::Base | ColorOf::Background | ColorOf::GradientFrom => theme::base(),
            ColorOf::Panels | ColorOf::GradientTo => theme::mantle(),
            ColorOf::Text | ColorOf::Lyrics => theme::text(),
            ColorOf::Accent => theme::accent(),
        })
    }
}

/// Things of which the listener chooses which are there, and in what order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Home,
    Sidebar,
    Buttons,
}

impl Row {
    fn field(self, c: &mut Config) -> &mut Vec<String> {
        match self {
            Row::Home => &mut c.home_sections,
            Row::Sidebar => &mut c.sidebar_items,
            Row::Buttons => &mut c.bar_buttons,
        }
    }

    /// Those that are shown, and the rest.
    pub fn of(self, c: &Config) -> (Vec<String>, Vec<String>) {
        let all: &[&str] = match self {
            Row::Home => &config::HOME_SECTIONS,
            Row::Sidebar => &config::SIDEBAR_ITEMS,
            Row::Buttons => &config::BAR_BUTTONS,
        };
        let shown: Vec<String> = self.field(&mut c.clone()).iter().filter(|s| all.contains(&s.as_str())).cloned().collect();
        let rest = all.iter().map(|s| s.to_string()).filter(|s| !shown.contains(s)).collect();
        (shown, rest)
    }
}

/// The small window.
pub struct Mini {
    /// The size of the usual one.
    usual: Size,
    maximized: bool,
    /// On the way back, until the window is large enough.
    leaving: bool,
}

/// The list of shortcuts, while one is being changed.
#[derive(Debug, Clone, Default)]
pub struct KeyEditor {
    /// The action that gets the next key pressed.
    pub waiting: Option<&'static str>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    Playlist(PlaylistDialog),
    Youtube(YtSearch),
    Tags(TagEditor),
    Delete(Vec<PathBuf>),
    /// Deletes an album or genre.
    DeleteGroup(Page),
    Shortcuts(KeyEditor),
    ForgetHistory,
    Lyrics(OtherLyrics),
    /// Something as a picture, once it is drawn: to look at, and as a file.
    Share(Shown, Option<(Handle, Arc<Vec<u8>>)>),
}

/// The dialog to choose the playing song's lyrics.
#[derive(Debug, Clone)]
pub struct OtherLyrics {
    pub song: SongRef,
    pub query: String,
    /// What was searched for last.
    asked: String,
    /// `None` while they are looked for.
    pub found: Option<Result<Vec<lyrics::Offer>, String>>,
}

#[derive(Debug, Clone)]
pub enum PlaylistDialog {
    /// A new playlist, starting with these songs.
    New { name: String, songs: Vec<PathBuf> },
    Rename { old: String, name: String },
    Delete { name: String },
    Add { songs: Vec<PathBuf> },
}

/// What is on a picture to share.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Listening,
    /// Lines of a song's lyrics: the first, and how many.
    Words(PathBuf, usize, usize),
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

/// What to do with a song that a playlist is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    Play,
    Keep,
    Forget,
}

/// A playlist import that downloads the songs it is missing.
struct ImportJob {
    name: String,
    /// Links of the songs still to download.
    pending: VecDeque<String>,
    total: usize,
    done: usize,
    failed: usize,
    /// Why none of them can be had.
    why: String,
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
    Color(ColorOf, String),
    /// The same from the sliders: hue, saturation and brightness.
    Hsv(ColorOf, [f32; 3]),
    GradientAngle(f32),
    BackgroundImage(String),
    Dim(f32),
    BackgroundMoves(bool),
    /// All the settings of a ready-made look, or of one that was sent.
    Look(Box<Config>),
    Sidebar(String),
    PlayerTop(bool),
    PanelLeft(bool),
    EdgeProgress(bool),
    Visualizer(bool),
    VisualizerInBar(bool),
    SpectrumStyle(String),
    SpectrumColors(String),
    CoverShape(String),
    CoverSize(f32),
    Animations(bool),
    StartPage(String),
    CleanTitles(bool),
    ClickPlays(bool),
    CardSize(f32),
    Greeting(String),
    Mixes(bool),
    Discover(bool),
    Shown(Row, String, bool),
    MoveUp(Row, String),
    LyricsFont(String),
    LyricsWeight(String),
    Notifications(bool),
    LookUp(bool),
    LyricsOnline(bool),
    LyricsSize(f32),
    LyricsAlign(String),
    Extra(Want, bool),
    TranslateTo(String),
    VideoQuality(u32),
    VideoHardware(bool),
    VideoDelay(i32),
    MusicDir(String),
    DownloadFormat(String),
    DownloadQuality(String),
    SeekStep(u64),
    Crossfade(f32),
    Loudness(String),
    Equalizer(bool),
    /// One band of the equaliser, and all of them.
    Band(usize, f32),
    Bands([f32; crate::audio::dsp::BANDS]),
    Speed(f32),
    Output(String),
    ShuffleStyle(String),
    WhenOver(String),
    CarryOn(bool),
    KeepHistory(bool),
    Phone(bool),
    PhoneWifi(bool),
    MiniOnTop(bool),
    CloseHides(bool),
    BotDir(String),
    Discord(bool),
    DiscordApp(String),
    Updates(bool),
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
    // Songs from YouTube that aren't in the library
    PlayGuest(SongRef),
    ReleasesFound(String, Result<Vec<Release>, String>),
    ReleaseSongs(u64, Result<Vec<SongRef>, String>),
    /// Only the albums, or only the others.
    ReleaseKind(Option<bool>),
    /// Opens a release and plays it.
    PlayRelease(Box<Release>),
    NewReleases(Vec<Release>),
    Fetched(PathBuf, Result<(), String>),
    /// Adds it to the library; and likes it.
    Keep(PathBuf, bool),
    Kept(PathBuf, bool, Result<Option<PathBuf>, String>),
    /// Songs that go with this one.
    Radio(PathBuf),
    /// They start right away, or come at the end of the queue.
    RadioFound(Result<Vec<SongRef>, String>, bool),
    Discover(bool),
    Discovered(Vec<SongRef>),
    Indexed(Arc<search::Index>),
    LookOnYoutube,
    /// What YouTube has of an artist.
    MoreFrom(String),
    FromYoutube(String, Result<Vec<YtResult>, String>),
    Enqueue(Vec<PathBuf>),
    QueueJump(usize),
    QueueRemove(usize),
    QueueMove(usize, usize),
    /// Something is picked up, and is over a place where it can be dropped.
    Lift(What),
    Over(Spot),
    NotOver(Spot),
    /// Lets the list go by while something is held at its edge.
    Edge,
    QueueClear,
    QueueSave,
    Tick,
    LookAgain,
    /// Whether files came into the music folder, or went.
    FolderLooked(bool),
    /// "Coming from another player".
    FromElsewhere,
    SetSleep(Option<Sleep>),
    /// The page about what was listened to, for this time.
    Listening(Period),
    ForgetHistory,
    /// Draws a picture of "Your listening".
    Share(Shown),
    Shared(Option<(Handle, Arc<Vec<u8>>)>),
    SaveShared,
    /// Where it went, unless no place was chosen.
    SavedShared(Option<Result<PathBuf, String>>),
    Outputs(Vec<(String, String)>),
    /// The time set for sleeping is near.
    Sleepy(Instant),
    /// Songs, and maybe an artist, are not to be played (or again).
    Unwanted(Vec<PathBuf>, Option<String>, bool),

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
    /// A picture of one's own for a playlist, artist, album or genre.
    PickPicture(Page),
    PickedPicture(Page, Option<PathBuf>),
    UsualPicture(Page),
    /// The music catalogue was asked about some songs.
    LookedUp(Result<(), String>),
    EveryHour,
    Newer(Option<Newer>),
    CloseAsked(window::Id),
    /// The small window, or back to the usual one.
    Mini,
    /// (Whether the usual one filled the screen.)
    Shrink(bool),
    MiniLyrics,
    MiniMove,
    MiniResize,
    OpenLink(&'static str),
    /// It isn't told any more. (true: opens its page)
    HideNewer(bool),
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
    /// A mix becomes a playlist, which stays as it is.
    KeepMix(String),
    AskAdd(Vec<PathBuf>),
    AskRename(String),
    Export(String),
    ExportTo(String, Option<PathBuf>),
    Import,
    ImportFrom(Vec<PathBuf>),
    ImportNext,
    ImportDownloaded(Result<Option<PathBuf>, String>),
    /// Something about a song that a playlist is waiting for.
    Wanted(playlist_io::Row, Deed),
    /// The playlist, the song, and which video it is.
    WantedFound(String, playlist_io::Row, Deed, Result<playlist_io::Row, String>),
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
    TagPickCover,
    TagSave,

    // Adding from YouTube
    OpenYoutube,
    /// Fetch the programs that YouTube needs.
    GetTools,
    ToolsHere(Result<(), String>),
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
    /// The line that starts at the first was sung at the second.
    LyricsSyncLine(Duration, Duration),
    LyricsNudge(f32),
    LyricsReset,
    LyricsReload,
    /// Opens the dialog to choose others.
    OtherLyrics,
    LyricsQuery(String),
    LyricsSearch,
    LyricsFound(String, Result<Vec<lyrics::Offer>, String>),
    LyricsChoose(usize),
    LyricsPaste,
    LyricsPasted(Option<String>),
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
    /// Everything the player knows, to a file and back.
    Backup,
    BackupTo(Option<PathBuf>),
    Restore,
    RestoreFrom(Option<PathBuf>),
    CopyLook,
    PasteLook,
    PastedLook(Option<String>),
    /// The next key pressed is for this action.
    WaitForKey(&'static str),
    Fonts(Vec<String>),
    Loaded,

    // The rest of the desktop
    Audio(AudioEvent),
    Mpris(MprisCommand),
    Tray(crate::tray::TrayCommand),
    Phone(phone::Event),
    /// Addresses at which the phone finds this computer.
    PhoneLinks(Vec<String>),
    PhoneLink(usize),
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
    pub queue: Queue,
    tuning: Tuning,
    listening: Listening,
    /// What the page about it shows.
    pub figures: (Period, Figures),
    pub sleep: Option<Sleep>,
    /// The sound outputs there are: the system's name for each, and one to show.
    pub outputs: Vec<(String, String)>,
    /// Songs in a row that couldn't be played.
    failed: usize,
    pub volume: f32,
    unmuted: f32,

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
    /// Names and lyrics ready to be searched, and whether they are up to date.
    index: Arc<search::Index>,
    indexed: bool,
    /// Lines of lyrics with the words in the search box, by song.
    pub lines: HashMap<PathBuf, String>,
    /// Artists, albums and playlists for the words in the search box.
    pub found_groups: Vec<Page>,
    pub found: Found,
    /// New music for the home page.
    pub discover: Vec<SongRef>,
    pub mixes: Vec<Mix>,
    pub discovering: bool,
    pub releases: Releases,
    pub opened: Opened,
    /// Of the library's artists.
    pub new_releases: Vec<Release>,
    /// The queue's song is still on its way from YouTube.
    pub waiting: bool,
    /// This one takes over as soon as it is here. (YouTube has everyone wait
    /// some seconds for a song; the music goes on meanwhile.)
    pub coming: Option<SongRef>,
    /// Songs on their way; `None` when one couldn't be fetched.
    fetching: HashMap<PathBuf, Option<iced::task::Handle>>,
    /// Songs being added to the library.
    pub keeping: HashSet<PathBuf>,
    /// Songs of the shown playlist that the library doesn't have, and those
    /// that are being looked for on YouTube.
    pub wanted: Vec<playlist_io::Row>,
    pub looking: Vec<playlist_io::Row>,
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
    pub lifted: Option<Lifted>,
    /// A version of the player that is newer than this one.
    pub newer: Option<Newer>,
    pub window: Size,
    /// The small window, while it takes the usual one's place.
    pub mini: Option<Mini>,
    mini_size: Size,
    pub fullscreen: bool,
    pub controls: bool,
    pointer: Instant,
    pub menu: Option<(Menu, Point)>,
    pub dialog: Option<Dialog>,
    status: Option<(String, Instant)>,
    import_job: Option<ImportJob>,
    /// The music folder is being looked at, and there was something new.
    watching: bool,
    noticed: bool,

    pub book: Book,
    pub lyrics_offset: f32,
    pub cover: Option<Cover>,
    thumbs: HashMap<(PathBuf, bool), Option<Handle>>,
    /// Pictures asked for in the last hour.
    asked: HashSet<Picture>,
    thumb_order: VecDeque<(PathBuf, bool)>,

    pub video_on: bool,
    pub video: VideoState,
    /// How often new links were asked for, for this song.
    video_retries: u8,

    /// The layout as it is drawn, on its way to what the settings say.
    pub glide: Glide,
    /// How wide the cards were when it set off.
    pub card_size: f32,
    /// What the side panel shows, or showed until it was closed.
    pub last_panel: Panel,
    /// Until the next change of a setting.
    pub reverted: Option<Reverted>,
    /// Hue, saturation and brightness of the colour being chosen: a grey
    /// alone wouldn't tell its hue.
    pub picking: [f32; 3],
    pub tools: Tools,
    pub fonts: Vec<String>,
    pub logo: Handle,
    pub iced_theme: Theme,
    theme_name: String,

    audio_events: Shared<AudioEvent>,
    mpris_cmds: Shared<MprisCommand>,
    mpris_tx: UnboundedSender<MprisUpdate>,
    tray_cmds: Shared<crate::tray::TrayCommand>,
    /// Somebody started the player again.
    calls: Shared<()>,
    /// The window was closed, but the music goes on.
    put_away: bool,
    /// "Title — Artist" for the tray icon's tooltip.
    tray_tx: UnboundedSender<String>,
    phone_events: Shared<phone::Event>,
    pub phone: Phone,
}

/// What this app knows about the player on the phone.
pub struct Phone {
    server: Option<phone::Server>,
    events: UnboundedSender<phone::Event>,
    pub error: Option<String>,
    /// Addresses without the key, and which of them is shown.
    pub links: Vec<String>,
    pub link: usize,
    /// The shown one with the key, and as a picture for the phone's camera.
    pub address: String,
    pub qr: Option<Handle>,
    /// To type instead.
    pub code: String,
}

pub const SEARCH_ID: &str = "search";
pub const DIALOG_ID: &str = "dialog";
pub const LIST_ID: &str = "list";

/// What is open after the start.
fn start_page(cfg: &Config, last: Option<&str>) -> Page {
    match cfg.start_page.as_str() {
        "songs" => Page::Songs,
        "liked" => Page::Liked,
        "last" => match last.and_then(|p| serde_json::from_str(p).ok()) {
            Some(Page::Search | Page::Settings(_) | Page::Releases(_) | Page::Release(_)) | None => Page::Home,
            Some(Page::Playlist(name)) if !persist::playlist_names().contains(&name) => Page::Home,
            Some(page) => page,
        },
        _ => Page::Home,
    }
}

fn set_color(c: &mut Config, which: ColorOf, text: String) {
    if matches!(which, ColorOf::Base | ColorOf::Panels | ColorOf::Text) {
        (c.theme_mode, c.theme_preset) = ("manual".into(), theme::OWN.into());
    }
    *which.field(c) = text;
}

fn find_outputs() -> Task<Message> {
    Task::perform(async { tokio::task::spawn_blocking(crate::audio::output::outputs).await.unwrap_or_default() }, Message::Outputs)
}

/// Where the pointer is, for menus. Kept outside the app: as a message, every
/// movement would rebuild the window.
static POINTER: Mutex<Point> = Mutex::new(Point::ORIGIN);

pub fn pointer() -> Point {
    *POINTER.lock().unwrap()
}

impl App {
    fn new() -> (Self, Task<Message>) {
        crate::deleted::purge_expired();
        crate::state::migrate();
        let cfg = Config::clone(&config::get());
        let saved = crate::state::load();

        let tuning = Tuning::from(&cfg);
        let mut audio = AudioPlayer::spawn(tuning.clone());
        let audio_events = Arc::new(Mutex::new(Some(audio.take_events())));
        let clock = audio.clock.clone();
        let live = audio.live.clone();
        let (mpris_cmd_tx, mpris_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (mpris_tx, mpris_rx) = tokio::sync::mpsc::unbounded_channel();
        mpris::launch(mpris_cmd_tx, mpris_rx, clock.clone());
        crate::discord::launch(clock.clone());
        let (tray_cmd_tx, tray_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        crate::tray::launch(tray_cmd_tx, tray_rx);

        let (phone_tx, phone_rx) = tokio::sync::mpsc::unbounded_channel();

        let page = start_page(&cfg, saved.page.as_deref());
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
            queue: Queue::new(cfg.shuffle, repeat),
            tuning,
            listening: Listening::default(),
            figures: (Period::Week, Figures::default()),
            sleep: None,
            outputs: Vec::new(),
            failed: 0,
            volume,
            unmuted: if volume > 0.0 { volume } else { 0.5 },
            library: Vec::new(),
            scanned: false,
            liked,
            plays,
            hidden,
            looking_up: false,
            languages: Vec::new(),
            page,
            section: Section::Look,
            back: Vec::new(),
            forward: Vec::new(),
            list: Vec::new(),
            artists: Vec::new(),
            albums: Vec::new(),
            genres: Vec::new(),
            query: String::new(),
            field: Field::All,
            index: Arc::default(),
            indexed: false,
            lines: HashMap::new(),
            found_groups: Vec::new(),
            found: Found::default(),
            discover: Vec::new(),
            mixes: Vec::new(),
            discovering: false,
            releases: Releases::default(),
            opened: Opened::default(),
            new_releases: Vec::new(),
            waiting: false,
            coming: None,
            fetching: HashMap::new(),
            keeping: HashSet::new(),
            wanted: Vec::new(),
            looking: Vec::new(),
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
            lifted: None,
            newer: None,
            window: saved.window.map_or(START, |(w, h)| Size::new(w as f32, h as f32)),
            mini: None,
            mini_size: saved.mini.map_or(mini::LOW, |(w, h)| Size::new(w as f32, h as f32)),
            fullscreen: false,
            controls: true,
            pointer: Instant::now(),
            menu: None,
            dialog: None,
            status: None,
            import_job: None,
            watching: false,
            noticed: false,
            book: Book::default(),
            lyrics_offset: 0.0,
            cover: None,
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            thumb_order: VecDeque::new(),
            video_on: false,
            video: VideoState::Idle,
            video_retries: 0,
            glide: Glide::new(Arrangement::default()),
            card_size: 0.0,
            last_panel: Panel::Lyrics,
            reverted: None,
            picking: [0.0; 3],
            tools: Tools { missing: crate::tools::missing(), ..Tools::default() },
            fonts: Vec::new(),
            logo: Handle::from_bytes(TUX_PNG),
            iced_theme: Theme::Dark,
            theme_name: theme::read_current_theme_name(),
            audio_events,
            mpris_cmds: Arc::new(Mutex::new(Some(mpris_cmd_rx))),
            mpris_tx,
            tray_cmds: Arc::new(Mutex::new(Some(tray_cmd_rx))),
            calls: Arc::new(Mutex::new(crate::once::calls())),
            put_away: false,
            tray_tx,
            phone_events: Arc::new(Mutex::new(Some(phone_rx))),
            phone: Phone { server: None, events: phone_tx, error: None, links: Vec::new(), link: 0, address: String::new(), qr: None, code: String::new() },
            cfg,
        };
        app.apply_look();
        let _ = app.run_phone(); // (nothing more to do before there is a library)
        app.tell(MprisUpdate::Volume(volume as f64));
        app.tell(MprisUpdate::Shuffle(app.queue.shuffle));
        app.tell(MprisUpdate::Loop(app.loop_status()));
        app.tell(MprisUpdate::Status(PlaybackStatus::Stopped));
        app.glide = Glide::new(app.arrangement());
        let scan = app.scan();
        let newer = app.look_for_newer();
        (app, Task::batch([scan, newer, Task::future(crate::tools::keep_fresh()).discard()]))
    }

    // ── What the views ask ───────────────────────────────────────────────────

    pub fn song(&self, path: &Path) -> Option<&SongRef> {
        self.library.iter().find(|s| s.path() == path)
    }

    /// A song that is shown but isn't in the library.
    pub fn guest(&self, path: &Path) -> Option<SongRef> {
        let known = self.found.songs.iter().chain(&self.discover).chain(&self.opened.songs).chain(&self.queue.songs).chain(&self.current);
        known.into_iter().find(|s| s.path() == path).cloned().or_else(|| self.wanted.iter().filter_map(stream::of_row).find(|s| s.path() == path))
    }

    /// The library's own version of a song from YouTube.
    pub fn own(&self, path: &Path) -> Option<&SongRef> {
        let id = stream::id_of(path)?;
        self.library.iter().find(|s| s.track.yt_id.as_deref() == Some(id))
    }

    pub fn is_liked(&self, path: &Path) -> bool {
        self.liked.contains(path) || self.own(path).is_some_and(|s| self.liked.contains(s.path()))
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
            Page::Search => self.list.clone(),
            Page::Twice => playlist_io::twice(&self.library),
            Page::Mix(name) => self.mixes.iter().find(|m| m.name == *name).map(|m| m.songs.clone()).unwrap_or_default(),
            _ => self.library.clone(),
        }
    }

    pub fn last_played(&self, path: &Path) -> String {
        persist::get(|db| db.recently_played.iter().find(|(p, _)| p == path).map(|(_, d)| d.clone()).unwrap_or_default())
    }

    /// Colour for the lyrics: tinted with the cover when that is bright
    /// (white would wash out on it), the theme's text colour otherwise.
    pub fn lyrics_color(&self) -> iced::Color {
        if let Some(own) = theme::parse_color_str(&self.cfg.lyrics_color) {
            return own;
        }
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
        match self.queue.repeat {
            Repeat::Off => LoopStatus::None,
            Repeat::All => LoopStatus::Playlist,
            Repeat::One => LoopStatus::Track,
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        // (Long enough to read it.)
        let time = Duration::from_millis((text.chars().count() as u64 * 60).max(6000));
        self.status = Some((text, Instant::now() + time));
    }

    fn save_state(&self) {
        crate::state::save(&crate::state::SavedState {
            volume: Some(self.volume),
            show_lyrics: Some(self.panel == Some(Panel::Lyrics)),
            lyrics_width: Some(self.panel_width),
            sidebar_width: Some(self.sidebar_width),
            window: (!self.fullscreen).then_some(self.mini.as_ref().map_or(self.window, |m| m.usual)).map(|s| (s.width as u32, s.height as u32)),
            mini: Some((self.mini_size.width as u32, self.mini_size.height as u32)),
            lyrics_romaji: None,
            page: if self.cfg.start_page == "last" { serde_json::to_string(&self.page).ok() } else { None },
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
        icons::set_fonts(&self.cfg.ui_font, &self.cfg.lyrics_font);
        if let Some(server) = &self.phone.server {
            server.set_look(phone::Look::now());
        }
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
        let mut list = match self.page {
            Page::Search => self.search(),
            _ if self.page.is_list() => self.songs_of(&self.page),
            _ => Vec::new(),
        };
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
        self.wanted = match &self.page {
            Page::Playlist(name) => persist::get(|db| db.wanted.get(name).cloned()).unwrap_or_default(),
            _ => Vec::new(),
        };
    }

    /// Artists, albums and genres, after the library changed.
    fn regroup(&mut self) {
        let hidden = |name: &str, artist: bool| self.hidden.iter().any(|(n, a)| *a == artist && n == name);
        let group = |page: fn(String) -> Page, name_of: &dyn Fn(&SongRef) -> String, picture_of: &dyn Fn(&SongRef) -> Option<Picture>| -> Vec<Group> {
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
                if let Some(own) = page(g.name.clone()).pictured().and_then(|p| pictures::own(&p)) {
                    (g.cover, g.picture) = (own, None);
                } else if let Some(p) = g.picture.as_ref().filter(|p| p.is_here()) {
                    g.cover = p.file();
                }
                g
            };
            order.into_iter().filter_map(|k| found.remove(&k)).map(with_picture).collect()
        };
        let has_own = |artist: &str| self.cfg.look_up && !artist.is_empty() && artist != crate::locale::get().unknown && !shows_cover(artist);
        let mut artists = group(Page::Artist, &|s| artist_of(s).to_string(), &|s| has_own(&s.artist).then(|| Picture::Artist(s.artist.to_lowercase())));
        let mut albums = group(Page::Album, &|s| s.album.clone(), &|s| (!s.album_art.is_empty()).then(|| Picture::Album(s.album_art.clone())));
        let genres = group(Page::Genre, &|s| s.genre.clone(), &|_| None);
        artists.retain(|g| !hidden(&g.name, true));
        albums.retain(|g| !hidden(&g.name, false));
        (self.artists, self.albums, self.genres) = (artists, albums, genres);
    }

    /// What the library has for the words in the search box. Songs with them
    /// only in their lyrics come last.
    fn search(&mut self) -> Vec<SongRef> {
        let found = self.index.find(&self.library, &self.query, self.field, |p| self.play_count(p));
        let mut songs = found.songs;
        for (song, _) in &found.lines {
            if !songs.iter().any(|s| s.path() == song.path()) {
                songs.push(song.clone());
            }
        }
        self.lines = found.lines.into_iter().map(|(s, line)| (s.path().to_path_buf(), line)).collect();

        let meant = self.index.meant(&self.query);
        let meant = |name: &str| !name.is_empty() && meant(name);
        let (artists, albums) = (matches!(self.field, Field::All | Field::Artist), matches!(self.field, Field::All | Field::Album));
        let artists = self.artists.iter().filter(|g| artists && meant(&g.name)).map(|g| Page::Artist(g.name.clone())).take(4);
        let albums = self.albums.iter().filter(|g| albums && meant(&g.name)).map(|g| Page::Album(g.name.clone())).take(4);
        let playlists = persist::playlist_names().into_iter().filter(|n| self.field == Field::All && meant(n)).map(Page::Playlist).take(4);
        let groups = artists.chain(albums).chain(playlists).collect();
        self.found_groups = groups;
        songs
    }

    /// Works out the figures of "Your listening", if they are being looked at.
    fn count_listening(&mut self) {
        if self.page == Page::Listening {
            self.figures.1 = crate::history::figures(self.figures.0, &self.library);
        }
    }

    fn set_library(&mut self, tracks: Vec<Track>) -> Task<Message> {
        let shown = self.list.first().map(|s| s.path().to_path_buf());
        self.library = tracks.into_iter().map(|t| Arc::new(Song::new(t, self.cfg.clean_titles))).collect();
        playlist_io::fill(&self.library);
        let first = !std::mem::replace(&mut self.scanned, true);
        // The queue and the playing song keep their place, with new names.
        // Songs from YouTube that are in the library now become its own.
        let by_path: HashMap<PathBuf, SongRef> = self.library.iter().map(|s| (s.path().to_path_buf(), s.clone())).collect();
        let by_id: HashMap<&str, &SongRef> = self.library.iter().filter_map(|s| Some((s.track.yt_id.as_deref()?, s))).collect();
        let find = |p: &Path| by_path.get(p).or_else(|| by_id.get(stream::id_of(p)?).copied()).cloned();
        self.queue.renew(find);
        for songs in [&mut self.found.songs, &mut self.discover, &mut self.opened.songs] {
            songs.iter_mut().for_each(|s| *s = find(s.path()).unwrap_or_else(|| s.clone()));
        }
        let new = self.current.as_ref().and_then(|s| find(s.path()));
        let moved = new.as_ref().map(|s| s.path()) != self.current.as_ref().map(|s| s.path());
        if new.is_some() {
            self.current = new;
        }
        self.indexed = false;
        let carry_on = if first && self.cfg.carry_on { self.carry_on(&by_path) } else { Task::none() };
        let carry_on = if first { Task::batch([carry_on, self.update(Message::Discover(false))]) } else { carry_on };
        self.mark_own_releases();
        if self.cfg.mixes {
            self.mixes = crate::mixes::of(&self.library);
        }
        let carry_on = if moved { Task::batch([carry_on, self.find_lyrics()]) } else { carry_on };
        self.regroup();
        self.refresh();
        self.count_listening();
        let carry_on = Task::batch([carry_on, self.find_new_releases()]);
        let index = match &self.phone.server {
            Some(server) => {
                server.set_library(&self.library, &[]);
                self.make_index()
            }
            None => Task::none(),
        };
        let carry_on = Task::batch([carry_on, index]);
        // An open album that has another name now stays open.
        let shown = shown.and_then(|p| self.song(&p).cloned());
        match (&mut self.page, shown) {
            (Page::Album(name), Some(s)) if self.list.is_empty() && !s.album.is_empty() => name.clone_from(&s.album),
            (Page::Genre(name), Some(s)) if self.list.is_empty() && !s.genre.is_empty() => name.clone_from(&s.genre),
            _ => return Task::batch([carry_on, self.leave_empty_groups()]),
        }
        self.refresh();
        Task::batch([carry_on, self.leave_empty_groups()])
    }

    /// The queue as it was when the player was closed, ready to go on.
    fn carry_on(&mut self, by_path: &HashMap<PathBuf, SongRef>) -> Task<Message> {
        if self.current.is_some() {
            return Task::none();
        }
        let Some(at) = self.queue.load(|p| by_path.get(p).cloned().or_else(|| stream::remember(p))) else { return Task::none() };
        let Some(song) = self.queue.current().cloned() else { return Task::none() };
        if !stream::is_here(song.path()) {
            self.current = Some(song);
            return Task::none();
        }
        self.audio.send(AudioCommand::Load(song.path().to_path_buf(), at));
        self.listening.begin(&song, false);
        self.lyrics_offset = persist::lyrics_offset(&song.path().to_path_buf());
        self.current = Some(song.clone());
        self.state = PlaybackState::Paused;
        self.tell(MprisUpdate::Shuffle(self.queue.shuffle));
        self.tell(MprisUpdate::Loop(self.loop_status()));
        self.tell_track(None);
        self.tell(MprisUpdate::Status(PlaybackStatus::Paused));
        Task::batch([find_cover(song.path().to_path_buf()), self.find_lyrics()])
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

    fn play_list(&mut self, mut songs: Vec<SongRef>, from: Option<&Path>, shuffled: bool) -> Task<Message> {
        // Unwanted songs are heard only when they are picked themselves.
        songs.retain(|s| from == Some(s.path()) || !is_unwanted(s));
        if songs.is_empty() {
            return Task::none();
        }
        self.coming = None;
        if shuffled {
            self.queue.shuffle = true;
            self.tell(MprisUpdate::Shuffle(true));
        }
        self.queue.fill(songs, from);
        self.queue.save();
        self.start(self.queue.pos)
    }

    fn start(&mut self, pos: usize) -> Task<Message> {
        self.queue.go_to(pos);
        let Some(song) = self.queue.current().cloned() else { return Task::none() };
        // What isn't wanted any more needn't be fetched.
        let coming = self.coming.as_ref().map(|s| s.path());
        self.fetching.retain(|p, handle| handle.is_some() && (p == song.path() || Some(p.as_path()) == coming));
        if !stream::is_here(song.path()) {
            self.stop();
            self.waiting = true;
            self.cover = None;
            self.current = Some(song.clone());
            self.tell_track(None);
            return Task::batch([self.fetch(song), self.sync_video(), self.find_lyrics()]);
        }
        self.waiting = false;
        self.audio.send(AudioCommand::Play(song.path().to_path_buf()));
        self.began()
    }

    /// Has a song brought from YouTube, to be played.
    fn fetch(&mut self, song: SongRef) -> Task<Message> {
        let path = song.path().to_path_buf();
        if self.fetching.contains_key(&path) {
            return Task::none();
        }
        let done = path.clone();
        let (task, handle) = Task::perform(stream::fetch(song), move |result| Message::Fetched(done.clone(), result)).abortable();
        self.fetching.insert(path, Some(handle.abort_on_drop()));
        task
    }

    /// The next song, if it still has to come from YouTube.
    fn to_fetch(&self) -> Option<SongRef> {
        let next = self.queue.after(true).filter(|_| self.is_playing()).and_then(|i| self.queue.songs.get(i))?;
        (!self.fetching.contains_key(next.path()) && !stream::is_here(next.path())).then(|| next.clone())
    }

    /// The queue's song has begun: it was started, or the last one ended.
    fn began(&mut self) -> Task<Message> {
        let Some(song) = self.queue.current().cloned() else { return Task::none() };
        let path = song.path().to_path_buf();
        self.state = PlaybackState::Playing;
        self.lyrics_offset = persist::lyrics_offset(&path);
        self.screen.blank();
        self.video = VideoState::Idle;
        self.video_retries = 0;

        self.listening.begin(&song, true);
        let guest = stream::is_guest(&path);
        let mut more = Task::none();
        if self.cfg.when_over == "more" && self.queue.after(true).is_none() {
            if guest {
                more = Task::perform(stream::radio(song.clone(), self.library.clone()), |r| Message::RadioFound(r, false));
            } else {
                self.queue.add_more(&self.library, is_unwanted);
                self.queue.save();
            }
        }
        self.queue.save_place(Duration::ZERO);
        if guest {
            stream::heard(&path);
        } else {
            persist::add_to_recently_played(path.clone());
        }
        if self.page == Page::Recent {
            self.refresh();
        }
        self.count_listening();

        self.current = Some(song.clone());
        self.tell_track(None);
        self.tell(MprisUpdate::Status(PlaybackStatus::Playing));
        let _ = self.tray_tx.send(format!("{} — {}", song.title, song.artist));
        if self.cfg.notifications {
            crate::system::notify(APP_NAME, &format!("{} — {}", song.title, song.artist), "tort-music-player");
        }
        Task::batch([find_cover(path), self.find_lyrics(), self.sync_video(), more])
    }

    /// Every few seconds while music plays.
    fn tick(&mut self) {
        self.look_again();
        self.queue.save_place(self.clock.position());
        if let Some(song) = self.listening.just_counted() {
            let path = song.path().to_path_buf();
            if !stream::is_guest(&path) {
                self.plays.insert(path.clone(), persist::increment_play_count(path));
            }
            self.failed = 0;
            if self.page == Page::MostPlayed {
                self.refresh();
            }
        }
    }

    /// Shows what the terminal client has changed, if it is open too.
    fn look_again(&mut self) {
        if persist::look_again() {
            self.read_library();
            self.regroup();
            self.refresh();
        }
    }

    fn read_library(&mut self) {
        (self.liked, self.plays, self.hidden, self.grouped) = persist::get(|db| (db.favorites.clone(), db.play_counts.clone(), db.hidden_artists_albums.clone(), db.group_by_album));
    }

    /// Marks songs, or all of an artist's, as not to be played; or takes the
    /// marks away.
    fn set_unwanted(&mut self, songs: &[PathBuf], artist: Option<&str>, on: bool) -> Task<Message> {
        crate::queue::set_unwanted(songs, artist, on);
        if !on {
            return Task::none();
        }
        self.discover.retain(|s| !is_unwanted(s));
        self.new_releases.retain(|r| !is_unwanted_artist(&r.artist));
        let gone: HashSet<PathBuf> = self.queue.songs.iter().filter(|s| is_unwanted(s) && !self.is_current(s.path())).map(|s| s.path().to_path_buf()).collect();
        self.queue.forget(|s| gone.contains(s.path()));
        self.queue.save();
        match &self.current {
            Some(c) if self.is_playing() && is_unwanted(c) => self.next(false),
            _ => Task::none(),
        }
    }

    fn look_for_newer(&self) -> Task<Message> {
        if !self.cfg.updates {
            return Task::none();
        }
        Task::perform(update::look("CodingTort/vr_hv1-music-player"), Message::Newer)
    }

    fn tell_track(&self, art_url: Option<String>) {
        if let Some(s) = &self.current {
            crate::discord::now(s);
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
        self.listening.set_playing(false);
        self.queue.save_place(self.clock.position());
        self.state = PlaybackState::Paused;
        self.tell(MprisUpdate::Status(PlaybackStatus::Paused));
    }

    fn resume(&mut self) {
        self.audio.send(AudioCommand::Resume);
        self.listening.set_playing(true);
        self.state = PlaybackState::Playing;
        self.tell(MprisUpdate::Status(PlaybackStatus::Playing));
    }

    fn stop(&mut self) {
        self.audio.send(AudioCommand::Stop);
        self.listening.end();
        self.waiting = false;
        self.state = PlaybackState::Stopped;
        self.queue.save_place(Duration::ZERO);
        self.tell(MprisUpdate::Status(PlaybackStatus::Stopped));
    }

    fn toggle_play(&mut self) -> Task<Message> {
        match self.state {
            PlaybackState::Playing => self.pause(),
            PlaybackState::Paused => self.resume(),
            PlaybackState::Stopped if self.waiting => {
                self.waiting = false;
                self.fetching.clear();
            }
            PlaybackState::Stopped if !self.queue.is_empty() => return self.start(self.queue.pos),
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
        match self.queue.after(by_itself).filter(|_| !(by_itself && self.sleep.take_if(|s| *s == Sleep::EndOfSong).is_some())) {
            Some(i) => self.start(i),
            None => {
                self.stop();
                Task::none()
            }
        }
    }

    fn previous(&mut self) -> Task<Message> {
        // As everywhere: back to the start of the song first.
        if self.clock.position() > Duration::from_secs(3) || self.queue.songs.len() < 2 {
            self.audio.send(AudioCommand::Seek(Duration::ZERO));
            return Task::none();
        }
        self.queue.before().map_or_else(Task::none, |i| self.start(i))
    }

    /// Goes to sleep then, or not at all.
    fn set_sleep(&mut self, sleep: Option<Sleep>) -> Task<Message> {
        if self.sleep.take().is_some_and(|s| matches!(s, Sleep::At(t) if t < Instant::now() + SLEEPY)) && self.is_playing() {
            self.audio.send(AudioCommand::Resume); // it was fading out already
        }
        self.sleep = sleep;
        let Some(Sleep::At(at)) = sleep else { return Task::none() };
        Task::perform(tokio::time::sleep_until((at - SLEEPY).into()), move |_| Message::Sleepy(at))
    }

    /// Gets names and lyrics ready to be searched.
    fn make_index(&mut self) -> Task<Message> {
        if std::mem::replace(&mut self.indexed, true) {
            return Task::none();
        }
        Task::perform(search::Index::build(self.library.clone()), |index| Message::Indexed(Arc::new(index)))
    }

    /// Songs that come next, or at the end.
    fn enqueue(&mut self, songs: Vec<SongRef>, next: bool) -> Task<Message> {
        self.menu = None;
        if self.current.is_none() {
            return self.play_list(songs, None, false);
        }
        if next {
            self.say(count(songs.len(), "song plays next", "songs play next"));
            self.queue.play_next(songs);
        } else {
            self.say(count(songs.len(), "song added to the queue", "songs added to the queue"));
            self.queue.add(songs);
        }
        self.queue_changed();
        Task::none()
    }

    fn queue_changed(&mut self) {
        self.queue.save();
        self.queue.save_place(self.clock.position());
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
        let in_mini = self.mini.is_some() && mini::has_lyrics(self.window);
        if self.panel != Some(Panel::Lyrics) && !self.now_open && !in_mini {
            return Task::none();
        }
        let q = Query::from(&song.track);
        Task::batch(self.book.needed(&q).into_iter().map(|job| Task::perform(job.run(), Message::LyricsReady)))
    }

    /// Other lyrics were chosen for the song in the dialog.
    fn took_lyrics(&mut self) -> Task<Message> {
        let Some(Dialog::Lyrics(d)) = self.dialog.take() else { return Task::none() };
        self.book.forget(d.song.path());
        // (The others were timed differently.)
        persist::set_lyrics_offset(d.song.path().to_path_buf(), 0.0);
        if self.is_current(d.song.path()) {
            self.lyrics_offset = 0.0;
        }
        self.say(format!("“{}” has these lyrics from now on", d.song.title));
        self.find_lyrics()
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

    pub fn songs(&self, paths: &[PathBuf]) -> Vec<SongRef> {
        paths.iter().filter_map(|p| self.song(p).cloned().or_else(|| self.guest(p))).collect()
    }

    fn go(&mut self, page: Page) -> Task<Message> {
        self.menu = None;
        self.now_open = false;
        // An artist of whom the library has nothing: YouTube has.
        if let Page::Artist(name) = &page {
            if self.scanned && !self.library.iter().any(|s| same_name(artist_of(s), name)) {
                return self.update(Message::MoreFrom(name.clone()));
            }
        }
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
        self.count_listening();
        if self.cfg.start_page == "last" {
            self.save_state();
        }
        let top = Task::batch([self.to_the_top(), self.ask_for_releases()]);
        if let Page::Settings(section) = self.page {
            self.section = section;
            if self.fonts.is_empty() {
                return Task::batch([top, Task::perform(installed_fonts(), Message::Fonts)]);
            }
            if section == Section::Sound {
                return Task::batch([top, find_outputs()]);
            }
            if section == Section::Phone {
                return Task::batch([top, self.find_phone_links()]);
            }
        }
        top
    }

    /// Asks the catalogue about the artist or release of this page.
    fn ask_for_releases(&mut self) -> Task<Message> {
        match self.page.clone() {
            Page::Releases(artist) if self.releases.of != artist || self.releases.error.is_some() => {
                self.releases = Releases { of: artist.clone(), asking: true, ..Releases::default() };
                let songs = self.songs_of(&Page::Artist(artist.clone()));
                Task::perform(releases::of(artist.clone(), songs), move |found| Message::ReleasesFound(artist.clone(), found))
            }
            Page::Release(r) if self.opened.id != r.id || self.opened.error.is_some() => {
                let id = r.id;
                self.opened = Opened { id, asking: r.is_out(), ..Opened::default() };
                if !r.is_out() {
                    return Task::none();
                }
                Task::perform(releases::songs(*r, self.library.clone()), move |found| Message::ReleaseSongs(id, found))
            }
            _ => Task::none(),
        }
    }

    /// What the library's artists brought out lately.
    fn find_new_releases(&self) -> Task<Message> {
        const MOST: usize = 60;
        if !self.cfg.look_up || self.library.is_empty() {
            return Task::none();
        }
        let mut of: HashMap<&str, Vec<SongRef>> = HashMap::new();
        for s in self.library.iter().filter(|s| !s.artist.is_empty() && s.artist != crate::locale::get().unknown) {
            of.entry(&s.artist).or_default().push(s.clone());
        }
        // Those that are heard most, if they are many.
        let mut artists: Vec<(String, Vec<SongRef>)> = of.into_iter().filter(|(name, _)| !is_unwanted_artist(name)).map(|(name, songs)| (name.to_string(), songs)).collect();
        artists.sort_by_cached_key(|(name, songs)| (std::cmp::Reverse(songs.iter().map(|s| self.play_count(s.path())).sum::<u32>() + songs.len() as u32), name.clone()));
        artists.truncate(MOST);
        Task::perform(releases::new_ones(artists, self.library.clone()), Message::NewReleases)
    }

    fn mark_own_releases(&mut self) {
        for (r, own) in &mut self.releases.all {
            *own = r.is_in(&self.library);
        }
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
        if self.cfg.click_plays && !self.modifiers.command() && !self.modifiers.shift() {
            return self.update(Message::PlayFrom(self.page.clone(), Some(path)));
        }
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

    /// Makes a playlist named after `stem` (never replacing one) from `rows`.
    /// Songs the library doesn't have are downloaded one by one from
    /// `link(row)`, if it is known which videos they are.
    fn begin_import(&mut self, stem: String, rows: Vec<playlist_io::Row>, link: impl Fn(&playlist_io::Row) -> String) -> Task<Message> {
        let existing: HashSet<String> = persist::playlist_names().into_iter().collect();
        let name = (1..).map(|n| if n == 1 { stem.clone() } else { format!("{stem} ({n})") }).find(|n| !existing.contains(n)).unwrap_or(stem);
        let have: HashSet<&str> = self.library.iter().filter_map(|s| s.track.yt_id.as_deref()).collect();
        let mut queued = HashSet::new();
        let pending: VecDeque<String> =
            rows.iter().filter(|r| !r.id.is_empty() && !have.contains(r.id.as_str()) && queued.insert(r.id.clone())).map(&link).collect();
        let (found, missing) = playlist_io::make(&name, rows, &self.library);
        if pending.is_empty() || self.import_job.is_some() {
            let songs = count(found, "song", "songs");
            self.say(match missing {
                0 => format!("“{name}” is here, with {songs}"),
                _ => format!("“{name}” is here, with {songs}. {missing} more aren't in your music yet: see below"),
            });
            return self.go(Page::Playlist(name));
        }
        let total = pending.len();
        self.import_job = Some(ImportJob { name, pending, total, done: 0, failed: 0, why: String::new() });
        Task::done(Message::ImportNext)
    }

    // ── Dragging ─────────────────────────────────────────────────────────────

    /// Whether what is being dragged can go to this place, and if it is there
    /// now, how that shows.
    pub fn spot(&self, spot: Spot) -> (Option<Spot>, Option<Mark>) {
        let Some(l) = &self.lifted else { return (None, None) };
        let side = |down: bool| if down { Mark::Below } else { Mark::Above };
        let mark = match (&l.what, &spot) {
            (What::Songs(..), Spot::Playlist(_) | Spot::Liked) => Mark::Whole,
            (What::Songs(_, Spot::Row(from)), Spot::Row(to)) if from != to && self.can_reorder() => side(from < to),
            (What::Songs(_, Spot::Queue(from)), Spot::Queue(to)) if from != to && *to > self.queue.pos => side(from < to),
            (What::Songs(_, Spot::Row(_)), Spot::Queue(to)) if *to > self.queue.pos => Mark::Above,
            (What::Playlist(from), Spot::Playlist(to)) if from != to => {
                let names = persist::playlist_names();
                let at = |n: &String| names.iter().position(|p| p == n);
                side(at(from) < at(to))
            }
            _ => return (None, None),
        };
        let here = l.over.as_ref() == Some(&spot);
        (Some(spot), here.then_some(mark))
    }

    /// Whether the shown list is in an order that the listener makes.
    fn can_reorder(&self) -> bool {
        matches!(self.page, Page::Playlist(_)) && self.sort.is_none() && !self.grouped
    }

    fn dropped(&mut self, what: What, over: Option<Spot>) -> Task<Message> {
        match (what, over) {
            (What::Songs(songs, _), Some(Spot::Playlist(name))) => {
                let there = persist::get(|db| db.playlists.get(&name).cloned()).unwrap_or_default();
                let new: Vec<PathBuf> = songs.into_iter().filter(|s| !there.contains(s)).collect();
                self.say(match new.len() {
                    0 => format!("It is in “{name}” already"),
                    n => format!("{} to “{name}”", count(n, "song added", "songs added")),
                });
                new.into_iter().for_each(|s| persist::add_to_playlist(name.clone(), s));
                self.refresh();
            }
            (What::Songs(songs, _), Some(Spot::Liked)) => {
                let new: Vec<PathBuf> = songs.into_iter().filter(|s| !self.is_liked(s)).collect();
                self.say(if new.is_empty() { "You like it already".into() } else { count(new.len(), "song liked", "songs liked") });
                if !new.is_empty() {
                    return self.update(Message::Like(new));
                }
            }
            (What::Songs(songs, Spot::Row(from)), Some(Spot::Row(to))) => {
                if let (Page::Playlist(name), Some(there)) = (&self.page, self.list.get(to)) {
                    persist::move_in_playlist(name, &songs, there.path(), from < to);
                    self.refresh();
                }
            }
            (What::Songs(_, Spot::Queue(from)), Some(Spot::Queue(to))) => return self.update(Message::QueueMove(from, to)),
            (What::Songs(songs, _), Some(Spot::Queue(to))) => {
                let songs = self.songs(&songs);
                self.queue.insert(to, songs);
                self.queue_changed();
            }
            (What::Playlist(from), Some(Spot::Playlist(to))) => persist::move_playlist(&from, &to),
            (What::Songs(_, Spot::Row(_)), None) if matches!(self.page, Page::Playlist(_)) && !self.can_reorder() && pointer().x > self.sidebar_space() => {
                self.say("Songs can be moved when the list isn't sorted: click the arrow next to the column's name away");
            }
            _ => {}
        }
        Task::none()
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
                self.queue.set_shuffle(!self.queue.shuffle);
                self.queue_changed();
                self.tell(MprisUpdate::Shuffle(self.queue.shuffle));
            }
            Message::CycleRepeat => {
                self.queue.repeat = self.queue.repeat.turn();
                self.queue_changed();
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
            Message::PlayNext(paths) => return self.enqueue(self.songs(&paths), true),
            Message::Enqueue(paths) => return self.enqueue(self.songs(&paths), false),
            Message::PlayGuest(song) => {
                self.menu = None;
                if self.is_playing() && !stream::is_here(song.path()) {
                    self.say(format!("“{}” starts in a few seconds", song.title));
                    self.fetching.retain(|_, handle| handle.is_some());
                    self.coming = Some(song.clone());
                    return self.fetch(song);
                }
                // One of the new songs on the home page: the others follow.
                let from = song.path().to_path_buf();
                // The same with the songs of a release.
                let shown: &[SongRef] = match self.page {
                    Page::Home => &self.discover,
                    Page::Release(_) => &self.opened.songs,
                    _ => &[],
                };
                let songs = if shown.iter().any(|s| s.path() == from) { shown.to_vec() } else { vec![song] };
                return self.play_list(songs, Some(&from), false);
            }
            Message::ReleasesFound(of, found) => {
                if self.releases.of == of {
                    self.releases.asking = false;
                    match found {
                        Ok(all) => self.releases.all = all.into_iter().map(|r| (r, false)).collect(),
                        Err(e) => self.releases.error = Some(e),
                    }
                    self.mark_own_releases();
                }
            }
            Message::ReleaseSongs(id, found) => {
                if self.opened.id != id {
                    return Task::none();
                }
                self.opened.asking = false;
                match found {
                    Ok(songs) => self.opened.songs = songs,
                    Err(e) => self.opened.error = Some(e),
                }
                if std::mem::take(&mut self.opened.play) {
                    return self.play_list(self.opened.songs.clone(), None, false);
                }
            }
            Message::ReleaseKind(albums) => {
                self.releases.albums = albums;
                return self.to_the_top();
            }
            Message::PlayRelease(r) => {
                let id = r.id;
                let go = self.go(Page::Release(r));
                if self.opened.id == id && self.opened.asking {
                    self.opened.play = true;
                    return go;
                }
                return Task::batch([go, self.play_list(self.opened.songs.clone(), None, false)]);
            }
            Message::NewReleases(new) => self.new_releases = new,
            Message::Fetched(path, result) => {
                let awaited = self.waiting && self.queue.current().is_some_and(|s| s.path() == path);
                self.fetching.insert(path.clone(), None);
                match result {
                    Ok(()) => {
                        self.fetching.remove(&path);
                        self.thumbs.retain(|(p, _), picture| *p != path || picture.is_some());
                        if let Some(song) = self.coming.take_if(|s| s.path() == path) {
                            return self.update(Message::PlayGuest(song));
                        }
                        if awaited {
                            return self.start(self.queue.pos);
                        }
                    }
                    Err(e) if self.coming.take_if(|s| s.path() == path).is_some() => self.say(format!("It can't be played: {e}")),
                    Err(e) if awaited => return self.update(Message::Audio(AudioEvent::Failed(e))),
                    // It is tried again when its turn comes.
                    Err(_) => {}
                }
            }
            Message::Keep(path, like) => {
                self.menu = None;
                let Some(id) = stream::id_of(&path).map(str::to_string) else { return Task::none() };
                if let Some(own) = self.own(&path).map(|s| s.path().to_path_buf()) {
                    return if like { self.update(Message::Like(vec![own])) } else { Task::none() };
                }
                if self.keeping.insert(path.clone()) {
                    let title = self.guest(&path).map(|s| s.title.clone()).unwrap_or_default();
                    self.say(format!("Adding “{title}” to your music…"));
                    let link = format!("https://www.youtube.com/watch?v={id}");
                    return Task::perform(async move { crate::youtube::download(&link).await }, move |r| Message::Kept(path.clone(), like, r));
                }
            }
            Message::Kept(path, like, result) => {
                self.keeping.remove(&path);
                let title = self.guest(&path).map(|s| s.title.clone()).unwrap_or_default();
                match result {
                    Ok(own) => {
                        if let Some(own) = own.filter(|_| like) {
                            persist::write(|db| db.favorites.insert(own.clone()));
                            self.liked.insert(own);
                        }
                        self.say(format!("“{title}” is in your music now"));
                        return self.scan();
                    }
                    Err(e) => self.say(format!("Couldn't add “{title}”: {e}")),
                }
            }
            Message::Radio(path) => {
                self.menu = None;
                if let Some(song) = self.songs(&[path]).pop() {
                    self.say(format!("Looking for songs that go with “{}”…", song.title));
                    return Task::perform(stream::radio(song, self.library.clone()), |r| Message::RadioFound(r, true));
                }
            }
            Message::RadioFound(Ok(mut songs), now) => {
                if now && !songs.first().is_some_and(|s| self.is_current(s.path()) && self.is_playing()) {
                    let first = songs.first().map(|s| s.path().to_path_buf());
                    return self.play_list(songs, first.as_deref(), false);
                }
                // The song goes on, others follow.
                if now {
                    self.queue.clear_rest();
                }
                songs.retain(|s| !is_unwanted(s) && !self.queue.songs.iter().any(|q| q.path() == s.path()));
                self.say(format!("{} up next", count(songs.len(), "song", "songs")));
                self.queue.add(songs);
                self.queue_changed();
            }
            Message::RadioFound(Err(e), now) => {
                if now {
                    self.say(format!("Couldn't find any: {e}"));
                }
            }
            Message::Discover(anew) => {
                if !self.cfg.discover || self.discovering || self.library.is_empty() {
                    return Task::none();
                }
                self.discovering = true;
                // What is liked or played most, else anything.
                let mut favourites: Vec<SongRef> = self.library.iter().filter(|s| s.track.yt_id.is_some() && !is_unwanted(s)).cloned().collect();
                favourites.sort_by_key(|s| std::cmp::Reverse(self.play_count(s.path()) + if self.is_liked(s.path()) { 10 } else { 0 }));
                favourites.truncate(20);
                return Task::perform(stream::discover(favourites, self.library.clone(), anew), Message::Discovered);
            }
            Message::Discovered(songs) => {
                self.discovering = false;
                self.discover = songs.into_iter().filter(|s| !is_unwanted(s)).collect();
            }
            Message::Indexed(index) => {
                if let Some(server) = &self.phone.server {
                    server.set_index(index.clone());
                }
                self.index = index;
                if self.page == Page::Search {
                    self.refresh();
                }
            }
            Message::LookOnYoutube => {
                let query = self.query.trim().to_string();
                if query.is_empty() || self.found.query == query && self.found.error.is_none() && self.page == Page::Search {
                    return Task::none();
                }
                let look = if self.page == Page::Search { Task::none() } else { self.update(Message::Search(query.clone())) };
                self.found = Found { query: query.clone(), searching: true, ..Found::default() };
                let n = self.cfg.yt_search_results;
                let ask = async move {
                    let found = if crate::youtube::looks_like_url(&query) { crate::youtube::resolve(&query).await.map(|r| r.items) } else { crate::youtube::search(&query, n).await };
                    (query, found)
                };
                return Task::batch([look, Task::perform(ask, |(query, found)| Message::FromYoutube(query, found))]);
            }
            Message::MoreFrom(name) => {
                let look = self.update(Message::Search(name));
                return Task::batch([look, self.update(Message::LookOnYoutube)]);
            }
            Message::FromYoutube(query, found) => {
                if query == self.found.query {
                    self.found.searching = false;
                    match found {
                        Ok(found) => {
                            self.found.songs = stream::songs(&found, &self.library);
                            let y = crate::ui::views::songs::to_youtube(self);
                            if self.page == Page::Search && y + 300.0 > self.scroll + crate::ui::views::songs::list_height(self) {
                                return iced::widget::operation::scroll_to(LIST_ID, iced::widget::scrollable::AbsoluteOffset { x: 0.0, y });
                            }
                        }
                        Err(e) => self.found.error = Some(e),
                    }
                }
            }
            Message::QueueJump(i) => return self.start(i),
            Message::QueueRemove(i) => {
                self.queue.remove(i);
                self.queue_changed();
            }
            Message::QueueClear => {
                self.queue.clear_rest();
                self.queue_changed();
            }
            Message::QueueMove(from, to) => {
                self.queue.move_to(from, to);
                self.queue_changed();
            }
            Message::QueueSave => {
                let (guests, songs): (Vec<PathBuf>, Vec<PathBuf>) = self.queue.songs.iter().map(|s| s.path().to_path_buf()).partition(|p| stream::is_guest(p));
                if !guests.is_empty() {
                    self.say(match guests.len() {
                        1 => "One song from YouTube isn't in your music and stays out of it".into(),
                        n => format!("{n} songs from YouTube aren't in your music and stay out of it"),
                    });
                }
                return self.update(Message::AskNew(songs));
            }
            Message::Tick => self.tick(),
            Message::LookAgain => {
                self.look_again();
                if self.import_job.is_none() && self.keeping.is_empty() && !std::mem::replace(&mut self.watching, true) {
                    let dir = self.cfg.music_path();
                    return Task::perform(async move { tokio::task::spawn_blocking(move || has_changed(&dir)).await.unwrap_or(false) }, Message::FolderLooked);
                }
            }
            Message::FolderLooked(changed) => {
                self.watching = false;
                if changed {
                    self.noticed = true;
                    return self.scan();
                }
            }
            Message::Listening(period) => {
                self.figures.0 = period;
                self.count_listening();
            }
            Message::Share(Shown::Words(path, first, n)) => {
                self.menu = None;
                let Some((sheet, song)) = self.book.sheet(&path).zip(self.current.clone().filter(|s| s.path() == path)) else { return Task::none() };
                let (Lyrics::Synced(all) | Lyrics::Plain(all)) = &sheet.lyrics else { return Task::none() };
                let more = [self.book.pronunciation(&path), self.book.translation(&path)];
                // (Between verses there are lines without words.)
                let lines = (first..all.len()).filter(|i| !all[*i].text.trim().is_empty()).take(n);
                let lines = lines.map(|i| (all[i].text.clone(), more.iter().filter_map(|m| m.as_ref()?.get(i).filter(|t| !t.trim().is_empty()).cloned()).collect())).collect();
                let old = match self.dialog.take() {
                    Some(Dialog::Share(Shown::Words(..), picture)) => picture,
                    _ => None,
                };
                self.dialog = Some(Dialog::Share(Shown::Words(path, first, n), old));
                let card = move || {
                    let img = load_cover(song.path()).and_then(|b| image::load_from_memory(&b).ok());
                    let cover = img.as_ref().map(|i| Handle::from_rgba(128, 128, crate::cover::square_cover(i, 128).into_raw()));
                    share::words(&share::Words { title: song.title.clone(), artist: song.artist.clone(), cover, backdrop: img.as_ref().map(make_backdrop), lines })
                };
                return Task::perform(picture_of(card), Message::Shared);
            }
            Message::Share(Shown::Listening) => {
                self.dialog = Some(Dialog::Share(Shown::Listening, None));
                let (period, figures) = self.figures.clone();
                let songs: Vec<PathBuf> = figures.songs.iter().take(share::MOST).map(|t| if stream::is_guest(&t.path) { t.path.with_file_name("small.jpg") } else { t.path.clone() }).collect();
                let artists: Vec<PathBuf> = figures.artists.iter().take(share::MOST).map(|t| self.group_of(&Page::Artist(t.name.clone())).map_or_else(|| t.path.clone(), |g| g.cover.clone())).collect();
                let card = move || {
                    let small = |all: &[PathBuf]| all.iter().map(|p| make_thumb(p, false)).collect();
                    share::listening(&Share { period, cover: figures.songs.first().and_then(|t| image::load_from_memory(&load_cover(&t.path)?).ok()).map(|img| make_backdrop(&img)), songs: small(&songs), artists: small(&artists), figures })
                };
                return Task::perform(picture_of(card), Message::Shared);
            }
            Message::Shared(picture) => {
                if let Some(Dialog::Share(_, shown)) = &mut self.dialog {
                    if picture.is_some() {
                        *shown = picture;
                    } else {
                        self.dialog = None;
                        self.say("Couldn't draw the picture");
                    }
                }
            }
            Message::SaveShared => {
                let Some(Dialog::Share(shown, Some((_, file)))) = &self.dialog else { return Task::none() };
                let name = match shown {
                    Shown::Words(path, ..) => self.song(path).map_or_else(|| "Lyrics".into(), |s| s.title.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], " ")),
                    Shown::Listening => format!("{} {}", share::title(self.figures.0), chrono::Local::now().format("%Y-%m-%d")),
                };
                let (file, name) = (file.clone(), format!("{name}.png"));
                let save = async move {
                    let to = rfd::AsyncFileDialog::new().set_file_name(name).add_filter("Picture", &["png"]).save_file().await?;
                    Some(std::fs::write(to.path(), file.as_slice()).map(|_| to.path().to_path_buf()).map_err(|e| e.to_string()))
                };
                return Task::perform(save, Message::SavedShared);
            }
            Message::SavedShared(None) => {}
            Message::SavedShared(Some(Ok(to))) => {
                self.dialog = None;
                self.say(format!("Saved in {}", to.display()));
            }
            Message::SavedShared(Some(Err(e))) => self.say(format!("Couldn't save it: {e}")),
            Message::ForgetHistory => {
                self.dialog = None;
                crate::history::forget();
                self.figures.1 = Figures::default();
            }
            Message::SetSleep(s) => {
                self.menu = None;
                return self.set_sleep(s);
            }
            Message::Outputs(all) => self.outputs = all,
            Message::Sleepy(at) => {
                if self.sleep == Some(Sleep::At(at)) && self.is_playing() {
                    self.audio.send(AudioCommand::FadeOut(SLEEPY));
                } else if self.sleep == Some(Sleep::At(at)) {
                    self.sleep = None;
                }
            }
            Message::Unwanted(songs, artist, on) => {
                self.menu = None;
                return self.set_unwanted(&songs, artist.as_deref(), on);
            }

            // ── Getting around ──
            Message::Go(page) => return self.go(page),
            // (The last part of that page.)
            Message::FromElsewhere => return self.go(Page::Settings(Section::Library)).chain(iced::widget::operation::snap_to_end(LIST_ID)),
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
                let index = self.make_index();
                return Task::batch([self.to_the_top(), self.sync_video(), index]);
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
                let is_whole = size.width >= LEAST.width && size.height >= LEAST.height;
                match &self.mini {
                    Some(m) if m.leaving && is_whole => self.mini = None,
                    Some(m) if !m.leaving && !is_whole => self.mini_size = size,
                    _ => {}
                }
                self.save_state();
                return Task::batch([self.sync_video(), self.find_lyrics()]);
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
            Message::Lift(what) => {
                self.menu = None;
                self.lifted = Some(Lifted {
                    what: match what {
                        // All the chosen songs come along.
                        What::Songs(one, from @ Spot::Row(_)) if one.iter().all(|p| self.selected.contains(p)) => {
                            What::Songs(self.list.iter().map(|s| s.path().to_path_buf()).filter(|p| self.selected.contains(p)).collect(), from)
                        }
                        what => what,
                    },
                    over: None,
                });
            }
            Message::Over(spot) => {
                if let Some(l) = &mut self.lifted {
                    l.over = Some(spot);
                }
            }
            Message::NotOver(spot) => {
                if let Some(l) = self.lifted.as_mut().filter(|l| l.over.as_ref() == Some(&spot)) {
                    l.over = None;
                }
            }
            Message::Edge => {
                const NEAR: f32 = 56.0;
                let (at, top, bottom) = (pointer(), 56.0 + NEAR, self.window.height - 100.0 - NEAR);
                let by = (at.y - top).min(0.0) + (at.y - bottom).max(0.0);
                if by != 0.0 && at.x > self.sidebar_space() && self.page.is_list() {
                    return iced::widget::operation::scroll_by(LIST_ID, iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: by.clamp(-NEAR, NEAR) * 0.3 });
                }
            }
            Message::DragEnd if self.lifted.is_some() => {
                if let Some(Lifted { what, over }) = self.lifted.take() {
                    return self.dropped(what, over);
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
            Message::Mini if self.mini.is_some() => return self.grow(),
            Message::Mini => {
                let leave = if self.fullscreen { self.set_fullscreen(false) } else { Task::none() };
                return leave.chain(window::latest().and_then(window::is_maximized).map(Message::Shrink));
            }
            Message::Shrink(maximized) => return self.shrink(maximized),
            Message::MiniLyrics => {
                self.mini_size = if mini::has_lyrics(self.window) { mini::LOW } else { mini::TALL };
                let to = self.mini_size;
                return window::latest().and_then(move |id| window::resize(id, to));
            }
            Message::MiniMove => return window::latest().and_then(window::drag),
            Message::MiniResize => return window::latest().and_then(|id| window::drag_resize(id, window::Direction::SouthEast)),
            Message::Escape => {
                if self.mini.is_some() {
                    return self.grow();
                } else if self.menu.take().is_some() {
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
                if let Menu::Color(which) = menu {
                    self.picking = theme::to_hsv(which.color(&self.cfg));
                }
                let look = if menu == Menu::Sound { find_outputs() } else { Task::none() };
                self.menu = Some((menu, pointer()));
                return look;
            }
            Message::CloseMenu => self.menu = None,
            Message::OpenDialog(d) => {
                self.menu = None;
                // (A suggested name is there to be typed over.)
                let named = matches!(d, Dialog::Playlist(_));
                self.dialog = Some(d);
                let focus = iced::widget::operation::focus(DIALOG_ID);
                return if named { Task::batch([focus, iced::widget::operation::select_all(DIALOG_ID)]) } else { focus };
            }
            Message::CloseDialog => self.dialog = None,

            // ── Library ──
            Message::Scanned(tracks) => {
                let new = tracks.len().saturating_sub(self.library.len());
                if std::mem::take(&mut self.noticed) && new > 0 {
                    self.say(format!("{} in your music folder", count(new, "new song", "new songs")));
                }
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
                // One from YouTube is added to the library for it.
                if let Some(guest) = paths.iter().find(|p| stream::is_guest(p)) {
                    return self.update(Message::Keep(guest.clone(), true));
                }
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
                    crate::system::open(dir);
                }
            }
            Message::CopyLink(link) => {
                self.menu = None;
                self.say(if link.contains("://") { "Link copied" } else { "Copied" });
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
                if self.cfg.mixes {
                    self.mixes = crate::mixes::of(&self.library);
                }
                self.asked.clear();
                return Task::batch([self.look_up_albums(), self.find_new_releases(), self.look_for_newer()]);
            }
            Message::Newer(n) => self.newer = n.filter(|n| persist::get(|db| db.seen_version != n.version)),
            Message::OpenLink(link) => _ = crate::system::open(link),
            Message::HideNewer(look) => {
                if let Some(n) = self.newer.take() {
                    if look {
                        crate::system::open(&n.link);
                    }
                    persist::write(|db| db.seen_version = n.version);
                }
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
            Message::PickPicture(page) => {
                self.menu = None;
                return Task::perform(ask_for_image(), move |path| Message::PickedPicture(page.clone(), path));
            }
            Message::PickedPicture(_, None) => {}
            Message::PickedPicture(page, Some(path)) => return self.own_picture(page, Some(path)),
            Message::UsualPicture(page) => return self.own_picture(page, None),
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
                        let p = if stream::is_guest(&path) { stream::picture(&path, large).await.unwrap_or_default() } else { path.clone() };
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
            Message::KeepMix(name) => {
                self.menu = None;
                let songs = self.songs_of(&Page::Mix(name.clone())).iter().map(|s| s.path().to_path_buf()).collect();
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
                        self.rename_playlist(old, name);
                        self.dialog = None;
                    }
                    PlaylistDialog::Delete { name } => {
                        self.dialog = None;
                        return self.delete_playlist(name);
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
                let csv = playlist_io::to_csv(songs.iter().map(|s| &s.track));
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
                    async { rfd::AsyncFileDialog::new().add_filter("Playlists", &["csv", "tsv", "txt", "json", "xml", "m3u", "m3u8"]).pick_files().await.unwrap_or_default().iter().map(|h| h.path().to_path_buf()).collect() },
                    Message::ImportFrom,
                );
            }
            Message::ImportFrom(paths) => {
                let mut all = Vec::new();
                for path in paths {
                    match playlist_io::open(&path) {
                        Ok(lists) => all.extend(lists.into_iter().map(|l| self.begin_import(l.name, l.rows, |r| crate::youtube::link(&r.id)))),
                        Err(e) => self.say(e),
                    }
                }
                return Task::batch(all);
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
                        // The others wait in the playlist.
                        Err(e) if crate::youtube::is_shut(&e) => {
                            job.failed += 1 + job.pending.len();
                            job.pending.clear();
                            job.why = format!(": {e}");
                        }
                        Err(_) => job.failed += 1,
                    }
                }
                return Task::done(Message::ImportNext);
            }
            Message::ImportScanned(tracks) => {
                // (This puts the new songs into the playlist.)
                let survey = self.update(Message::Scanned(tracks));
                if let Some(job) = self.import_job.take() {
                    let n = count(self.songs_of(&Page::Playlist(job.name.clone())).len(), "song", "songs");
                    self.say(match job.failed {
                        0 => format!("Imported “{}” ({n})", job.name),
                        f => format!("Imported “{}” ({n}; {f} couldn't be downloaded{})", job.name, job.why),
                    });
                }
                return survey;
            }
            Message::Wanted(row, deed) => {
                let Page::Playlist(name) = self.page.clone() else { return Task::none() };
                match (deed, stream::of_row(&row)) {
                    (Deed::Forget, _) => {
                        playlist_io::forget(&name, &row);
                        self.refresh();
                    }
                    (Deed::Play, Some(song)) => return self.update(Message::PlayGuest(song)),
                    (Deed::Keep, Some(song)) => return self.update(Message::Keep(song.path().to_path_buf(), false)),
                    (_, None) if !self.looking.contains(&row) => {
                        self.looking.push(row.clone());
                        return Task::perform(stream::find(row.clone()), move |found| Message::WantedFound(name.clone(), row.clone(), deed, found));
                    }
                    _ => {}
                }
            }
            Message::WantedFound(name, row, deed, found) => {
                self.looking.retain(|r| *r != row);
                let found = match found {
                    Ok(found) => found,
                    Err(e) => {
                        self.say(format!("“{}”: {e}", row.title));
                        return Task::none();
                    }
                };
                playlist_io::found(&name, &row, &found);
                // It may have another name in the library.
                if playlist_io::fill(&self.library) > 0 {
                    self.say(format!("“{}” was in your music already", row.title));
                    self.refresh();
                    return Task::none();
                }
                self.refresh();
                return self.update(Message::Wanted(found, deed));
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
                    Ok((name, rows)) if !rows.is_empty() => return self.begin_import(name, rows, |r| crate::youtube::link(&r.id)),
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
                    let q = crate::system::url_encode(&format!("{} {} album art", d.values[&Tag::Artist], d.values[&Tag::Album]));
                    crate::system::open(format!("https://www.google.com/search?q={q}&tbm=isch"));
                }
            }
            Message::TagPickCover => {
                return Task::future(ask_for_image()).and_then(|path| Task::done(Message::TagValue(Tag::Cover, path.to_string_lossy().into())));
            }
            Message::TagSave => match self.dialog.take() {
                Some(Dialog::Tags(d)) if !d.changed.is_empty() => return self.save_tags(d),
                nothing_to_save => self.dialog = nothing_to_save,
            },

            // ── YouTube ──
            Message::OpenYoutube => {
                self.menu = None;
                self.dialog = Some(Dialog::Youtube(YtSearch { query: self.query.clone(), ..YtSearch::default() }));
                return iced::widget::operation::focus(DIALOG_ID);
            }
            Message::GetTools if !self.tools.getting => {
                (self.tools.getting, self.tools.error) = (true, None);
                return Task::perform(crate::tools::fetch(), Message::ToolsHere);
            }
            Message::GetTools => {}
            Message::ToolsHere(done) => {
                self.tools = Tools { missing: crate::tools::missing(), getting: false, error: done.err() };
                if self.tools.error.is_none() {
                    self.say("Ready: songs from YouTube work now");
                    if matches!(self.dialog, Some(Dialog::Youtube(_))) {
                        return iced::widget::operation::focus(DIALOG_ID);
                    }
                    if self.page == Page::Search {
                        self.found = Found::default();
                        return self.update(Message::LookOnYoutube);
                    }
                }
            }
            m @ (Message::YtQuery(_)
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
            Message::LyricsSyncLine(line, heard) => {
                self.menu = None;
                // Delay everything so that this line starts now. Fixes lyrics
                // timed for a cut without the music video's intro.
                self.set_offset((heard.as_secs_f64() - line.as_secs_f64()) as f32);
            }
            Message::LyricsNudge(d) => self.set_offset(self.lyrics_offset + d),
            Message::LyricsReset => self.set_offset(0.0),
            Message::LyricsReload => {
                self.menu = None;
                // (The dialog's song need not be the playing one any more.)
                let song = match &self.dialog {
                    Some(Dialog::Lyrics(d)) => Some(d.song.clone()),
                    _ => self.current.clone(),
                };
                self.dialog = None;
                if let Some(s) = song {
                    lyrics::look_again(s.path());
                    self.book.forget(s.path());
                }
                return self.find_lyrics();
            }
            Message::OtherLyrics => {
                self.menu = None;
                let Some(song) = self.current.clone() else { return Task::none() };
                let query = lyrics::search_words(&Query::from(&song.track));
                self.dialog = Some(Dialog::Lyrics(OtherLyrics { song, query, asked: String::new(), found: Some(Ok(Vec::new())) }));
                let look = if self.cfg.lyrics_online { self.update(Message::LyricsSearch) } else { Task::none() };
                return Task::batch([iced::widget::operation::focus(DIALOG_ID), look]);
            }
            Message::LyricsQuery(words) => {
                if let Some(Dialog::Lyrics(d)) = &mut self.dialog {
                    d.query = words;
                }
            }
            Message::LyricsSearch => {
                let Some(Dialog::Lyrics(d)) = &mut self.dialog else { return Task::none() };
                if d.query.trim().is_empty() {
                    return Task::none();
                }
                (d.found, d.asked) = (None, d.query.clone());
                let (words, q) = (d.query.clone(), Query::from(&d.song.track));
                return Task::perform(async move { (words.clone(), lyrics::offers_for(q, words).await) }, |(words, found)| Message::LyricsFound(words, found));
            }
            Message::LyricsFound(words, found) => {
                if let Some(Dialog::Lyrics(d)) = &mut self.dialog {
                    if d.asked == words {
                        d.found = Some(found);
                    }
                }
            }
            Message::LyricsChoose(i) => {
                let Some(Dialog::Lyrics(d)) = &self.dialog else { return Task::none() };
                let Some(Ok(offers)) = &d.found else { return Task::none() };
                let Some(offer) = offers.get(i) else { return Task::none() };
                lyrics::choose(d.song.path(), offer);
                return self.took_lyrics();
            }
            Message::LyricsPaste => return iced::clipboard::read().map(Message::LyricsPasted),
            Message::LyricsPasted(text) => {
                let Some(Dialog::Lyrics(d)) = &self.dialog else { return Task::none() };
                if text.is_some_and(|t| lyrics::choose_text(d.song.path(), &t)) {
                    return self.took_lyrics();
                }
                self.say("There are no lyrics in the clipboard. Copy the whole text first.");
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
                    (self.video, self.video_retries) = (VideoState::Idle, 0); // asked for again: try again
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
                let next = self.queue.songs.get(self.queue.pos + 1).and_then(|s| s.track.yt_id.clone());
                let ahead = match next.filter(|_| self.video_on) {
                    Some(id) => Task::perform(async move { video::info(&id).await.map(|_| ()) }, |_| Message::Loaded),
                    None => Task::none(),
                };
                return Task::batch([show, ahead]);
            }
            Message::VideoFailed(e) => {
                eprintln!("video: {e}");
                // Links go stale; new ones usually work.
                if let Some(id) = self.current.as_ref().and_then(|s| s.track.yt_id.clone()) {
                    video::forget(&id);
                    self.video_retries += 1;
                    if self.video_retries < video::TRIES {
                        self.video = VideoState::Loading;
                        return look_up_video(id);
                    }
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
            Message::Backup => {
                let name = format!("Music player backup {}.json", chrono::Local::now().format("%Y-%m-%d"));
                let ask = async { rfd::AsyncFileDialog::new().set_file_name(name).add_filter("Backup", &["json"]).save_file().await.map(|h| h.path().to_path_buf()) };
                return Task::perform(ask, Message::BackupTo);
            }
            Message::BackupTo(None) | Message::RestoreFrom(None) => {}
            Message::BackupTo(Some(path)) => match crate::backup::save(&path) {
                Ok(()) => self.say(format!("Everything is saved in {}", path.display())),
                Err(e) => self.say(format!("Couldn't save it: {e}")),
            },
            Message::Restore => {
                let ask = async { rfd::AsyncFileDialog::new().add_filter("Backup", &["json"]).pick_file().await.map(|h| h.path().to_path_buf()) };
                return Task::perform(ask, Message::RestoreFrom);
            }
            Message::RestoreFrom(Some(path)) => match crate::backup::restore(&path) {
                Ok(made) => {
                    self.cfg = Config::clone(&config::get());
                    self.read_library();
                    self.reverted = None;
                    self.apply_look();
                    self.say(format!("Everything is as it was on {made}"));
                    return self.scan();
                }
                Err(e) => self.say(format!("Couldn't bring it back: {e}")),
            },
            Message::CopyLook => {
                self.say("Copied: paste it wherever you like, to share your look");
                return iced::clipboard::write(crate::looks::to_text(&self.cfg));
            }
            Message::PasteLook => return iced::clipboard::read().map(Message::PastedLook),
            Message::PastedLook(text) => match text.and_then(|t| crate::looks::from_text(&t, &self.cfg)) {
                Some(look) => return self.set(Set::Look(Box::new(look))),
                None => self.say("There is no look in the clipboard. Copy the whole text of one first."),
            },
            Message::WaitForKey(action) => {
                if let Some(Dialog::Shortcuts(e)) = &mut self.dialog {
                    *e = KeyEditor { waiting: Some(action), note: String::new() };
                }
            }
            Message::PickBackground => {
                return Task::perform(ask_for_image(), Message::PickedBackground)
            }
            Message::PickedBackground(Some(p)) => return self.set(Set::BackgroundImage(p.to_string_lossy().into())),
            Message::PickedFolder(None) | Message::PickedBackground(None) => {}
            Message::Fonts(f) => self.fonts = f,
            Message::Phone(event) => return self.on_phone(event),
            Message::PhoneLinks(links) => {
                self.phone.links = links;
                return self.update(Message::PhoneLink(0));
            }
            Message::PhoneLink(i) => {
                let Some(server) = &self.phone.server else { return Task::none() };
                self.phone.link = i;
                let link = self.phone.links.get(i).map(|l| l.clone() + &server.key());
                self.phone.address = link.unwrap_or_default();
                self.phone.qr = Some(qr_picture(&self.phone.address)).filter(|_| !self.phone.address.is_empty());
            }
            Message::Loaded | Message::Frame(_) => {}

            // ── The desktop ──
            Message::Audio(event) => match event {
                AudioEvent::Advanced(path) => {
                    let here = self.queue.after(true).filter(|i| self.queue.songs[*i].path() == path);
                    // (The queue may have changed at the last moment.)
                    let Some(i) = here else { return self.next(true) };
                    self.queue.go_to(i);
                    return self.began();
                }
                AudioEvent::TrackEnded => return self.next(true),
                AudioEvent::Failed(e) => {
                    let title = self.current.as_ref().map(|s| s.title.clone()).unwrap_or_default();
                    self.say(format!("Can't play “{title}”: {e}"));
                    // On to the next, unless none of them can be played.
                    self.failed += 1;
                    if self.failed < self.queue.songs.len() && self.queue.repeat != Repeat::One {
                        if !crate::youtube::is_shut(&e) {
                            return self.next(true);
                        }
                        if let Some(i) = self.queue.next_here() {
                            return self.start(i);
                        }
                    }
                    self.failed = 0;
                    self.stop();
                }
                AudioEvent::Silent => {
                    if self.is_playing() && matches!(self.sleep, Some(Sleep::At(_))) {
                        self.sleep = None;
                        self.pause();
                    }
                }
                AudioEvent::Error(e) => self.say(format!("There is no sound: {e}")),
            },
            Message::Mpris(cmd) => match cmd {
                MprisCommand::Play if self.state == PlaybackState::Paused => self.resume(),
                MprisCommand::Play if self.state == PlaybackState::Stopped => return self.toggle_play(),
                MprisCommand::Pause if self.is_playing() => self.pause(),
                MprisCommand::PlayPause => return self.toggle_play(),
                MprisCommand::Next => return self.next(false),
                MprisCommand::Previous => return self.previous(),
                MprisCommand::Stop => self.stop(),
                MprisCommand::SeekTo(to) => return self.update(Message::Seek(to)),
                MprisCommand::SeekBy(secs) => return self.update(Message::SeekBy(secs)),
                MprisCommand::Volume(v) => return self.update(Message::Volume(v)),
                MprisCommand::Shuffle(on) if on != self.queue.shuffle => return self.update(Message::Shuffle),
                MprisCommand::Loop(l) => {
                    self.queue.repeat = match l {
                        LoopStatus::None => Repeat::Off,
                        LoopStatus::Track => Repeat::One,
                        LoopStatus::Playlist => Repeat::All,
                    };
                    self.queue_changed();
                    self.tell(MprisUpdate::Loop(l));
                }
                MprisCommand::Raise => return self.show_window(),
                _ => {}
            },
            Message::CloseAsked(_) if !self.cfg.close_hides => return iced::exit(),
            Message::CloseAsked(id) => {
                self.put_away = true;
                return hide_window(id);
            }
            Message::Tray(command) => {
                use crate::tray::TrayCommand;
                match command {
                    TrayCommand::PlayPause => return self.toggle_play(),
                    TrayCommand::Next => return self.next(false),
                    TrayCommand::Previous => return self.previous(),
                    TrayCommand::ShowWindow => return self.show_window(),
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
        if let Some(order) = self.queue.news(self.sleep == Some(Sleep::EndOfSong)) {
            self.audio.send(order);
        }
        let tuning = Tuning::from(&self.cfg);
        if tuning != self.tuning {
            self.tuning = tuning.clone();
            self.audio.send(AudioCommand::Tune(tuning));
        }
        if let Some(server) = &self.phone.server {
            server.set_here(self.current.as_ref(), self.is_playing(), self.clock.position(), self.volume, (&self.queue.songs, self.queue.pos));
        }
        self.last_panel = self.side_panel().unwrap_or(self.last_panel);
        if self.glide.follow(self.arrangement(), self.dragging.is_some() || !self.cfg.animations, time) {
            self.card_size = card_size;
        }
        let task = match self.to_fetch() {
            Some(song) => Task::batch([task, self.fetch(song)]),
            None => task,
        };
        if was_seen && !self.sees_now_playing() {
            return Task::batch([task, self.sync_video()]);
        }
        task
    }

    /// Whether the Now Playing page is there, or still on its way out.
    fn sees_now_playing(&self) -> bool {
        self.now_open || self.glide.now.now_playing > 0.0
    }

    /// Makes the window the small one.
    fn shrink(&mut self, maximized: bool) -> Task<Message> {
        (self.menu, self.dialog) = (None, None);
        // (Its size without being maximised isn't known.)
        self.mini = Some(Mini { usual: if maximized { START } else { self.window }, maximized, leaving: false });
        let (to, on_top) = (self.mini_size, self.cfg.mini_on_top);
        window::latest().and_then(move |id| {
            let first = if maximized { window::maximize(id, false) } else { Task::none() };
            first.chain(window::toggle_decorations(id)).chain(window::set_min_size(id, Some(mini::LEAST))).chain(resize(id, to)).chain(stay_on_top(id, on_top))
        })
    }

    /// And the usual one again.
    fn grow(&mut self) -> Task<Message> {
        let Some(m) = &mut self.mini else { return Task::none() };
        m.leaving = true;
        let (to, maximized) = (m.usual, m.maximized);
        // Where windows have the size their place gives them, it stays.
        if self.window.width >= LEAST.width && self.window.height >= LEAST.height {
            self.mini = None;
        }
        window::latest().and_then(move |id| {
            let back = window::toggle_decorations(id).chain(resize(id, to)).chain(window::set_min_size(id, Some(LEAST))).chain(stay_on_top(id, false));
            if maximized { back.chain(window::maximize(id, true)) } else { back }
        })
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
        match (&mut self.dialog, &key) {
            (Some(Dialog::Shortcuts(e)), _) if e.waiting.is_some() => {
                let (Some(action), Some(name)) = (e.waiting, keys::name(&key, mods)) else {
                    if key == Key::Named(Named::Escape) {
                        e.waiting = None;
                    }
                    return Task::none();
                };
                let had = keys::assign(&mut self.cfg.shortcuts, action, name).filter(|a| keys::key_of(&self.cfg.shortcuts, a).is_empty());
                let title = |id: &str| keys::ACTIONS.iter().find(|(a, ..)| *a == id).map_or("", |(.., title)| title);
                *e = KeyEditor { waiting: None, note: had.map(|a| format!("“{}” has no key now.", title(a))).unwrap_or_default() };
                config::set(self.cfg.clone());
                return Task::none();
            }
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
        let Some(action) = keys::name(&key, mods).and_then(|k| keys::action(&self.cfg.shortcuts, &k)) else { return Task::none() };
        if self.mini.as_ref().is_some_and(|m| !m.leaving) {
            match action {
                "lyrics" => return self.update(Message::MiniLyrics),
                "play" | "next" | "previous" | "back" | "forward" | "louder" | "quieter" | "mute" | "shuffle" | "repeat" | "like" | "video" | "mini" | "translation" | "pronunciation" | "lyrics_sooner" | "lyrics_later" | "rescan" | "quit" => {}
                // The rest needs the whole window.
                _ => return Task::batch([self.grow(), Task::done(Message::Key(key, mods))]),
            }
        }
        let step = self.cfg.seek_step as i64;
        let playing = self.current.as_ref().map(|s| vec![s.path().to_path_buf()]).unwrap_or_default();
        let chosen = if self.selected.is_empty() { playing.clone() } else { self.selected.clone() };
        if matches!(action, "add_to_playlist" | "edit") && chosen.iter().any(|p| stream::is_guest(p)) {
            self.say("Add the song to your music first");
            return Task::none();
        }
        let message = match action {
            "play" => Message::PlayPause,
            "next" => Message::Next,
            "previous" => Message::Previous,
            "back" => Message::SeekBy(-step),
            "forward" => Message::SeekBy(step),
            "louder" => Message::VolumeBy(self.cfg.volume_step),
            "quieter" => Message::VolumeBy(-self.cfg.volume_step),
            "mute" => Message::Mute,
            "shuffle" => Message::Shuffle,
            "repeat" => Message::CycleRepeat,
            "like" if !playing.is_empty() => Message::Like(playing),
            "now_playing" => Message::ToggleNowPlaying,
            "video" => Message::ShowVideo(!(self.shows_video() && self.now_open)),
            "fullscreen" => Message::Fullscreen,
            "mini" if self.current.is_some() => Message::Mini,
            "lyrics" => Message::ShowPanel(Panel::Lyrics),
            "queue" => Message::ShowPanel(Panel::Queue),
            "sound" => Message::OpenMenu(Menu::Sound),
            "visualizer" => Message::Set(Set::Visualizer(!self.cfg.show_visualizer)),
            "translation" => Message::Set(Set::Extra(Want::Translation, !self.cfg.lyrics_translation)),
            "pronunciation" => Message::Set(Set::Extra(Want::Pronunciation, !self.cfg.lyrics_pronunciation)),
            "lyrics_sooner" => Message::LyricsNudge(-0.5),
            "lyrics_later" => Message::LyricsNudge(0.5),
            "search" => Message::FocusSearch,
            "add_music" => Message::OpenYoutube,
            "add_to_playlist" if !chosen.is_empty() => Message::AskAdd(chosen),
            "new_playlist" => Message::AskNew(Vec::new()),
            "edit" if !chosen.is_empty() => Message::EditTags(chosen),
            "delete" => Message::AskDelete(self.selected.clone()),
            "select_all" => Message::SelectAll,
            "up" => return self.step_selection(-1),
            "down" => return self.step_selection(1),
            "play_chosen" => match self.selected.last().cloned() {
                Some(p) if self.page.is_list() => Message::PlayFrom(self.page.clone(), Some(p)),
                _ => return Task::none(),
            },
            "page_back" => Message::Back,
            "page_forward" => Message::Forward,
            "home" => Message::Go(Page::Home),
            "songs" => Message::Go(Page::Songs),
            "sidebar" => Message::Set(Set::Sidebar(match self.cfg.sidebar.as_str() {
                "full" => "icons".into(),
                "icons" => "hidden".into(),
                _ => "full".into(),
            })),
            "rescan" => Message::Rescan,
            "shortcuts" => Message::OpenDialog(Dialog::Shortcuts(KeyEditor::default())),
            "settings" => Message::Go(Page::Settings(self.section)),
            "quit" => return iced::exit(),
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
            Set::Preset(p) => {
                // The first own theme starts as the one in use.
                if p == theme::OWN && c.own_base.is_empty() {
                    [c.own_base, c.own_panels, c.own_text, c.own_accent] = theme::colors_now();
                }
                (c.theme_mode, c.theme_preset) = ("manual".into(), p);
            }
            Set::Accent(a) => c.accent = a,
            Set::Font(f) => c.ui_font = f,
            Set::Scale(v) => c.ui_scale = v.clamp(0.7, 1.6),
            Set::Compact(on) => c.density = if on { "compact" } else { "comfortable" }.into(),
            Set::Radius(v) => c.corner_radius = v,
            Set::Glass(on) => c.use_glassmorphism = on,
            Set::Background(k) => c.background_kind = k,
            Set::Color(which, text) => {
                if let Some(color) = theme::parse_color_str(&text) {
                    self.picking = theme::to_hsv(color);
                }
                set_color(c, which, text);
            }
            Set::Hsv(which, hsv) => {
                self.picking = hsv;
                set_color(c, which, theme::to_hex(theme::from_hsv(hsv)));
            }
            Set::Dim(v) => c.background_dim = v,
            Set::BackgroundMoves(on) => c.background_moves = on,
            Set::Look(look) => {
                let columns = persist::get(|db| db.table_columns.clone());
                self.reverted = Some(Reverted { parts: crate::looks::PARTS, cfg: before.clone(), columns, widths: (self.sidebar_width, self.panel_width) });
                *c = *look;
            }
            Set::GradientAngle(v) => c.background_gradient_angle = v,
            Set::BackgroundImage(p) => c.background_image = p,
            Set::Sidebar(k) => c.sidebar = k,
            Set::PlayerTop(on) => c.player_position = if on { "top" } else { "bottom" }.into(),
            Set::PanelLeft(on) => c.panel_side = if on { "left" } else { "right" }.into(),
            Set::EdgeProgress(on) => c.progress_style = if on { "edge" } else { "center" }.into(),
            Set::Visualizer(on) => c.show_visualizer = on,
            Set::VisualizerInBar(on) => c.visualizer_in_bar = on,
            Set::SpectrumStyle(s) => c.spectrum_style = s,
            Set::SpectrumColors(s) => c.spectrum_colors = s,
            Set::CoverShape(s) => c.cover_shape = s,
            Set::Animations(on) => c.animations = on,
            Set::StartPage(p) => c.start_page = p,
            Set::ClickPlays(on) => c.click_plays = on,
            Set::CardSize(v) => c.card_size = v,
            Set::Greeting(s) => c.greeting = s,
            Set::Mixes(on) => {
                c.mixes = on;
                self.mixes = if on { crate::mixes::of(&self.library) } else { Vec::new() };
            }
            Set::Discover(on) => {
                c.discover = on;
                after = Task::done(Message::Discover(false));
            }
            Set::LyricsFont(f) => c.lyrics_font = f,
            Set::LyricsWeight(w) => c.lyrics_weight = w,
            Set::CoverSize(v) => c.cover_size = v,
            Set::CleanTitles(on) => c.clean_titles = on,
            Set::Shown(row, name, on) => {
                let list = row.field(c);
                list.retain(|s| *s != name);
                if on {
                    list.push(name);
                }
            }
            Set::MoveUp(row, name) => {
                let list = row.field(c);
                if let Some(i) = list.iter().position(|s| *s == name).filter(|i| *i > 0) {
                    list.swap(i, i - 1);
                }
            }
            Set::Notifications(on) => c.notifications = on,
            Set::LookUp(on) => c.look_up = on,
            Set::LyricsOnline(on) => c.lyrics_online = on,
            Set::LyricsSize(v) => c.lyrics_size = v,
            Set::LyricsAlign(a) => c.lyrics_align = a,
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
            Set::Crossfade(s) => c.crossfade = s,
            Set::Loudness(l) => c.loudness = l,
            Set::Equalizer(on) => c.equalizer = on,
            Set::Band(i, db) => {
                c.equalizer_bands.resize(crate::audio::dsp::BANDS, 0.0);
                c.equalizer_bands[i] = db;
            }
            Set::Bands(all) => c.equalizer_bands = all.to_vec(),
            Set::Speed(s) => c.speed = s,
            Set::Output(o) => c.output = o,
            Set::ShuffleStyle(o) => c.shuffle_style = o,
            Set::WhenOver(w) => c.when_over = w,
            Set::CarryOn(on) => c.carry_on = on,
            Set::KeepHistory(on) => c.keep_history = on,
            Set::Phone(on) => c.phone = on,
            Set::PhoneWifi(on) => c.phone_wifi = on,
            Set::MiniOnTop(on) => {
                c.mini_on_top = on;
                if self.mini.is_some() {
                    after = window::latest().and_then(move |id| stay_on_top(id, on));
                }
            }
            Set::CloseHides(on) => c.close_hides = on,
            Set::BotDir(d) => c.bot_data_dir = d,
            Set::Discord(on) => c.discord = on,
            Set::DiscordApp(id) => c.discord_app = id.chars().filter(char::is_ascii_digit).collect(),
            Set::Updates(on) => c.updates = on,
        }
        if self.cfg.translate_to != before.translate_to {
            self.book.forget_translations();
        }
        config::set(self.cfg.clone());
        self.apply_look();
        if (self.cfg.clean_titles, self.cfg.look_up) != (before.clean_titles, before.look_up) {
            after = Task::batch([after, self.rename_songs(), self.look_up_albums()]);
        }
        if (self.cfg.phone, self.cfg.phone_wifi) != (before.phone, before.phone_wifi) {
            let started = self.run_phone();
            after = Task::batch([after, started, self.find_phone_links()]);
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

    fn show_window(&mut self) -> Task<Message> {
        // Hyprland can bring it to the front itself; elsewhere the window asks.
        #[cfg(target_os = "linux")]
        crate::system::spawn_detached(crate::system::command("hyprctl").args(["dispatch", "focuswindow", "class:lavanda"]).stdout(std::process::Stdio::null()));
        let hidden = std::mem::take(&mut self.put_away) && !on_wayland();
        let shown = window::latest().and_then(move |id| {
            let there = if hidden { window::set_mode(id, window::Mode::Windowed) } else { Task::none() };
            there.chain(Task::batch([window::minimize(id, false), window::gain_focus(id)]))
        });
        #[cfg(target_os = "linux")]
        let shown = shown.chain(Task::future(ask_kwin("w.skipTaskbar = w.skipSwitcher = w.skipPager = w.minimized = false; if (workspace.windowList) workspace.activeWindow = w; else workspace.activeClient = w")).discard());
        shown
    }

    fn own_picture(&mut self, page: Page, from: Option<PathBuf>) -> Task<Message> {
        self.menu = None;
        if let Some(Err(e)) = page.pictured().map(|what| pictures::choose(what, from.as_deref())) {
            self.say(format!("Couldn't use this picture: {e}"));
        }
        self.regroup();
        Task::none()
    }

    fn rename_playlist(&mut self, old: String, name: String) {
        persist::rename_playlist(old.clone(), name.clone());
        for p in self.back.iter_mut().chain(&mut self.forward).chain([&mut self.page]) {
            if *p == Page::Playlist(old.clone()) {
                *p = Page::Playlist(name.clone());
            }
        }
        self.refresh();
    }

    fn delete_playlist(&mut self, name: String) -> Task<Message> {
        persist::delete_playlist(name.clone());
        self.back.retain(|p| *p != Page::Playlist(name.clone()));
        self.forward.retain(|p| *p != Page::Playlist(name.clone()));
        self.say(format!("Deleted the playlist “{name}”"));
        if self.page == Page::Playlist(name) {
            self.page = self.back.pop().unwrap_or(Page::Home);
            return self.arrived();
        }
        Task::none()
    }

    // ── The player on the phone ──────────────────────────────────────────────

    /// Starts its server, or ends it, as the settings say.
    fn run_phone(&mut self) -> Task<Message> {
        let p = &mut self.phone;
        (p.server, p.error, p.qr) = (None, None, None);
        if !self.cfg.phone {
            return Task::none();
        }
        match phone::Server::start(self.cfg.phone_port, self.cfg.phone_wifi, phone::Look::now(), p.events.clone()) {
            Ok(server) => {
                if self.scanned {
                    server.set_library(&self.library, &[]);
                    server.set_index(self.index.clone());
                }
                p.server = Some(server);
                if self.scanned {
                    return self.make_index();
                }
            }
            Err(e) => p.error = Some(e),
        }
        Task::none()
    }

    fn find_phone_links(&mut self) -> Task<Message> {
        let Some(server) = &self.phone.server else { return Task::none() };
        self.phone.code = server.new_pairing_code();
        Task::perform(phone::addresses(server.port, self.cfg.phone_wifi), Message::PhoneLinks)
    }

    fn on_phone(&mut self, event: phone::Event) -> Task<Message> {
        use phone::{Change, Event};
        match event {
            Event::Toggle => return self.update(Message::PlayPause),
            Event::Play if !self.is_playing() => return self.update(Message::PlayPause),
            Event::Pause if self.is_playing() => return self.update(Message::PlayPause),
            Event::Next => return self.update(Message::Next),
            Event::Previous => return self.update(Message::Previous),
            Event::Seek(at) => return self.update(Message::Seek(Duration::from_secs_f64(at.max(0.0)))),
            Event::Volume(v) => {
                self.set_volume(v);
                self.save_state();
            }
            Event::Jump(i) if i < self.queue.songs.len() => return self.start(i),
            Event::Sleep(minutes) => {
                let sleep = match minutes {
                    0 => None,
                    m if m < 0 => Some(Sleep::EndOfSong),
                    m => Some(Sleep::At(Instant::now() + Duration::from_secs(m as u64 * 60))),
                };
                return self.set_sleep(sleep);
            }
            Event::Songs { songs, at, from, play } => {
                let first = songs.get(at).map(|s| s.path().to_path_buf());
                let task = self.play_list(songs, first.as_deref(), false);
                if !from.is_zero() {
                    self.audio.send(AudioCommand::Seek(from));
                }
                if !play {
                    self.audio.send(AudioCommand::Pause);
                }
                return task;
            }
            Event::Enqueue { songs, next } => return self.enqueue(songs, next),
            Event::Unwanted(song, on) => return self.set_unwanted(&[song.path().to_path_buf()], Some(&song.artist).filter(|_| !on).map(String::as_str), on),
            Event::Like(path, on) if self.is_liked(&path) != on => return self.update(Message::Like(vec![path])),
            Event::Playlist(name, change) => {
                let there = persist::playlist_names();
                match change {
                    Change::New(songs) if !there.contains(&name) => persist::write(|db| _ = db.playlists.insert(name, songs)),
                    Change::Add(songs) if there.contains(&name) => songs.into_iter().for_each(|s| persist::add_to_playlist(name.clone(), s)),
                    Change::Remove(song) => return self.update(Message::RemoveFrom(name, vec![song])),
                    Change::Rename(new) if there.contains(&name) && !there.contains(&new) => self.rename_playlist(name, new),
                    Change::Delete if there.contains(&name) => return self.delete_playlist(name),
                    _ => {}
                }
                self.refresh();
            }
            Event::Played(song, at, secs) => {
                let path = song.path().to_path_buf();
                self.plays.insert(path.clone(), persist::increment_play_count(path.clone()));
                persist::add_to_recently_played(path);
                crate::history::add(&song, at, secs);
                self.refresh();
            }
            Event::Added => return self.update(Message::Rescan),
            _ => {}
        }
        Task::none()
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
        self.queue.forget(is_gone);
        self.queue_changed();
        self.regroup();
        self.refresh();
        let page = self.leave_empty_groups();
        self.say(match (gone.len(), failed.first()) {
            (n, None) => format!("{} (kept for 3 days)", count(n, "song deleted", "songs deleted")),
            (0, Some(e)) => format!("Couldn't delete: {e}"),
            (n, Some(e)) => format!("{}; {} failed: {e}", count(n, "song deleted", "songs deleted"), failed.len()),
        });
        if playing {
            if self.queue.current().is_some() && self.is_playing() {
                return Task::batch([page, self.start(self.queue.pos)]);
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
                    Ok(_) => {
                        d.saved.extend(i);
                        let title = i.and_then(|i| d.results.get(i)).map(|r| r.title.chars().take(48).collect::<String>());
                        d.status = Some(format!("Added {}", title.map_or("the song".into(), |t| format!("“{t}”"))));
                    }
                    Err(e) => d.error = Some(e),
                }
            }
            return if failed.is_some() { Task::none() } else { self.scan() };
        }
        let radius_free = |bytes: &[u8]| wide_image(bytes, 192, 108);
        let Some(Dialog::Youtube(d)) = &mut self.dialog else { return Task::none() };
        match message {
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
                (d.searching, d.list_title, d.preview, d.status) = (false, None, None, None);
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
                let rows = d.results.iter().map(|r| playlist_io::Row { id: r.id.clone(), title: r.title.clone(), artist: r.uploader.clone(), ..Default::default() }).collect();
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
            channel("audio", &self.audio_events, |e| Some(Message::Audio(e))),
            channel("mpris", &self.mpris_cmds, |c| Some(Message::Mpris(c))),
            channel("tray", &self.tray_cmds, |c| Some(Message::Tray(c))),
            channel("calls", &self.calls, |_| Some(Message::Tray(crate::tray::TrayCommand::ShowWindow))),
            window::close_requests().map(Message::CloseAsked),
            channel("phone", &self.phone_events, |e| Some(Message::Phone(e))),
            window::resize_events().map(|(_, size)| Message::Resized(size)),
            iced::time::every(Duration::from_secs(3600)).map(|_| Message::EveryHour),
            listen_with(|event, status, _| match (event, status) {
                (Event::Mouse(Mouse::CursorMoved { position }), _) => {
                    *POINTER.lock().unwrap() = position;
                    None
                }
                (Event::Keyboard(Key::ModifiersChanged(m)), _) => Some(Message::Modifiers(m)),
                (Event::Keyboard(Key::KeyPressed { modified_key, physical_key, modifiers, .. }), Status::Ignored) => Some(Message::Key(keys::typed(modified_key, physical_key), modifiers)),
                // Text boxes keep Esc for themselves (they only lose the focus).
                (Event::Keyboard(Key::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. }), Status::Captured) => Some(Message::Escape),
                (Event::Mouse(Mouse::ButtonPressed(iced::mouse::Button::Back)), _) => Some(Message::Back),
                (Event::Mouse(Mouse::ButtonPressed(iced::mouse::Button::Forward)), _) => Some(Message::Forward),
                (Event::Window(window::Event::Focused), _) => Some(Message::LookAgain),
                _ => None,
            }),
        ];
        if self.cfg.theme_mode == "auto" {
            subs.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::CheckTheme));
        }
        if self.status.is_some() {
            subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::ClearStatus));
        }
        if self.is_playing() {
            subs.push(iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick));
        }
        if self.tools.getting {
            // (Shows how much has arrived.)
            subs.push(iced::time::every(Duration::from_millis(300)).map(|_| Message::ClearStatus));
        }
        if self.glide.is_moving() {
            subs.push(window::frames().map(Message::Frame));
        }
        if self.lifted.is_some() {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Edge));
        }
        if self.dragging.is_some() || self.lifted.is_some() {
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
const LEAST: Size = Size::new(700.0, 480.0);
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

/// Gives a size to a window that has just lost or got its title bar, or was
/// maximised. On Wayland it is given one then, and again once it is smaller,
/// so it is asked for twice.
fn resize(id: window::Id, to: Size) -> Task<Message> {
    let wait = || Task::future(tokio::time::sleep(Duration::from_millis(150))).discard();
    wait().chain(window::resize(id, to)).chain(wait()).chain(window::resize(id, to))
}

/// Puts the window away while the music goes on.
fn hide_window(id: window::Id) -> Task<Message> {
    if !on_wayland() {
        return window::set_mode(id, window::Mode::Hidden);
    }
    // There it can only be made small.
    let hidden = window::minimize(id, true);
    #[cfg(target_os = "linux")]
    let hidden = hidden.chain(Task::future(ask_kwin("w.skipTaskbar = w.skipSwitcher = w.skipPager = true")).discard());
    hidden
}

fn on_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

/// Whether the window is kept above the others.
fn stay_on_top(id: window::Id, on: bool) -> Task<Message> {
    let level = window::set_level(id, if on { window::Level::AlwaysOnTop } else { window::Level::Normal });
    #[cfg(target_os = "linux")]
    let level = level.chain(Task::future(ask_kwin(if on { "w.keepAbove = true" } else { "w.keepAbove = false" })).discard());
    level
}

/// On Wayland a program has no say in such things, but KDE's window manager
/// can be asked: to `do_this` with the window `w`. (Others don't answer, and
/// nothing happens.)
#[cfg(target_os = "linux")]
async fn ask_kwin(do_this: &'static str) -> zbus::Result<()> {
    const NAME: &str = "lavanda-mini";
    let file = crate::system::cache_dir().join("mini.js");
    std::fs::write(&file, format!("for (const w of workspace.windowList ? workspace.windowList() : workspace.clientList()) if (w.pid === {}) {{ {do_this}; }}\n", std::process::id()))?;
    let bus = zbus::Connection::session().await?;
    let scripts = zbus::Proxy::new(&bus, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").await?;
    let _: bool = scripts.call("unloadScript", &(NAME,)).await?;
    let number: i32 = scripts.call("loadScript", &(file.to_string_lossy(), NAME)).await?;
    let script = zbus::Proxy::new(&bus, "org.kde.KWin", format!("/Scripting/Script{number}"), "org.kde.kwin.Script").await?;
    script.call::<_, _, ()>("run", &()).await?;
    let _: bool = scripts.call("unloadScript", &(NAME,)).await?;
    Ok(())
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

/// The families of the installed fonts.
async fn installed_fonts() -> Vec<String> {
    let mut fonts = iced::advanced::graphics::text::font_system().write().expect("fonts");
    let mut names: Vec<String> = fonts.raw().db().faces().filter_map(|f| f.families.first()).map(|(n, _)| n.clone()).filter(|n| !n.is_empty() && !n.starts_with('.')).collect();
    drop(fonts);
    names.push("Inter".into());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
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
    let (backdrop, tone) = make_backdrop(&img);
    let file = crate::system::cache_dir().join("cover.jpg");
    let url = std::fs::create_dir_all(crate::system::cache_dir()).and_then(|_| std::fs::write(&file, &bytes)).is_ok().then(|| format!("file://{}", file.display()));
    Some(Cover {
        art: Handle::from_rgba(SIZE, SIZE, art.into_raw()),
        backdrop,
        tone,
        url,
    })
}

/// Tiny and blurred: stretched over the window it becomes a soft wash of the
/// cover's colours, far cheaper than blurring at full size.
fn make_backdrop(img: &image::DynamicImage) -> (Handle, CoverTone) {
    let small = image::imageops::blur(&img.thumbnail(64, 64), 3.0);
    let tone = CoverTone::measure(&small);
    (Handle::from_rgba(small.width(), small.height(), small.into_raw()), tone)
}

/// A small cover for lists or a larger one for cards, kept on disk: reading
/// it back is a hundred times faster than taking it out of the song again.
fn make_thumb(path: &Path, large: bool) -> Option<Handle> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let size = if large { 360 } else { 96 };
    let mut h = DefaultHasher::new();
    (path, std::fs::metadata(path).ok()?.modified().ok()).hash(&mut h);
    let file = crate::system::cache_dir().join(format!("thumbs/{:016x}-{size}.jpg", h.finish()));
    if let Some(px) = std::fs::read(&file).ok().and_then(|b| image::load_from_memory(&b).ok()) {
        let px = px.to_rgba8();
        return Some(Handle::from_rgba(px.width(), px.height(), px.into_raw()));
    }
    let px = if path.starts_with(pictures::dir()) || path.starts_with(pictures::own_dir()) {
        // Square already, and what is plain at a logo's edges belongs there.
        image::load_from_memory(&std::fs::read(path).ok()?).ok()?.resize_to_fill(size, size, image::imageops::FilterType::Triangle).to_rgba8()
    } else if stream::is_guest(path) {
        crate::cover::square_cover(&image::load_from_memory(&std::fs::read(path).ok()?).ok()?, size)
    } else {
        crate::cover::square_cover(&image::load_from_memory(&load_cover(path)?).ok()?, size)
    };
    let _ = std::fs::create_dir_all(file.parent()?);
    let _ = image::DynamicImage::ImageRgba8(px.clone()).to_rgb8().save(&file);
    Some(Handle::from_rgba(size, size, px.into_raw()))
}

/// Draws a card to share, in the background.
async fn picture_of(card: impl FnOnce() -> iced::Element<'static, Message> + Send + 'static) -> Option<(Handle, Arc<Vec<u8>>)> {
    let draw = move || {
        let (pixels, w, h) = share::draw(card())?;
        let mut file = std::io::Cursor::new(Vec::new());
        let picture = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, pixels.clone())?).to_rgb8();
        picture.write_to(&mut file, image::ImageFormat::Png).ok()?;
        Some((Handle::from_rgba(w, h, pixels), Arc::new(file.into_inner())))
    };
    tokio::task::spawn_blocking(draw).await.ok().flatten()
}

async fn ask_for_image() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"]).pick_file().await.map(|h| h.path().to_path_buf())
}

/// A link for the phone's camera.
fn qr_picture(link: &str) -> Handle {
    const DOT: u32 = 8;
    let dots = phone::qr(link);
    // (Cameras need the white around it.)
    let side = (dots.len() as u32 + 8) * DOT;
    let px = image::RgbaImage::from_fn(side, side, |x, y| {
        let at = |v: u32| (v / DOT).checked_sub(4).map(|v| v as usize);
        let dark = at(x).zip(at(y)).and_then(|(x, y)| dots.get(y)?.get(x).copied()).unwrap_or(false);
        image::Rgba(if dark { [0, 0, 0, 255] } else { [255; 4] })
    });
    Handle::from_rgba(side, side, px.into_raw())
}

/// A YouTube thumbnail, cut to 16:9.
fn wide_image(bytes: &[u8], w: u32, h: u32) -> Option<Handle> {
    let px = image::load_from_memory(bytes).ok()?.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8();
    Some(Handle::from_rgba(w, h, px.into_raw()))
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
            min_size: Some(LEAST),
            exit_on_close_request: false,
            // Shown on X11; Wayland compositors take the icon from the
            // .desktop file matching the application id.
            icon: window::icon::from_file_data(TUX_PNG, None).ok(),
            #[cfg(target_os = "linux")]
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

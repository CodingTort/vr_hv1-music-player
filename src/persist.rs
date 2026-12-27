use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

static DB: std::sync::OnceLock<Mutex<Db>> = std::sync::OnceLock::new();

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableColumn {
    TrackNumber,
    Title,
    Artist,
    Album,
    Genre,
    Year,
    DiscNumber,
    Duration,
    Plays,
    DatePlayed,
}

impl TableColumn {
    pub fn all() -> &'static [TableColumn] {
        &[
            TableColumn::TrackNumber,
            TableColumn::Title,
            TableColumn::Artist,
            TableColumn::Album,
            TableColumn::Genre,
            TableColumn::Year,
            TableColumn::DiscNumber,
            TableColumn::Duration,
            TableColumn::Plays,
            TableColumn::DatePlayed,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            TableColumn::TrackNumber => "#",
            TableColumn::Title => "Title",
            TableColumn::Artist => "Artist",
            TableColumn::Album => "Album",
            TableColumn::Genre => "Genre",
            TableColumn::Year => "Year",
            TableColumn::DiscNumber => "Disc",
            TableColumn::Duration => "Duration",
            TableColumn::Plays => "Plays",
            TableColumn::DatePlayed => "Last played",
        }
    }
}

pub fn default_columns() -> Vec<TableColumn> {
    vec![
        TableColumn::TrackNumber,
        TableColumn::Title,
        TableColumn::Artist,
        TableColumn::Album,
        TableColumn::Duration,
        TableColumn::Plays,
    ]
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Db {
    #[serde(default)]
    pub favorites: HashSet<PathBuf>,
    #[serde(default)]
    pub play_counts: HashMap<PathBuf, u32>,
    #[serde(default)]
    pub playlists: HashMap<String, Vec<PathBuf>>,
    /// Their names in the order the listener put them; new ones come last.
    #[serde(default)]
    pub playlist_order: Vec<String>,
    /// Songs of playlists from elsewhere that the library doesn't have yet.
    #[serde(default)]
    pub wanted: HashMap<String, Vec<crate::playlist_io::Row>>,
    #[serde(default)]
    pub recently_played: Vec<(PathBuf, String)>,
    #[serde(default)]
    pub hidden_artists_albums: Vec<(String, bool)>,
    /// Songs, and artists (in lowercase), that are never played by themselves.
    #[serde(default)]
    pub unwanted: HashSet<PathBuf>,
    #[serde(default)]
    pub unwanted_artists: HashSet<String>,
    /// Songs keep these names in their files, but aren't shown with them.
    #[serde(default)]
    pub deleted_albums: Vec<String>,
    #[serde(default)]
    pub deleted_genres: Vec<String>,
    /// Songs whose album or genre the listener typed in.
    #[serde(default)]
    pub own_albums: HashSet<PathBuf>,
    #[serde(default)]
    pub own_genres: HashSet<PathBuf>,
    /// Artists the listener wants shown with a song's cover rather than their
    /// own picture (in lowercase).
    #[serde(default)]
    pub covers_for_artists: HashSet<String>,
    /// The pictures chosen for playlists, artists and albums: their files,
    /// see `pictures::own`.
    #[serde(default)]
    pub own_pictures: HashMap<String, String>,
    #[serde(default = "default_columns")]
    pub table_columns: Vec<TableColumn>,
    /// The order chosen for each page (true: ascending).
    #[serde(default)]
    pub sorts: HashMap<String, (TableColumn, bool)>,
    #[serde(default)]
    pub group_by_album: bool,
    /// The newest version the listener was told of and doesn't want.
    #[serde(default)]
    pub seen_version: String,
    /// Seconds to delay each song's synced lyrics by (negative = sooner).
    #[serde(default)]
    pub lyrics_offsets: HashMap<PathBuf, f32>,
    /// Lyrics the listener chose or pasted.
    #[serde(default)]
    pub chosen_lyrics: HashMap<PathBuf, crate::lyrics::Record>,
}

impl Default for Db {
    fn default() -> Self {
        Db {
            favorites: HashSet::new(),
            play_counts: HashMap::new(),
            playlists: HashMap::new(),
            playlist_order: Vec::new(),
            wanted: HashMap::new(),
            recently_played: Vec::new(),
            hidden_artists_albums: Vec::new(),
            unwanted: HashSet::new(),
            unwanted_artists: HashSet::new(),
            deleted_albums: Vec::new(),
            deleted_genres: Vec::new(),
            own_albums: HashSet::new(),
            own_genres: HashSet::new(),
            covers_for_artists: HashSet::new(),
            own_pictures: HashMap::new(),
            table_columns: default_columns(),
            sorts: HashMap::new(),
            group_by_album: false,
            seen_version: String::new(),
            lyrics_offsets: HashMap::new(),
            chosen_lyrics: HashMap::new(),
        }
    }
}

fn db_path() -> PathBuf {
    crate::system::config_dir().join("db.json")
}

impl Db {
    fn load() -> Self {
        *SEEN.lock().unwrap() = written();
        let mut db: Db = read_file(&db_path(), |text| serde_json::from_str(text).ok()).unwrap_or_default();
        // Repara dbs antigos que persistiram a lista de colunas vazia.
        if db.table_columns.is_empty() {
            db.table_columns = default_columns();
        }
        db
    }
}

/// Reads a settings or library file; `None` if there is none. An entry with a
/// mistake, or one from a newer version, doesn't cost the others, and what
/// can't be read is kept under another name: the next save replaces the file.
pub fn read_file<T: serde::de::DeserializeOwned>(path: &std::path::Path, parse: fn(&str) -> Option<serde_json::Value>) -> Option<T> {
    use serde_json::{Map, Value};
    if !path.exists() {
        return None;
    }
    let whole = std::fs::read_to_string(path).ok().and_then(|text| parse(&text)).unwrap_or_default();
    if let Ok(read) = T::deserialize(&whole) {
        return Some(read);
    }
    let time = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let kept = (1..).map(|n| path.with_extension(format!("unreadable-{time}-{n}"))).find(|p| !p.exists()).unwrap_or_default();
    let _ = std::fs::copy(path, &kept);
    eprintln!("lavanda: {} has a mistake; a copy of it is {}", path.display(), kept.display());
    let Value::Object(entries) = whole else { return None };
    let mut good = Map::new();
    for (key, value) in entries {
        good.insert(key.clone(), value);
        if T::deserialize(&Value::Object(good.clone())).is_err() {
            good.remove(&key);
        }
    }
    T::deserialize(&Value::Object(good)).ok()
}

/// Writes a file in full or not at all: a crash or power cut in the middle
/// leaves the old version, never half of the new one.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_data()?;
    std::fs::rename(&tmp, path)
}

/// Set while the library data has changes not on disk yet.
static UNSAVED: AtomicBool = AtomicBool::new(false);
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Another number whenever something was changed.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// When the library data on the disk was written, as far as this program knows.
static SEEN: Mutex<Option<SystemTime>> = Mutex::new(None);
/// Something was taken over from the other program.
static NEWS: AtomicBool = AtomicBool::new(false);

fn written() -> Option<SystemTime> {
    std::fs::metadata(db_path()).and_then(|m| m.modified()).ok()
}

/// Takes over what the other program has saved: the window and the terminal
/// client may both be open, and each of them saves the whole file.
fn catch_up(db: &mut Db) {
    let now = written();
    let mut seen = SEEN.lock().unwrap();
    if now == *seen || UNSAVED.load(Ordering::SeqCst) {
        return;
    }
    if let Some(theirs) = std::fs::read_to_string(db_path()).ok().and_then(|text| serde_json::from_str(&text).ok()) {
        (*db, *seen) = (theirs, now);
        CHANGES.fetch_add(1, Ordering::Relaxed);
        NEWS.store(true, Ordering::SeqCst);
    }
}

/// Whether the other program has changed something since the last time.
pub fn look_again() -> bool {
    catch_up(&mut db().lock().unwrap());
    NEWS.swap(false, Ordering::SeqCst)
}

/// Settings and window state waiting to be written.
static WAITING: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Saves what is unsaved. Called when quitting; otherwise a background
/// thread does it shortly after a change, so the window never waits for the
/// disk, not even while a slider is dragged.
pub fn flush() {
    // (Quitting waits for a save that is under way.)
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap();
    let save = |path: &Path, text: &str| {
        if let Err(e) = write_atomic(path, text) {
            eprintln!("lavanda: could not save {}: {e}", path.display());
        }
    };
    for (path, text) in std::mem::take(&mut *WAITING.lock().unwrap()) {
        let text = if path == crate::config::config_path() { crate::config::merged(text) } else { text };
        save(&path, &text);
    }
    if UNSAVED.load(Ordering::SeqCst) {
        let (text, at) = get(|db| (serde_json::to_string_pretty(db), changes()));
        if let Ok(text) = text {
            save(&db_path(), &text);
        }
        get(|_| {
            *SEEN.lock().unwrap() = written();
            // (What was changed meanwhile is saved by the next call.)
            if changes() == at {
                UNSAVED.store(false, Ordering::SeqCst);
            }
        });
    }
}

/// Writes a file soon; only the newest text if this is called repeatedly.
pub fn write_later(path: PathBuf, text: String) {
    let mut waiting = WAITING.lock().unwrap();
    waiting.retain(|(p, _)| *p != path);
    waiting.push((path, text));
    drop(waiting);
    save_soon();
}

fn save_soon() {
    static WAKE: std::sync::OnceLock<std::sync::mpsc::Sender<()>> = std::sync::OnceLock::new();
    let wake = WAKE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                // Several changes in a row are one write.
                std::thread::sleep(std::time::Duration::from_millis(250));
                while rx.try_recv().is_ok() {}
                flush();
            }
        });
        tx
    });
    let _ = wake.send(());
}

fn db() -> &'static Mutex<Db> {
    DB.get_or_init(|| Mutex::new(Db::load()))
}

pub fn init() {
    let _ = db();
}

pub fn get<F, R>(f: F) -> R
where
    F: FnOnce(&Db) -> R,
{
    f(&db().lock().unwrap())
}

pub fn write<F, R>(f: F) -> R
where
    F: FnOnce(&mut Db) -> R,
{
    let mut db = db().lock().unwrap();
    catch_up(&mut db);
    let res = f(&mut db);
    CHANGES.fetch_add(1, Ordering::Relaxed);
    UNSAVED.store(true, Ordering::SeqCst);
    drop(db);
    save_soon();
    res
}

#[allow(dead_code)] // only the terminal client uses it
pub fn toggle_favorite(path: PathBuf) -> bool {
    write(|db| {
        if db.favorites.contains(&path) {
            db.favorites.remove(&path);
            false
        } else {
            db.favorites.insert(path);
            true
        }
    })
}

pub fn lyrics_offset(path: &PathBuf) -> f32 {
    get(|db| db.lyrics_offsets.get(path).copied().unwrap_or(0.0))
}

pub fn set_lyrics_offset(path: PathBuf, secs: f32) {
    write(|db| {
        if secs == 0.0 {
            db.lyrics_offsets.remove(&path);
        } else {
            db.lyrics_offsets.insert(path, secs);
        }
    });
}

pub fn increment_play_count(path: PathBuf) -> u32 {
    write(|db| {
        let count = db.play_counts.entry(path).or_insert(0);
        *count += 1;
        *count
    })
}

pub fn add_to_recently_played(path: PathBuf) {
    write(|db| {
        db.recently_played.retain(|(p, _)| p != &path);
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        db.recently_played.insert(0, (path, now));
        if db.recently_played.len() > 100 {
            db.recently_played.truncate(100);
        }
    });
}

#[allow(dead_code)] // only the terminal client uses it
pub fn create_playlist(name: String) {
    write(|db| {
        db.playlists.entry(name).or_default();
    });
}

pub fn delete_playlist(name: String) {
    let _ = crate::pictures::choose(crate::pictures::of_playlist(&name), None);
    write(|db| {
        db.playlists.remove(&name);
        db.wanted.remove(&name);
        db.playlist_order.retain(|n| *n != name);
    });
}

pub fn rename_playlist(old: String, new: String) {
    write(|db| {
        db.playlist_order.iter_mut().filter(|n| **n == old).for_each(|n| n.clone_from(&new));
        if let Some(wanted) = db.wanted.remove(&old) {
            db.wanted.insert(new.clone(), wanted);
        }
        if let Some(picture) = db.own_pictures.remove(&crate::pictures::of_playlist(&old)) {
            db.own_pictures.insert(crate::pictures::of_playlist(&new), picture);
        }
        if let Some(list) = db.playlists.remove(&old) {
            db.playlists.insert(new, list);
        }
    });
}

/// The playlists' names, in the listener's order, then alphabetically.
pub fn playlist_names() -> Vec<String> {
    get(|db| {
        let mut names: Vec<String> = db.playlists.keys().cloned().collect();
        names.sort_by_key(|p| (db.playlist_order.iter().position(|o| o == p).unwrap_or(usize::MAX), p.to_lowercase()));
        names
    })
}

/// Puts a playlist where another one is.
pub fn move_playlist(name: &str, to: &str) {
    let mut names = playlist_names();
    let at = |n: &str| names.iter().position(|p| p == n);
    if let (Some(from), Some(to)) = (at(name), at(to)) {
        let name = names.remove(from);
        names.insert(to, name);
        write(|db| db.playlist_order = names);
    }
}

/// Puts songs of a playlist above another one of it, or below.
pub fn move_in_playlist(playlist: &str, songs: &[PathBuf], to: &Path, below: bool) {
    write(|db| {
        if let Some(list) = db.playlists.get_mut(playlist) {
            move_songs(list, songs, to, below);
        }
    });
}

fn move_songs(list: &mut Vec<PathBuf>, songs: &[PathBuf], to: &Path, below: bool) {
    if songs.iter().any(|s| s == to) {
        return;
    }
    let (moved, mut rest): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(list).into_iter().partition(|p| songs.contains(p));
    let at = rest.iter().position(|p| p == to).map_or(rest.len(), |i| i + usize::from(below));
    rest.splice(at..at, moved);
    *list = rest;
}

pub fn add_to_playlist(name: String, path: PathBuf) {
    write(|db| {
        let list = db.playlists.entry(name).or_default();
        if !list.contains(&path) {
            list.push(path);
        }
    });
}

/// Drops every memory of these paths: favourites, play counts, playlists,
/// recently played and lyric offsets (used when songs are deleted).
pub fn forget(paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let set: HashSet<&PathBuf> = paths.iter().collect();
    write(|db| {
        db.favorites.retain(|p| !set.contains(p));
        db.play_counts.retain(|p, _| !set.contains(p));
        for list in db.playlists.values_mut() {
            list.retain(|p| !set.contains(p));
        }
        db.recently_played.retain(|(p, _)| !set.contains(p));
        db.lyrics_offsets.retain(|p, _| !set.contains(p));
        db.chosen_lyrics.retain(|p, _| !set.contains(p));
        db.unwanted.retain(|p| !set.contains(p));
        db.own_albums.retain(|p| !set.contains(p));
        db.own_genres.retain(|p| !set.contains(p));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn songs_go_above_or_below_another() {
        let list = |s: &str| s.chars().map(|c| std::path::PathBuf::from(c.to_string())).collect::<Vec<_>>();
        let moved = |songs: &str, to: &str, below| {
            let mut all = list("abcde");
            super::move_songs(&mut all, &list(songs), std::path::Path::new(to), below);
            all.iter().map(|p| p.display().to_string()).collect::<String>()
        };
        assert_eq!(moved("a", "c", true), "bcade");
        assert_eq!(moved("e", "b", false), "aebcd");
        assert_eq!(moved("ad", "e", true), "bcead");
        assert_eq!(moved("bd", "a", false), "bdace");
        // Onto one of themselves: nothing happens.
        assert_eq!(moved("bd", "d", true), "abcde");
    }

    #[test]
    fn a_mistake_in_a_file_costs_one_entry_only() {
        let dir = std::env::temp_dir().join(format!("player-mistake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = || std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("unreadable")).count();
        // A column this version doesn't know.
        let db = dir.join("db.json");
        std::fs::write(&db, r#"{"favorites":["/a.mp3"],"table_columns":["Title","Mood"],"play_counts":{"/a.mp3":3}}"#).unwrap();
        let read: super::Db = super::read_file(&db, |t| serde_json::from_str(t).ok()).unwrap();
        assert!(read.favorites.contains(std::path::Path::new("/a.mp3")) && read.play_counts.len() == 1);
        assert_eq!(read.table_columns, super::default_columns());
        assert_eq!(kept(), 1);
        // A number where a word belongs, and a file that is no TOML at all.
        let cfg = dir.join("config.toml");
        std::fs::write(&cfg, "accent = 3\ncorner_radius = 22\n").unwrap();
        let read: crate::config::Config = super::read_file(&cfg, |t| toml::from_str(t).ok()).unwrap();
        assert_eq!((read.accent.as_str(), read.corner_radius), ("theme", 22.0));
        std::fs::write(&cfg, "corner_radius = = 22").unwrap();
        assert!(super::read_file::<crate::config::Config>(&cfg, |t| toml::from_str(t).ok()).is_none());
        assert!(!dir.join("none").exists() && super::read_file::<super::Db>(&dir.join("none"), |_| None).is_none());
        assert_eq!(kept(), 3, "each is still there to look at");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_are_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("player-persist-{}", std::process::id()));
        let path = dir.join("a.toml");
        super::write_atomic(&path, "old").unwrap();
        super::write_later(path.clone(), "newer".into());
        super::write_later(path.clone(), "newest".into());
        super::flush();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newest");
        assert!(!path.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

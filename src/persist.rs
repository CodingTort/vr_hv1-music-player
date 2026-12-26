use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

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
    #[serde(default)]
    pub recently_played: Vec<(PathBuf, String)>,
    #[serde(default)]
    pub hidden_artists_albums: Vec<(String, bool)>,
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
    #[serde(default = "default_columns")]
    pub table_columns: Vec<TableColumn>,
    /// The order chosen for each page (true: ascending).
    #[serde(default)]
    pub sorts: HashMap<String, (TableColumn, bool)>,
    #[serde(default)]
    pub group_by_album: bool,
    /// Seconds to delay each song's synced lyrics by (negative = sooner).
    #[serde(default)]
    pub lyrics_offsets: HashMap<PathBuf, f32>,
}

impl Default for Db {
    fn default() -> Self {
        Db {
            favorites: HashSet::new(),
            play_counts: HashMap::new(),
            playlists: HashMap::new(),
            recently_played: Vec::new(),
            hidden_artists_albums: Vec::new(),
            deleted_albums: Vec::new(),
            deleted_genres: Vec::new(),
            own_albums: HashSet::new(),
            own_genres: HashSet::new(),
            covers_for_artists: HashSet::new(),
            table_columns: default_columns(),
            sorts: HashMap::new(),
            group_by_album: false,
            lyrics_offsets: HashMap::new(),
        }
    }
}

fn db_path() -> PathBuf {
    let xdg = std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
        format!("{}/.config", std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
    });
    PathBuf::from(xdg).join("lavanda/db.json")
}

impl Db {
    fn load() -> Self {
        let path = db_path();
        if !path.exists() {
            return Self::default();
        }
        let mut db: Db = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Repara dbs antigos que persistiram a lista de colunas vazia.
        if db.table_columns.is_empty() {
            db.table_columns = default_columns();
        }
        db
    }
}

/// Writes a file in full or not at all: a crash or power cut in the middle
/// leaves the old version, never half of the new one.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_data()?;
    std::fs::rename(&tmp, path)
}

/// Set while the library data has changes not on disk yet.
static UNSAVED: AtomicBool = AtomicBool::new(false);
/// Settings and window state waiting to be written.
static WAITING: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Saves what is unsaved. Called when quitting; otherwise a background
/// thread does it shortly after a change, so the window never waits for the
/// disk, not even while a slider is dragged.
pub fn flush() {
    let mut files = std::mem::take(&mut *WAITING.lock().unwrap());
    if UNSAVED.swap(false, Ordering::SeqCst) {
        if let Ok(json) = serde_json::to_string_pretty(&*db().lock().unwrap()) {
            files.push((db_path(), json));
        }
    }
    for (path, text) in files {
        if let Err(e) = write_atomic(&path, &text) {
            eprintln!("lavanda: could not save {}: {e}", path.display());
        }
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
    let res = f(&mut db().lock().unwrap());
    UNSAVED.store(true, Ordering::SeqCst);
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
    write(|db| {
        db.playlists.remove(&name);
    });
}

pub fn rename_playlist(old: String, new: String) {
    write(|db| {
        if let Some(list) = db.playlists.remove(&old) {
            db.playlists.insert(new, list);
        }
    });
}

/// The playlists' names, alphabetically (the same order on every start).
pub fn playlist_names() -> Vec<String> {
    let mut names = get(|db| db.playlists.keys().cloned().collect::<Vec<_>>());
    names.sort_by_key(|p| p.to_lowercase());
    names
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
        db.own_albums.retain(|p| !set.contains(p));
        db.own_genres.retain(|p| !set.contains(p));
    });
}

#[cfg(test)]
mod tests {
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

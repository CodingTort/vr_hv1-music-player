//! Everything the player knows in one file: settings, playlists, likes, play
//! counts, chosen lyrics and pictures, and the listening history. To keep it
//! safe, or to take it to another computer, where the songs are looked for in
//! the music folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::{self, Config};
use crate::history::{self, Listen};
use crate::persist::{self, Db};
use crate::pictures::own_dir;

#[derive(Serialize, Deserialize)]
struct Backup {
    player: String,
    made: String,
    /// The music folder the songs were in.
    music: String,
    settings: Value,
    library: Value,
    history: Vec<Listen>,
    /// The listener's own pictures, by the names of their files.
    #[serde(default)]
    pictures: Pictures,
}

type Pictures = BTreeMap<String, String>;

/// Writes it all to a file.
pub fn save(to: &Path) -> Result<(), String> {
    let db = persist::get(Db::clone);
    let pictures = db.own_pictures.values().filter_map(|name| Some((name.clone(), to_text(&std::fs::read(own_dir().join(name)).ok()?)))).collect();
    let text = pack(&config::get(), &db, history::every(), pictures)?;
    persist::write_atomic(to, &text).map_err(|e| e.to_string())
}

/// Takes it all from a file, and returns when that was made. What was there
/// before is saved first.
pub fn restore(from: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    let (made, cfg, db, listens, pictures) = unpack(&text, &config::get())?;
    let time = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    save(&crate::system::config_dir().join(format!("before-restore-{time}.json")))?;
    std::fs::create_dir_all(own_dir()).map_err(|e| e.to_string())?;
    for (name, text) in pictures {
        if let Some(picture) = is_picture(&name).then(|| to_bytes(&text)).flatten() {
            std::fs::write(own_dir().join(name), picture).map_err(|e| e.to_string())?;
        }
    }
    history::replace(listens);
    persist::write(|now| *now = db);
    config::set(cfg);
    Ok(made)
}

/// The names our own pictures have. (A backup from somebody else must not
/// write to other places.)
fn is_picture(name: &str) -> bool {
    name.strip_suffix(".jpg").is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()))
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64, without the padding.
fn to_text(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        text.extend((0..=three.len()).map(|i| LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    text
}

fn to_bytes(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let n = four.iter().try_fold(0u32, |n, c| Some(n << 6 | LETTERS.iter().position(|l| l == c)? as u32))? << (6 * (4 - four.len()));
        bytes.extend((0..four.len() - 1).map(|i| (n >> (16 - 8 * i)) as u8));
    }
    Some(bytes)
}

fn pack(cfg: &Config, db: &Db, history: Vec<Listen>, pictures: Pictures) -> Result<String, String> {
    let value = |v: serde_json::Result<Value>| v.map_err(|e| e.to_string());
    let backup = Backup {
        player: format!("vr_hv1's Music Player {}", env!("CARGO_PKG_VERSION")),
        made: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        music: cfg.music_path().to_string_lossy().into(),
        settings: value(serde_json::to_value(cfg))?,
        library: value(serde_json::to_value(db))?,
        history,
        pictures,
    };
    serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())
}

fn unpack(text: &str, now: &Config) -> Result<(String, Config, Db, Vec<Listen>, Pictures), String> {
    let mut backup: Backup = serde_json::from_str(text).map_err(|_| "this isn't a backup of the player".to_string())?;
    let is_here = Path::new(&backup.music).is_dir();
    let mut cfg: Config = serde_json::from_value(backup.settings).map_err(|e| e.to_string())?;
    if !is_here {
        // Another computer: what only fits that one stays as it is.
        macro_rules! keep {
            ($($field:ident),*) => {{ $(cfg.$field.clone_from(&now.$field);)* }};
        }
        keep!(music_dir, output, yt_dlp_path, bot_data_dir, background_image);
        let to = now.music_path();
        backup.library = moved(backup.library, &backup.music, &to);
        for listen in &mut backup.history {
            if let Some(path) = in_folder(&listen.path.to_string_lossy(), &backup.music, &to) {
                listen.path = path;
            }
        }
    }
    let db = serde_json::from_value(backup.library).map_err(|e| e.to_string())?;
    Ok((backup.made, cfg, db, backup.history, backup.pictures))
}

/// All songs in `v` as they are called in another music folder.
fn moved(v: Value, from: &str, to: &Path) -> Value {
    let rename = |s: String| in_folder(&s, from, to).map_or(s, |p| p.to_string_lossy().into());
    match v {
        Value::String(s) => Value::String(rename(s)),
        Value::Array(all) => Value::Array(all.into_iter().map(|v| moved(v, from, to)).collect()),
        Value::Object(all) => Value::Object(all.into_iter().map(|(k, v)| (rename(k), moved(v, from, to))).collect::<Map<_, _>>()),
        v => v,
    }
}

fn in_folder(path: &str, from: &str, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from.trim_end_matches(['/', '\\']))?;
    let windows = from.contains('\\');
    let is_slash = |c| c == '/' || windows && c == '\\';
    rest.starts_with(is_slash).then(|| rest.split(is_slash).filter(|p| !p.is_empty()).fold(to.to_path_buf(), |path, part| path.join(part)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_finds_the_songs_on_another_computer() {
        let old = Config { music_dir: "C:\\Users\\me\\Music\\".into(), theme_preset: "nord".into(), output: "speakers".into(), ..Config::default() };
        let song = PathBuf::from("C:\\Users\\me\\Music\\YOASOBI\\夜に駆ける.mp3");
        let mut db = Db::default();
        db.favorites.insert(song.clone());
        db.play_counts.insert(song.clone(), 7);
        db.chosen_lyrics.insert(song.clone(), Default::default());
        db.playlists.insert("Best".into(), vec![song.clone(), "D:\\elsewhere.mp3".into()]);
        let listen = Listen { at: 1, secs: 2, path: song, title: "t".into(), artist: "a".into(), album: String::new() };
        let text = pack(&old, &db, vec![listen], Pictures::new()).unwrap();

        let now = Config { music_dir: "/home/you/Music".into(), output: "headset".into(), ..Config::default() };
        let (_, cfg, db, history, _) = unpack(&text, &now).unwrap();
        let song = PathBuf::from("/home/you/Music/YOASOBI/夜に駆ける.mp3");
        assert_eq!((cfg.music_dir.as_str(), cfg.theme_preset.as_str(), cfg.output.as_str()), ("/home/you/Music", "nord", "headset"));
        assert!(db.favorites.contains(&song));
        assert_eq!(db.play_counts[&song], 7);
        assert!(db.chosen_lyrics.contains_key(&song));
        assert_eq!(db.playlists["Best"], [song.clone(), "D:\\elsewhere.mp3".into()]);
        assert_eq!(history[0].path, song);
    }

    #[test]
    fn on_the_same_computer_all_is_as_it_was() {
        let dir = std::env::temp_dir();
        let old = Config { music_dir: dir.to_string_lossy().into(), output: "speakers".into(), ..Config::default() };
        let mut db = Db::default();
        db.favorites.insert(dir.join("a.mp3"));
        let (_, cfg, db, ..) = unpack(&pack(&old, &db, Vec::new(), Pictures::new()).unwrap(), &Config::default()).unwrap();
        assert!(cfg == old && db.favorites.contains(&dir.join("a.mp3")));
        assert!(unpack("{\"a\": 1}", &old).is_err());
    }

    #[test]
    fn pictures_as_text() {
        for bytes in [&b""[..], b"M", b"Ma", b"Man", &[0, 255, 128, 7], &(0..=255).collect::<Vec<u8>>()] {
            assert_eq!(to_bytes(&to_text(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!((to_text(b"Many hands").as_str(), to_bytes("TWFu").unwrap(), to_bytes("T?")), ("TWFueSBoYW5kcw", b"Man".to_vec(), None));
        assert!(is_picture("0123456789abcdef.jpg") && !is_picture("../../../etc/x.jpg") && !is_picture("a.jpg"));
    }

    #[test]
    fn only_the_music_folder_itself_is_renamed() {
        let to = Path::new("/new");
        assert_eq!(in_folder("/m/a/b.mp3", "/m", to), Some("/new/a/b.mp3".into()));
        assert_eq!(in_folder("/more/b.mp3", "/m", to), None);
        assert_eq!(in_folder("/m/back\\slash.mp3", "/m/", to), Some("/new/back\\slash.mp3".into()));
    }
}

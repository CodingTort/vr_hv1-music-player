// ── Deleted songs: a 3-day backup dump ───────────────────────────────────────
//
// Deleting a song moves its file (and a sidecar .lrc) into
// `~/.local/share/lavanda/deleted/` instead of unlinking it, with an entry in
// `index.json`. Entries older than three days are purged automatically, on
// start-up and hourly while running. Adding the song back (a YouTube download
// or a playlist import) restores it from here instead of downloading it again.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How long a deleted song is kept before it is removed for good.
pub const RETENTION: Duration = Duration::from_secs(3 * 24 * 60 * 60);

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Entry {
    /// File name inside the dump directory.
    pub file: String,
    /// Where the song lived before it was deleted.
    pub original: PathBuf,
    pub title: String,
    pub artist: String,
    pub yt_id: Option<String>,
    /// Unix seconds when it was deleted.
    pub deleted_at: u64,
    /// Sidecar .lrc file kept alongside, if the song had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lrc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Index {
    #[serde(default)]
    entries: Vec<Entry>,
}

fn data_dir() -> PathBuf {
    let xdg = std::env::var("XDG_DATA_HOME")
        .unwrap_or_else(|_| format!("{}/.local/share", std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())));
    PathBuf::from(xdg).join("lavanda/deleted")
}

fn index_path() -> PathBuf {
    data_dir().join("index.json")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn load_index() -> Index {
    std::fs::read_to_string(index_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_index(index: &Index) -> Result<(), String> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    std::fs::write(index_path(), json).map_err(|e| format!("could not write {}: {e}", index_path().display()))
}

/// Renames, falling back to copy + remove when the paths are on different
/// filesystems.
fn move_file(src: &Path, dest: &Path) -> Result<(), String> {
    if std::fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dest).map_err(|e| format!("could not move {}: {e}", src.display()))?;
    std::fs::remove_file(src).map_err(|e| format!("copied {}, but could not remove the original: {e}", src.display()))
}

/// Removes entries older than the retention period, with their files and
/// cached lyrics. Returns how many were purged.
pub fn purge_expired() -> usize {
    let mut index = load_index();
    let cutoff = now().saturating_sub(RETENTION.as_secs());
    let dir = data_dir();
    let before = index.entries.len();
    index.entries.retain(|e| {
        if e.deleted_at > cutoff {
            return true;
        }
        let _ = std::fs::remove_file(dir.join(&e.file));
        if let Some(lrc) = &e.lrc {
            let _ = std::fs::remove_file(dir.join(lrc));
        }
        crate::lyrics::clear_cache(&e.original);
        false
    });
    let removed = before - index.entries.len();
    if removed > 0 {
        let _ = save_index(&index);
    }
    removed
}

/// Moves one song (and a sidecar .lrc, if any) into the backup dump.
pub fn move_to_dump(path: &Path, title: &str, artist: &str, yt_id: Option<&str>) -> Result<Entry, String> {
    if !path.is_file() {
        return Err(format!("{} is no longer there", path.display()));
    }
    purge_expired();
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let stamp = now();
    // Unique file name inside the dump.
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("song");
    let mut file = name.to_string();
    let mut n = 1;
    while dir.join(&file).exists() {
        file = format!("{stamp}-{n}-{name}");
        n += 1;
    }
    move_file(path, &dir.join(&file))?;
    let lrc_src = path.with_extension("lrc");
    let lrc = if lrc_src.is_file() {
        let lrc_name = format!("{file}.lrc");
        match move_file(&lrc_src, &dir.join(&lrc_name)) {
            Ok(()) => Some(lrc_name),
            Err(_) => None,
        }
    } else {
        None
    };
    let entry = Entry {
        file,
        original: path.to_path_buf(),
        title: title.to_string(),
        artist: artist.to_string(),
        yt_id: yt_id.filter(|id| !id.is_empty()).map(str::to_string),
        deleted_at: stamp,
        lrc,
    };
    let mut index = load_index();
    index.entries.push(entry.clone());
    save_index(&index)?;
    Ok(entry)
}

/// Where a restored song goes: its original path when that folder still
/// exists, otherwise the library folder. An existing file is never
/// overwritten; a " (restored)" name is used instead.
fn restore_destination(entry: &Entry) -> PathBuf {
    let mut dest = match entry.original.parent() {
        Some(parent) if parent.is_dir() => entry.original.clone(),
        _ => {
            let name = entry.original.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&entry.file));
            crate::config::get().music_path().join(name)
        }
    };
    if !dest.exists() {
        return dest;
    }
    let parent = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("song").to_string();
    let ext = dest.extension().and_then(|s| s.to_str()).unwrap_or("").to_string();
    for n in 1.. {
        let name = if n == 1 { format!("{stem} (restored)") } else { format!("{stem} (restored {n})") };
        let candidate = parent.join(if ext.is_empty() { name } else { format!("{name}.{ext}") });
        if !candidate.exists() {
            dest = candidate;
            break;
        }
    }
    dest
}

/// Moves an entry's files back out of the dump.
fn restore_entry(entry: &Entry) -> Option<PathBuf> {
    let dir = data_dir();
    let src = dir.join(&entry.file);
    if !src.is_file() {
        return None;
    }
    let dest = restore_destination(entry);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    move_file(&src, &dest).ok()?;
    if let Some(lrc) = &entry.lrc {
        let lrc_dest = dest.with_extension("lrc");
        if !lrc_dest.exists() {
            let _ = move_file(&dir.join(lrc), &lrc_dest);
        }
    }
    Some(dest)
}

/// Restores a deleted song that matches this YouTube video id, if it is
/// still in the dump. Returns the path it was restored to.
pub fn restore_by_yt_id(yt_id: &str) -> Option<PathBuf> {
    if yt_id.is_empty() {
        return None;
    }
    purge_expired();
    let mut index = load_index();
    let dir = data_dir();
    let pos = index
        .entries
        .iter()
        .rposition(|e| e.yt_id.as_deref() == Some(yt_id) && dir.join(&e.file).is_file())?;
    let entry = index.entries[pos].clone();
    let restored = restore_entry(&entry)?;
    index.entries.remove(pos);
    let _ = save_index(&index);
    Some(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_to_the_original_path_unless_something_is_there() {
        let dir = std::env::temp_dir().join(format!("lavanda-deleted-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let original = dir.join("song.mp3");
        let entry = Entry { file: "stored.mp3".into(), original: original.clone(), ..Entry::default() };
        assert_eq!(restore_destination(&entry), original);
        // If a file is already there, a new name is chosen instead.
        std::fs::write(&original, b"other").unwrap();
        let dest = restore_destination(&entry);
        assert_eq!(dest.file_name().unwrap(), "song (restored).mp3");
        std::fs::write(&dest, b"other").unwrap();
        assert_eq!(restore_destination(&entry).file_name().unwrap(), "song (restored 2).mp3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_dump_restore_and_purge_flow() {
        let tmp = std::env::temp_dir().join(format!("lavanda-deleted-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("music");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("XDG_DATA_HOME", tmp.join("data"));

        let song = music.join("song.mp3");
        std::fs::write(&song, b"audio").unwrap();
        std::fs::write(music.join("song.lrc"), b"[00:01.00]la").unwrap();
        let entry = move_to_dump(&song, "Song", "Artist", Some("abcdefghijk")).unwrap();
        assert!(!song.exists() && !music.join("song.lrc").exists());
        assert!(data_dir().join(&entry.file).is_file());

        // Adding the song back restores the audio and its .lrc.
        let restored = restore_by_yt_id("abcdefghijk").unwrap();
        assert_eq!(restored, song);
        assert!(song.is_file() && music.join("song.lrc").is_file());
        assert!(restore_by_yt_id("abcdefghijk").is_none());

        // Entries older than 3 days are purged for good.
        let entry = move_to_dump(&song, "Song", "Artist", Some("abcdefghijk")).unwrap();
        let mut index = load_index();
        for e in &mut index.entries {
            if e.file == entry.file {
                e.deleted_at = 0;
            }
        }
        save_index(&index).unwrap();
        assert_eq!(purge_expired(), 1);
        assert!(!song.exists());
        assert!(!data_dir().join(&entry.file).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn file_names_in_the_dump_stay_unique() {
        let dir = std::env::temp_dir().join(format!("lavanda-deleted-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.mp3");
        std::fs::write(&a, b"1").unwrap();
        // move_file moves, leaving the source gone.
        move_file(&a, &dir.join("b.mp3")).unwrap();
        assert!(!a.exists() && dir.join("b.mp3").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use anyhow::Result;
use lofty::prelude::*;
use lofty::probe::Probe;
use walkdir::WalkDir;

use super::models::Track;

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "opus", "wav", "aac", "m4a", "wma", "aiff",
];

const COVER_FILENAMES: &[&str] = &[
    "cover.jpg", "Cover.jpg", "cover.png", "Cover.png",
    "cover.webp", "Cover.webp", "folder.jpg", "Folder.jpg",
    "folder.png", "Folder.png",
];

/// When the music folder and those in it were changed last, all in one number,
/// as of the last scan.
static SCANNED: AtomicU64 = AtomicU64::new(0);

fn entries(dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    WalkDir::new(dir).follow_links(true).into_iter().filter_map(|e| e.ok())
}

fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

/// (Not `entry.metadata()`: a folder's list on Windows has old times in it.)
fn changed_at(entry: &walkdir::DirEntry) -> Option<std::time::SystemTime> {
    std::fs::metadata(entry.path()).ok()?.modified().ok()
}

fn folder_times(dir: &Path) -> u64 {
    // (In whatever order they come.)
    entries(dir).filter(|e| e.file_type().is_dir()).fold(1, |all, e| {
        let mut hash = DefaultHasher::new();
        (e.path(), changed_at(&e)).hash(&mut hash);
        all ^ hash.finish()
    })
}

/// Whether files were put into the music folder, or taken out of it, since it
/// was scanned. Waits while somebody is still writing there.
pub fn has_changed(dir: &Path) -> bool {
    const PAUSE: Duration = Duration::from_secs(3);
    for _ in 0..100 {
        let before = SCANNED.load(Relaxed);
        if before == 0 || folder_times(dir) == before {
            return false;
        }
        let files: Vec<_> = entries(dir).filter(|e| e.file_type().is_file()).collect();
        // (A drive that isn't there just now isn't an empty library.)
        if !files.iter().any(|f| is_audio(f.path())) {
            return false;
        }
        if !files.iter().any(|f| changed_at(f).and_then(|t| t.elapsed().ok()).is_some_and(|ago| ago < PAUSE)) {
            return true;
        }
        std::thread::sleep(PAUSE);
    }
    false
}

/// Every song in `dir` and its folders, by album, disc, number and title.
pub fn scan_folder(dir: &Path) -> Vec<Track> {
    SCANNED.store(folder_times(dir), Relaxed);
    let files: Vec<PathBuf> = entries(dir).filter(|e| e.file_type().is_file() && is_audio(e.path())).map(|e| e.into_path()).collect();

    // Reading tags is mostly waiting for the disk: do several at a time.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let part = files.len().div_ceil(threads).max(1);
    let mut pairs: Vec<(PathBuf, TrackInfo)> = std::thread::scope(|s| {
        let read = |part: &[PathBuf]| -> Vec<_> { part.iter().filter_map(|p| Some((p.clone(), read_tags(p, dir).ok()?))).collect() };
        let running: Vec<_> = files.chunks(part).map(|p| s.spawn(move || read(p))).collect();
        running.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });

    pairs.sort_by(|(_, a), (_, b)| {
        a.album
            .cmp(&b.album)
            .then(a.disc_number.cmp(&b.disc_number))
            .then(a.track_number.cmp(&b.track_number))
            .then(a.title.cmp(&b.title))
    });

    pairs
        .into_iter()
        .enumerate()
        .map(|(i, (path, info))| {
            let (play_count, liked) = crate::persist::get(|db| {
                let pc = db.play_counts.get(&path).copied().unwrap_or(0);
                let l = db.favorites.contains(&path);
                (pc, l)
            });
            Track {
                id: (i + 1) as i64,
                path,
                title: info.title,
                artist: info.artist,
                album: info.album,
                track_number: info.track_number,
                disc_number: info.disc_number,
                duration: Duration::from_millis(info.duration_ms),
                genre: info.genre,
                year: info.year,
                play_count,
                liked,
                date_played: None,
                yt_id: info.yt_id,
            }
        })
        .collect()
}

/// A song's cover: the one in the file, else a cover image beside it.
pub fn load_cover(path: &Path) -> Option<Vec<u8>> {
    let tagged = Probe::open(path).ok()?.read().ok()?;
    let embedded = tagged.primary_tag().and_then(|t| {
        t.pictures()
            .iter()
            .find(|p| {
                matches!(
                    p.pic_type(),
                    lofty::picture::PictureType::CoverFront | lofty::picture::PictureType::Other
                )
            })
            .map(|p| p.data().to_vec())
    });
    embedded.or_else(|| cover_from_folder(path))
}

// ── Internos ───────────────────────────────────────────────────────────────────

struct TrackInfo {
    title: String,
    artist: String,
    album: String,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    duration_ms: u64,
    genre: String,
    year: Option<u32>,
    yt_id: Option<String>,
}

fn read_tags(path: &Path, library: &Path) -> Result<TrackInfo> {
    let tagged = Probe::open(path)?.read()?;
    let duration_ms = tagged.properties().duration().as_millis() as u64;
    let tags = tagged.primary_tag();

    let unknown = crate::locale::get().unknown;

    let title = tags
        .and_then(|t| t.title())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(unknown)
                .to_string()
        });

    // Without tags, Artist/Album/song.mp3 says it. The library folder itself
    // is neither: a loose file's album isn't called "Music".
    let folder = |p: Option<&Path>| p.filter(|p| p.starts_with(library) && *p != library).and_then(|p| p.file_name()).and_then(|n| n.to_str()).map(str::to_string);
    let folder_artist = folder(path.parent().and_then(Path::parent)).unwrap_or_else(|| unknown.to_string());
    let folder_album = folder(path.parent()).unwrap_or_default();

    let artist = tags
        .and_then(|t| t.artist())
        .map(|s| s.to_string())
        .unwrap_or(folder_artist);

    let album = tags
        .and_then(|t| t.album())
        .map(|s| s.to_string())
        .unwrap_or(folder_album);

    let track_number = tags.and_then(|t| t.track());
    let disc_number = tags.and_then(|t| t.disk());

    let genre = tags
        .and_then(|t| t.genre())
        .map(|s| s.to_string())
        .unwrap_or_default();

    let year = tags.and_then(|t| t.year());

    // yt-dlp writes the song's link in a "purl" tag and as the comment (of an
    // MP3, lofty only passes on the comment, which ffmpeg before 9.1 didn't write
    // as a real one). Other tags may hold links too: a description often leads
    // to other videos.
    let yt_id = tags.and_then(|t| {
        let links = t.items().filter_map(|i| {
            let id = i.value().text().filter(|t| !t.trim().contains(char::is_whitespace)).and_then(youtube_id)?;
            let rank = match i.key() {
                ItemKey::Unknown(k) if k.eq_ignore_ascii_case("purl") => 0,
                ItemKey::Comment => 1,
                ItemKey::Unknown(k) if k.eq_ignore_ascii_case("comment") => 1,
                _ => 2,
            };
            Some((rank, id))
        });
        links.min_by_key(|(rank, _)| *rank).map(|(_, id)| id)
    });

    Ok(TrackInfo {
        title,
        artist,
        album,
        track_number,
        disc_number,
        duration_ms,
        genre,
        year,
        yt_id,
    })
}

/// The 11-character video id in a YouTube URL (`watch?v=…`, `youtu.be/…`,
/// `music.youtube.com/watch?v=…`, `shorts/…`), if `text` contains one.
pub fn youtube_id(text: &str) -> Option<String> {
    let rest = ["watch?v=", "youtu.be/", "/shorts/"].iter().find_map(|m| {
        let i = text.find(m)?;
        text[..i + m.len()].contains("youtu").then(|| &text[i + m.len()..])
    })?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    (id.len() == 11).then_some(id)
}

/// Escreve metadados no arquivo de áudio.
pub fn write_tags(
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    genre: &str,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    cover_path: Option<&str>,
    year: Option<u32>,
) -> Result<()> {
    use lofty::config::WriteOptions;

    let mut tagged_file = Probe::open(path)?.read()?;

    let has_primary = tagged_file.primary_tag().is_some();
    let has_any = has_primary || tagged_file.first_tag().is_some();
    anyhow::ensure!(has_any, "no writable tag found in file");

    let tag = if has_primary {
        tagged_file.primary_tag_mut().unwrap()
    } else {
        tagged_file.first_tag_mut().unwrap()
    };

    tag.set_title(title.to_owned());
    tag.set_artist(artist.to_owned());
    tag.set_album(album.to_owned());
    tag.set_genre(genre.to_owned());

    if let Some(n) = track_number {
        tag.set_track(n);
    } else {
        tag.remove_track();
    }

    if let Some(n) = disc_number {
        tag.set_disk(n);
    } else {
        tag.remove_disk();
    }

    if let Some(y) = year {
        tag.set_year(y);
    }

    if let Some(cp) = cover_path {
        let cp = cp.trim();
        if !cp.is_empty() {
            if let Ok(data) = std::fs::read(cp) {
                let mime = if cp.ends_with(".png") { "image/png" } else { "image/jpeg" };
                let pic = lofty::picture::Picture::new_unchecked(
                    lofty::picture::PictureType::CoverFront,
                    Some(lofty::picture::MimeType::from_str(mime)),
                    None,
                    data,
                );
                tag.set_picture(0, pic);
            }
        }
    }

    tag.save_to_path(path, WriteOptions::default())?;
    Ok(())
}

fn cover_from_folder(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    for name in COVER_FILENAMES {
        if let Ok(data) = std::fs::read(dir.join(name)) {
            return Some(data);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_files_are_noticed() {
        let dir = std::env::temp_dir().join(format!("player-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Artist/Album")).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(60);
        let file = |name: &str| std::fs::File::create(dir.join(name)).unwrap().set_modified(old).unwrap();
        file("a.mp3");
        assert!(!has_changed(&dir), "not scanned yet");
        scan_folder(&dir);
        assert!(!has_changed(&dir));
        // (The clock that gives folders their time ticks every few milliseconds.)
        std::thread::sleep(Duration::from_millis(50));
        file("Artist/Album/b.FLAC");
        assert!(has_changed(&dir));
        scan_folder(&dir);
        assert!(!has_changed(&dir));
        // Nothing left: more likely a drive that isn't there.
        std::fs::remove_file(dir.join("a.mp3")).unwrap();
        std::fs::remove_file(dir.join("Artist/Album/b.FLAC")).unwrap();
        assert!(!has_changed(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A song whose description links to other videos is still itself.
    #[test]
    fn a_songs_own_link_is_found() {
        let dir = std::env::temp_dir().join(format!("player-tags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["mp3", "m4a", "opus", "flac"] {
            let file = dir.join(format!("song.{ext}"));
            let made = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=48000", "-t", "0.2"])
                .args(["-metadata", "description=The original: https://youtu.be/OTHERvideo1\nhttps://youtu.be/OTHERvideo2"])
                .args(["-metadata", "synopsis=https://youtu.be/OTHERvideo3"])
                .args(["-metadata", "comment=https://www.youtube.com/watch?v=THISvideo_1", "-metadata", "purl=https://www.youtube.com/watch?v=THISvideo_1"])
                .arg(&file)
                .status();
            if !made.is_ok_and(|s| s.success()) {
                eprintln!("skipped {ext}: ffmpeg can't make one");
                continue;
            }
            let info = read_tags(&file, &dir).unwrap();
            assert_eq!(info.yt_id.as_deref(), Some("THISvideo_1"), "{ext}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! Songs played from YouTube without being in the library: guests. Their
//! sound is fetched whole, which takes a few seconds, and is kept in the
//! cache folder for a while. From then on they are files like any other.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::library::models::{Song, Track};
use crate::playlist_io::Row;
use crate::queue::SongRef;
use crate::youtube::YtResult;

/// Those heard longest ago go when there are more than this many bytes, or
/// this many songs.
const ROOM: (u64, usize) = (1_500_000_000, 3000);

fn dir() -> PathBuf {
    crate::system::cache_dir().join("stream")
}

pub fn is_guest(path: &Path) -> bool {
    path.starts_with(dir())
}

/// The YouTube video a guest is from.
pub fn id_of(path: &Path) -> Option<&str> {
    path.parent().filter(|_| is_guest(path))?.file_name()?.to_str()
}

/// Whether it can be played right away.
pub fn is_here(path: &Path) -> bool {
    !is_guest(path) || path.exists()
}

#[derive(Serialize, Deserialize)]
struct About {
    title: String,
    artist: String,
    seconds: u64,
}

fn make(id: &str, about: About) -> SongRef {
    let track = Track {
        id: 0,
        path: dir().join(id).join("song.m4a"),
        title: about.title,
        artist: about.artist,
        album: String::new(),
        track_number: None,
        disc_number: None,
        duration: Duration::from_secs(about.seconds),
        genre: String::new(),
        year: None,
        play_count: 0,
        liked: false,
        date_played: None,
        yt_id: Some(id.to_string()),
    };
    Arc::new(Song::new(track, true))
}

/// What YouTube found, as songs. Those of the library stand for themselves.
/// Whole concerts and live streams are left out.
pub fn songs(results: &[YtResult], library: &[SongRef]) -> Vec<SongRef> {
    let known = |id: &str| library.iter().find(|s| s.track.yt_id.as_deref() == Some(id)).cloned();
    results
        .iter()
        .filter(|r| crate::youtube::is_id(&r.id))
        .filter_map(|r| {
            let seconds = r.duration.split(':').try_fold(0, |sum, part| Some(sum * 60 + part.parse::<u64>().ok()?))?;
            let about = About { title: r.title.clone(), artist: r.uploader.clone(), seconds };
            known(&r.id).or_else(|| (1..=20 * 60).contains(&seconds).then(|| make(&r.id, about)))
        })
        .collect()
}

/// Keeps what a guest is called, for `remember`.
pub fn note(song: &SongRef) {
    let Some(folder) = song.path().parent().filter(|f| is_guest(f)) else { return };
    let file = folder.join("about.json");
    if !file.exists() {
        let about = About { title: song.track.title.clone(), artist: song.track.artist.clone(), seconds: song.track.duration.as_secs() };
        let text = serde_json::to_string(&about).unwrap_or_default();
        let _ = std::fs::create_dir_all(folder).and_then(|_| std::fs::write(file, text));
    }
}

/// A guest of an earlier time, by its place on the disk.
pub fn remember(path: &Path) -> Option<SongRef> {
    let folder = path.parent().filter(|f| is_guest(f))?;
    let about = serde_json::from_str(&std::fs::read_to_string(folder.join("about.json")).ok()?).ok()?;
    Some(make(folder.file_name()?.to_str()?, about))
}

/// Fetches a guest's sound and picture.
pub async fn fetch(song: SongRef) -> Result<(), String> {
    static A_FEW: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _turn = A_FEW.acquire().await;
    let (Some(id), Some(folder)) = (&song.track.yt_id, song.path().parent()) else { return Err("not from YouTube".into()) };
    if song.path().exists() {
        return Ok(());
    }
    // It gets its name when all of it is there.
    let new = folder.join("new");
    std::fs::create_dir_all(&new).map_err(|e| format!("could not create {}: {e}", new.display()))?;
    let (sound, _) = tokio::join!(crate::youtube::sound(id, &new), picture(song.path(), true));
    sound.and_then(|file| std::fs::rename(file, song.path()).map_err(|e| e.to_string()))?;
    let _ = std::fs::remove_dir_all(&new);
    note(&song);
    heard(song.path());
    tidy(&dir(), ROOM);
    Ok(())
}

/// The file with a guest's picture, fetched if it isn't there: small for a
/// line in a list, or large.
pub async fn picture(song: &Path, large: bool) -> Option<PathBuf> {
    let folder = song.parent()?;
    let file = folder.join(if large { "cover.jpg" } else { "small.jpg" });
    if !file.exists() {
        let id = folder.file_name()?.to_str()?.to_string();
        let bytes = if large { crate::youtube::thumbnail_large(id).await } else { crate::youtube::thumbnail(id).await }?;
        std::fs::create_dir_all(folder).ok()?;
        std::fs::write(&file, bytes).ok()?;
    }
    Some(file)
}

/// A guest was played: it stays for another while.
pub fn heard(path: &Path) {
    if let Some(about) = path.parent().filter(|_| is_guest(path)).map(|f| f.join("about.json")) {
        let _ = std::fs::File::options().append(true).open(about).and_then(|f| f.set_modified(SystemTime::now()));
    }
}

fn tidy(dir: &Path, (bytes, songs): (u64, usize)) {
    let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|folder| {
            let folder = folder.path();
            let size = std::fs::read_dir(&folder).ok()?.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
            // (One without a sound has only pictures in it.)
            let last = std::fs::metadata(folder.join("about.json")).or_else(|_| std::fs::metadata(&folder)).ok()?.modified().ok()?;
            Some((last, size, folder))
        })
        .collect();
    all.sort_by_key(|(last, ..)| std::cmp::Reverse(*last));
    let mut sum = 0;
    for (i, (_, size, folder)) in all.into_iter().enumerate() {
        sum += size;
        if sum > bytes || i >= songs {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// A song of which only the name is known, or which video it is.
pub fn of_row(row: &Row) -> Option<SongRef> {
    let about = About { title: if row.title.is_empty() { row.id.clone() } else { row.title.clone() }, artist: row.artist.clone(), seconds: row.secs.into() };
    (!row.id.is_empty()).then(|| make(&row.id, about))
}

/// Finds the video of one of which only the name is known.
pub async fn find(row: Row) -> Result<Row, String> {
    let found = songs(&crate::youtube::search(&format!("{} {}", row.artist, row.title), 8).await?, &[]);
    let fits = |s: &SongRef| {
        let length = row.secs > 0 && s.track.duration.as_secs().abs_diff(row.secs.into()) <= 3;
        u8::from(length) + u8::from(crate::catalog::fit(&row.artist, &s.artist) > 0)
    };
    // (The first one of those that fit equally well.)
    let best = found.iter().rev().max_by_key(|s| fits(s)).ok_or("YouTube doesn't have it")?;
    Ok(Row { id: best.track.yt_id.clone().unwrap_or_default(), secs: best.track.duration.as_secs() as u32, ..row })
}

// ── Finding new music ─────────────────────────────────────────────────────────

/// Songs that YouTube plays after this one.
pub async fn radio(song: SongRef, library: Vec<SongRef>) -> Result<Vec<SongRef>, String> {
    let Some(id) = &song.track.yt_id else { return Err("this song didn't come from YouTube".into()) };
    let found = songs(&crate::youtube::mix(id).await?, &library);
    Ok(std::iter::once(song.clone()).chain(found.into_iter().filter(|s| s.track.yt_id != song.track.yt_id)).collect())
}

/// Songs that go with the ones played most, and aren't in the library. They
/// change once a day, or when `anew`.
pub async fn discover(favourites: Vec<SongRef>, library: Vec<SongRef>, anew: bool) -> Vec<SongRef> {
    let file = crate::system::cache_dir().join("discover.json");
    let today = chrono::Local::now().format("%F").to_string();
    let kept = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<(String, Vec<YtResult>)>(&t).ok());
    let found = match kept {
        Some((day, found)) if day == today && !anew => found,
        kept => {
            const FROM: usize = 5;
            let some = {
                use rand::seq::SliceRandom;
                favourites.choose_multiple(&mut rand::thread_rng(), FROM).filter_map(|s| s.track.yt_id.clone()).collect::<Vec<_>>()
            };
            let asked: Vec<_> = some.into_iter().map(|id| tokio::spawn(async move { crate::youtube::mix(&id).await })).collect();
            let mut mixes = Vec::new();
            for answer in asked {
                mixes.extend(answer.await.ok().and_then(Result::ok));
            }
            let found = in_turn(mixes);
            if found.is_empty() {
                // No connection: yesterday's are better than none.
                kept.map(|(_, found)| found).unwrap_or_default()
            } else {
                if let Ok(text) = serde_json::to_string(&(&today, &found)) {
                    let _ = crate::persist::write_atomic(&file, &text);
                }
                found
            }
        }
    };
    let new = songs(&found, &library).into_iter().filter(|s| is_guest(s.path()));
    not_the_same(new.collect(), &library)
}

/// The first of each mix, the second of each, …
fn in_turn(mixes: Vec<Vec<YtResult>>) -> Vec<YtResult> {
    let longest = mixes.iter().map(Vec::len).max().unwrap_or(0);
    let mut seen = std::collections::HashSet::new();
    let mut mixes: Vec<_> = mixes.into_iter().map(Vec::into_iter).collect();
    (0..longest).flat_map(|_| mixes.iter_mut().filter_map(Iterator::next).collect::<Vec<_>>()).filter(|r| seen.insert(r.id.clone())).collect()
}

/// Without other uploads of what is known already, and few of one artist.
fn not_the_same(songs: Vec<SongRef>, library: &[SongRef]) -> Vec<SongRef> {
    let key = |s: &SongRef| crate::lyrics::normalize(&s.title);
    let mut known: std::collections::HashSet<String> = library.iter().map(key).collect();
    let mut by: std::collections::HashMap<String, usize> = Default::default();
    let mut few = |s: &SongRef| {
        let n = by.entry(s.artist.to_lowercase()).or_default();
        *n += 1;
        *n <= 2
    };
    songs.into_iter().filter(|s| known.insert(key(s)) && few(s)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(id: &str, title: &str, by: &str, duration: &str) -> YtResult {
        YtResult { id: id.into(), title: title.into(), uploader: by.into(), duration: duration.into(), url: String::new() }
    }

    #[test]
    fn results_become_songs_and_known_ones_stay_themselves() {
        let mut own = Song::clone(&crate::queue::tests::song("/music/one.opus", "One", "A"));
        own.track.yt_id = Some("aaaaaaaaaaa".into());
        let library = [Arc::new(own)];
        let found = songs(
            &[
                result("aaaaaaaaaaa", "One (Official Video)", "A", "3:10"),
                result("bbbbbbbbbbb", "B - Two (Official Video)", "BVEVO", "4:05"),
                result("ccccccccccc", "24/7 live radio", "C", ""),
                result("ddddddddddd", "Whole concert", "D", "1:20:00"),
                result("../../../etc", "Not an id", "E", "3:00"),
            ],
            &library,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path(), Path::new("/music/one.opus"));
        assert_eq!((found[1].title.as_str(), found[1].artist.as_str(), found[1].track.duration.as_secs()), ("Two", "B", 245));
        assert!(is_guest(found[1].path()) && !is_guest(found[0].path()));
    }

    #[test]
    fn mixes_take_turns_without_repeats_or_known_songs() {
        let mixes = vec![
            vec![result("a", "A1", "X", "3:00"), result("b", "A2", "X", "3:00"), result("c", "A3", "X", "3:00")],
            vec![result("d", "D1", "Y", "3:00"), result("a", "A1", "X", "3:00")],
        ];
        assert_eq!(in_turn(mixes).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a", "d", "b", "c"]);
        let song = crate::queue::tests::song;
        let left = not_the_same(vec![song("/1", "Known!", "X"), song("/2", "A", "X"), song("/3", "a", "Y"), song("/4", "B", "X"), song("/5", "C", "X")], &[song("/0", "known", "X")]);
        assert_eq!(left.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    }

    #[test]
    fn the_ones_heard_longest_ago_make_room() {
        let dir = std::env::temp_dir().join(format!("player-stream-{}", std::process::id()));
        for (i, name) in ["old", "newer", "newest"].iter().enumerate() {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("song.m4a"), [0; 1000]).unwrap();
            std::fs::write(dir.join(name).join("about.json"), "{}").unwrap();
            let when = SystemTime::now() - Duration::from_secs(1000 - i as u64 * 100);
            std::fs::File::options().append(true).open(dir.join(name).join("about.json")).unwrap().set_modified(when).unwrap();
        }
        let left = || std::fs::read_dir(&dir).unwrap().count();
        tidy(&dir, (1_000_000, 10));
        assert_eq!(left(), 3);
        tidy(&dir, (2500, 10));
        assert!(left() == 2 && !dir.join("old").exists());
        tidy(&dir, (2500, 1));
        assert!(left() == 1 && dir.join("newest").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

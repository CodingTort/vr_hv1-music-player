//! What plays, and in which order: for the window and the terminal client.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::audio::AudioCommand;
use crate::library::models::{same_name, Song};

pub type SongRef = Arc<Song>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn turn(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// When the music stops by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sleep {
    At(Instant),
    EndOfSong,
}

/// It fades out this long before it stops for the night.
pub const SLEEPY: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct Queue {
    /// In the order they play.
    pub songs: Vec<SongRef>,
    /// The playing one.
    pub pos: usize,
    /// The order from before it was shuffled.
    unshuffled: Option<Vec<SongRef>>,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// What the sound engine was told about the next song.
    told: Option<(PathBuf, bool)>,
}

impl Queue {
    pub fn new(shuffle: bool, repeat: Repeat) -> Queue {
        Queue { shuffle, repeat, ..Default::default() }
    }

    pub fn current(&self) -> Option<&SongRef> {
        self.songs.get(self.pos)
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// Plays these, starting `from` this one or from the top. When shuffling,
    /// the rest follows in a new order.
    pub fn fill(&mut self, songs: Vec<SongRef>, from: Option<&Path>) {
        self.songs = songs;
        self.unshuffled = None;
        let start = from.and_then(|p| self.songs.iter().position(|s| s.path() == p));
        self.pos = start.unwrap_or(0);
        if self.shuffle {
            self.unshuffled = Some(self.songs.clone());
            self.mix(start);
        }
    }

    /// New order: the song at `first` comes first and stays where it is.
    fn mix(&mut self, first: Option<usize>) {
        let head = first.filter(|i| *i < self.songs.len()).map(|i| self.songs.remove(i));
        let rest = std::mem::take(&mut self.songs);
        self.songs = head.iter().cloned().chain(shuffled(rest, head.as_ref())).collect();
        self.pos = 0;
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if std::mem::replace(&mut self.shuffle, on) == on || self.songs.is_empty() {
            return;
        }
        if on {
            self.unshuffled = Some(self.songs.clone());
            self.mix(Some(self.pos));
        } else if let Some(order) = self.unshuffled.take() {
            // Back to the order it had. Songs added meanwhile stay, at the end.
            let playing = self.current().cloned();
            let has = |all: &[SongRef], s: &SongRef| all.iter().any(|o| o.path() == s.path());
            let extra: Vec<SongRef> = self.songs.iter().filter(|s| !has(&order, s)).cloned().collect();
            let kept = order.into_iter().filter(|s| has(&self.songs, s)).chain(extra).collect();
            self.songs = kept;
            self.pos = playing.and_then(|p| self.songs.iter().position(|s| s.path() == p.path())).unwrap_or(0);
        }
    }

    /// Which song comes after this one; `by_itself`: because it ended.
    pub fn after(&self, by_itself: bool) -> Option<usize> {
        match self.repeat {
            _ if self.songs.is_empty() => None,
            Repeat::One if by_itself => Some(self.pos),
            _ if self.pos + 1 < self.songs.len() => Some(self.pos + 1),
            Repeat::Off if by_itself => None,
            _ => Some(0),
        }
    }

    /// The next one that needn't be fetched from YouTube first.
    pub fn next_here(&self) -> Option<usize> {
        (self.pos + 1..self.songs.len()).find(|&i| crate::stream::is_here(self.songs[i].path()))
    }

    pub fn before(&self) -> Option<usize> {
        (!self.songs.is_empty()).then(|| if self.pos == 0 { self.songs.len() - 1 } else { self.pos - 1 })
    }

    /// Goes to this place. A shuffled queue that repeats gets its next round
    /// in a new order, as soon as its last song plays.
    pub fn go_to(&mut self, pos: usize) {
        self.pos = pos;
        self.told = None;
        if self.shuffle && self.repeat == Repeat::All && pos + 1 == self.songs.len() && pos > 0 {
            self.mix(Some(pos));
        }
    }

    /// The order for the sound engine about the song after this one, whenever
    /// that has changed. `stop`: nothing is to follow.
    pub fn news(&mut self, stop: bool) -> Option<AudioCommand> {
        // (One that is still on its way from YouTube comes when it is here.)
        let next = self.after(true).filter(|_| !stop).and_then(|i| self.songs.get(i)).filter(|s| crate::stream::is_here(s.path()));
        let next = next.zip(self.current()).map(|(next, now)| (next.path().to_path_buf(), follows(now, next)));
        if next == self.told {
            return None;
        }
        self.told.clone_from(&next);
        let (path, joined) = next.map_or((None, false), |(p, j)| (Some(p), j));
        Some(AudioCommand::Next { path, joined })
    }

    pub fn play_next(&mut self, songs: Vec<SongRef>) {
        self.insert(self.pos + 1, songs);
    }

    pub fn insert(&mut self, at: usize, songs: Vec<SongRef>) {
        let at = at.min(self.songs.len());
        self.songs.splice(at..at, songs);
    }

    pub fn add(&mut self, songs: Vec<SongRef>) {
        self.songs.extend(songs);
    }

    /// Lets the music go on when the queue is about to end: with songs from
    /// the library that go with the last ones, those heard least lately first.
    pub fn add_more(&mut self, library: &[SongRef], unwanted: impl Fn(&Song) -> bool) {
        const MORE: usize = 10;
        let lately = &self.songs[self.songs.len().saturating_sub(MORE)..];
        let alike = |s: &SongRef| {
            let same = |a: &str, b: &str| !a.trim().is_empty() && a.eq_ignore_ascii_case(b);
            lately.iter().map(|l| 3 * same(&l.artist, &s.artist) as u32 + 2 * same(&l.genre, &s.genre) as u32 + same(&l.album, &s.album) as u32).sum::<u32>()
        };
        let in_queue = |s: &SongRef| lately.iter().any(|l| l.path() == s.path());
        let mut rng = rand::thread_rng();
        let mut found: Vec<(f32, SongRef)> =
            library.iter().filter(|s| !in_queue(s) && !unwanted(s)).map(|s| ((alike(s) as f32 + 1.0) * rng.gen_range(0.3..1.0), s.clone())).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(MORE);
        let more = shuffled(found.into_iter().map(|(_, s)| s).collect(), self.songs.last());
        self.songs.extend(more);
    }

    /// Takes a song out that isn't playing.
    pub fn remove(&mut self, i: usize) {
        if i != self.pos && i < self.songs.len() {
            self.songs.remove(i);
            if i < self.pos {
                self.pos -= 1;
            }
        }
    }

    /// Moves a song that isn't playing to another place.
    pub fn move_to(&mut self, from: usize, to: usize) {
        if from != self.pos && from < self.songs.len() && to < self.songs.len() {
            let playing = self.current().cloned();
            let song = self.songs.remove(from);
            self.songs.insert(to, song);
            // (The same song can be in there twice: it is found by its place.)
            self.pos = match playing {
                Some(p) if Arc::ptr_eq(&p, &self.songs[self.pos]) => self.pos,
                _ if from < self.pos => self.pos - 1,
                _ => self.pos + 1,
            };
        }
    }

    /// Only the songs up to the playing one stay.
    pub fn clear_rest(&mut self) {
        self.songs.truncate(self.pos + 1);
        self.unshuffled = None;
    }

    /// Takes out songs that are gone from the library.
    pub fn forget(&mut self, gone: impl Fn(&SongRef) -> bool) {
        let before = self.songs[..self.pos.min(self.songs.len())].iter().filter(|s| gone(s)).count();
        self.songs.retain(|s| !gone(s));
        self.unshuffled.iter_mut().for_each(|q| q.retain(|s| !gone(s)));
        self.pos = self.pos.saturating_sub(before);
    }

    /// Songs keep their place, with new names.
    pub fn renew(&mut self, find: impl Fn(&Path) -> Option<SongRef>) {
        for song in self.songs.iter_mut().chain(self.unshuffled.iter_mut().flatten()) {
            if let Some(new) = find(song.path()) {
                *song = new;
            }
        }
    }

    // ── From one start to the next ───────────────────────────────────────────

    pub fn save(&self) {
        self.songs.iter().for_each(crate::stream::note);
        let paths = |songs: &[SongRef]| songs.iter().map(|s| s.path().to_path_buf()).collect();
        let kept = Kept { songs: paths(&self.songs), unshuffled: self.unshuffled.as_deref().map(paths), shuffle: self.shuffle, repeat: self.repeat };
        if let Ok(text) = serde_json::to_string(&kept) {
            crate::persist::write_later(file(), text);
        }
        self.save_place(Duration::ZERO);
    }

    /// Where in the queue and the song it is.
    pub fn save_place(&self, at: Duration) {
        crate::persist::write_later(place_file(), format!("[{}, {}]", self.pos, at.as_millis()));
    }

    /// The queue as it was left, and the moment in its song.
    pub fn load(&mut self, find: impl Fn(&Path) -> Option<SongRef>) -> Option<Duration> {
        let kept: Kept = crate::persist::read_file(&file(), |t| serde_json::from_str(t).ok())?;
        let (pos, ms): (usize, u64) = serde_json::from_str(&std::fs::read_to_string(place_file()).ok()?).ok()?;
        let playing = find(kept.songs.get(pos)?)?;
        // Songs that were deleted meanwhile drop out.
        self.pos = kept.songs[..pos].iter().filter(|p| find(p).is_some()).count();
        self.songs = kept.songs.iter().filter_map(|p| find(p)).collect();
        self.unshuffled = kept.unshuffled.map(|u| u.iter().filter_map(|p| find(p)).collect());
        (self.shuffle, self.repeat) = (kept.shuffle, kept.repeat);
        debug_assert_eq!(self.current().map(|s| s.path()), Some(playing.path()));
        Some(Duration::from_millis(ms))
    }
}

#[derive(Serialize, Deserialize)]
struct Kept {
    songs: Vec<PathBuf>,
    unshuffled: Option<Vec<PathBuf>>,
    shuffle: bool,
    repeat: Repeat,
}

fn file() -> PathBuf {
    crate::system::config_dir().join("queue.json")
}

fn place_file() -> PathBuf {
    crate::system::config_dir().join("place.json")
}

/// Whether `next` comes right after `now` on their album: the two belong
/// together, and don't fade into each other.
fn follows(now: &Song, next: &Song) -> bool {
    let place = |s: &Song| (s.track.disc_number, s.track.track_number);
    let after = place(now).1.map(|n| n + 1);
    now.path() == next.path() || !now.album.is_empty() && same_name(&now.album, &next.album) && after.is_some() && place(next) == (place(now).0, after)
}

// ── Songs that aren't to be played ───────────────────────────────────────────

/// Whether a song, or its artist, isn't to be played unless it is picked.
pub fn is_unwanted(song: &Song) -> bool {
    crate::persist::get(|db| db.unwanted.contains(song.path()) || db.unwanted_artists.contains(&song.artist.to_lowercase()))
}

pub fn is_unwanted_artist(name: &str) -> bool {
    crate::persist::get(|db| db.unwanted_artists.contains(&name.to_lowercase()))
}

/// Marks songs, or all of an artist's; or takes the marks away.
pub fn set_unwanted(songs: &[PathBuf], artist: Option<&str>, on: bool) {
    crate::persist::write(|db| {
        for p in songs {
            if on { db.unwanted.insert(p.clone()) } else { db.unwanted.remove(p) };
        }
        if let Some(a) = artist.map(str::to_lowercase) {
            if on { db.unwanted_artists.insert(a) } else { db.unwanted_artists.remove(&a) };
        }
    });
}

// ── Shuffling ─────────────────────────────────────────────────────────────────

fn shuffled(mut songs: Vec<SongRef>, after: Option<&SongRef>) -> Vec<SongRef> {
    let mut rng = rand::thread_rng();
    if crate::config::get().shuffle_style == "random" {
        songs.shuffle(&mut rng);
        return songs;
    }
    let heard: HashMap<PathBuf, usize> = crate::persist::get(|db| db.recently_played.iter().enumerate().map(|(i, (p, _))| (p.clone(), i)).collect());
    fair(songs, after, |p| heard.get(p).copied(), &mut rng)
}

/// An order that feels random. (Pure chance puts an artist three times in a
/// row, and starts with yesterday's songs again.) Every artist's songs are
/// spread over the whole, and what was heard last comes in the second half.
/// `heard`: 0 for the song heard last, 1 for the one before, …
fn fair(songs: Vec<SongRef>, after: Option<&SongRef>, heard: impl Fn(&Path) -> Option<usize>, rng: &mut impl Rng) -> Vec<SongRef> {
    let mut lately: Vec<(usize, usize)> = songs.iter().enumerate().filter_map(|(i, s)| Some((heard(s.path())?, i))).collect();
    lately.sort_unstable();
    lately.truncate(songs.len() / 2);
    let is_late: std::collections::HashSet<usize> = lately.into_iter().map(|(_, i)| i).collect();
    let (mut late, mut first) = (Vec::new(), Vec::new());
    for (i, song) in songs.into_iter().enumerate() {
        if is_late.contains(&i) { late.push(song) } else { first.push(song) }
    }
    let head = after.is_some() as usize;
    let mut order: Vec<(String, SongRef)> =
        after.into_iter().cloned().chain(spread(first, rng)).chain(spread(late, rng)).map(|s| (s.artist.to_lowercase(), s)).collect();
    // Where two of an artist still meet, a later song of another comes
    // between, or the second one moves to the nearest place before.
    for i in 1..order.len() {
        let artist = order[i].0.clone();
        if order[i - 1].0 != artist {
            continue;
        }
        if let Some(j) = (i + 1..order.len()).find(|j| order[*j].0 != artist) {
            let other = order.remove(j);
            order.insert(i, other);
        } else if let Some(j) = (head..i).rev().find(|&j| (j == 0 || order[j - 1].0 != artist) && order[j].0 != artist) {
            let this = order.remove(i);
            order.insert(j, this);
        }
    }
    order.into_iter().skip(head).map(|(_, s)| s).collect()
}

/// Each artist's songs at even distances, from a random start.
fn spread(songs: Vec<SongRef>, rng: &mut impl Rng) -> Vec<SongRef> {
    let mut by_artist: HashMap<String, Vec<SongRef>> = HashMap::new();
    for song in songs {
        by_artist.entry(song.artist.to_lowercase()).or_default().push(song);
    }
    let mut placed: Vec<(f64, SongRef)> = Vec::new();
    for mut group in by_artist.into_values() {
        group.shuffle(rng);
        let gap = 1.0 / group.len() as f64;
        let start = rng.gen_range(0.0..gap);
        placed.extend(group.into_iter().enumerate().map(|(i, s)| (start + gap * (i as f64 + rng.gen_range(-0.25..0.25)), s)));
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    placed.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn song(path: &str, title: &str, artist: &str) -> SongRef {
        let track = crate::library::models::Track {
            id: 0,
            path: path.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            track_number: None,
            disc_number: None,
            duration: Duration::from_secs(200),
            genre: String::new(),
            year: None,
            play_count: 0,
            liked: false,
            date_played: None,
            yt_id: None,
        };
        Arc::new(Song { title: track.title.clone(), artist: track.artist.clone(), album: String::new(), genre: String::new(), album_art: String::new(), ask: None, track })
    }

    fn songs(artists: &[(&str, usize)]) -> Vec<SongRef> {
        artists.iter().flat_map(|(a, n)| (0..*n).map(move |i| song(&format!("/{a}/{i}"), &format!("{i}"), a))).collect()
    }

    fn paths(q: &Queue) -> Vec<String> {
        q.songs.iter().map(|s| s.path().display().to_string()).collect()
    }

    #[test]
    fn a_fair_order_has_every_song_once_and_keeps_artists_apart() {
        let mut rng = rand::thread_rng();
        for _ in 0..200 {
            let all = songs(&[("a", 10), ("b", 6), ("c", 4), ("d", 1), ("e", 1)]);
            let order = fair(all.clone(), None, |_| None, &mut rng);
            let mut seen: Vec<_> = order.iter().map(|s| s.path().to_path_buf()).collect();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), all.len());
            assert!(order.windows(2).all(|w| w[0].artist != w[1].artist), "{:?}", order.iter().map(|s| s.artist.clone()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn what_was_heard_lately_comes_later() {
        let all = songs(&[("a", 10), ("b", 10)]);
        // Ten were heard yesterday: all come after the ten that weren't.
        let heard = |p: &Path| p.to_str().unwrap()[3..].parse::<usize>().ok().filter(|n| *n < 5);
        let order = fair(all, None, heard, &mut rand::thread_rng());
        let late = order.iter().take(8).filter(|s| heard(s.path()).is_some()).count();
        assert!(late <= 1, "{late} of the first eight");
        // It begins differently each time.
        let firsts: std::collections::HashSet<_> =
            (0..60).map(|_| fair(songs(&[("a", 10), ("b", 10)]), None, heard, &mut rand::thread_rng())[0].path().to_path_buf()).collect();
        assert!(firsts.len() > 5);
    }

    #[test]
    fn the_queue_goes_on_repeats_and_ends() {
        let mut q = Queue { songs: songs(&[("a", 3)]), ..Default::default() };
        assert_eq!((q.after(true), q.before()), (Some(1), Some(2)));
        q.go_to(2);
        assert_eq!((q.after(true), q.after(false)), (None, Some(0)), "ends by itself, but Next goes round");
        q.repeat = Repeat::All;
        assert_eq!(q.after(true), Some(0));
        q.repeat = Repeat::One;
        assert_eq!((q.after(true), q.after(false)), (Some(2), Some(0)));
        assert_eq!(Queue::default().after(false), None);
    }

    #[test]
    fn a_shuffled_queue_that_repeats_gets_a_new_order_each_round() {
        let mut q = Queue { shuffle: true, repeat: Repeat::All, ..Default::default() };
        q.fill(songs(&[("a", 12), ("b", 12)]), None);
        let first = paths(&q);
        q.go_to(23);
        assert_eq!((q.pos, q.songs.len()), (0, 24));
        assert_eq!(paths(&q)[0], first[23], "the last song goes on playing");
        assert_ne!(paths(&q)[1..], first[..23]);
    }

    #[test]
    fn shuffling_keeps_the_playing_song_and_can_be_undone() {
        let mut q = Queue::default();
        q.fill(songs(&[("a", 5), ("b", 5)]), Some(Path::new("/a/3")));
        assert_eq!(q.pos, 3);
        let order = paths(&q);
        q.set_shuffle(true);
        assert_eq!((q.pos, paths(&q)[0].as_str()), (0, "/a/3"));
        q.add(vec![song("/new", "", "c")]);
        q.set_shuffle(false);
        assert_eq!((q.pos, paths(&q)[..10].to_vec(), paths(&q)[10].as_str()), (3, order, "/new"));
    }

    #[test]
    fn the_music_goes_on_with_songs_that_go_with_it() {
        let library = songs(&[("a", 12), ("b", 40)]);
        let mut q = Queue { songs: library[..2].to_vec(), pos: 1, ..Default::default() };
        q.add_more(&library, |s| s.path() == Path::new("/a/5"));
        assert_eq!(q.songs.len(), 12);
        assert!(q.songs[2..].iter().all(|s| s.path() != Path::new("/a/5") && s.path() != Path::new("/a/0")));
        assert!(q.songs[2..].iter().filter(|s| s.artist == "a").count() >= 6, "mostly the same artist");
        // Nothing else there: it ends.
        let mut q = Queue { songs: library[..1].to_vec(), ..Default::default() };
        q.add_more(&library[..1], |_| false);
        assert_eq!(q.after(true), None);
    }

    #[test]
    fn the_engine_hears_of_the_next_song_once() {
        let of = |n: u32| {
            let mut s = Song::clone(&song(&format!("/{n}"), "", "a"));
            s.album = "One".into();
            s.track.track_number = Some(n);
            Arc::new(s)
        };
        let mut q = Queue { songs: vec![of(1), of(2), of(5), of(1)], ..Default::default() };
        let told = |q: &mut Queue| q.news(false).map(|c| if let AudioCommand::Next { path, joined } = c { (path.map(|p| p.display().to_string()), joined) } else { panic!() });
        assert_eq!(told(&mut q), Some((Some("/2".into()), true)));
        assert_eq!(told(&mut q), None);
        q.go_to(1);
        assert_eq!(told(&mut q), Some((Some("/5".into()), false)), "a song is missing between them");
        assert!(matches!(q.news(true), Some(AudioCommand::Next { path: None, .. })));
        q.repeat = Repeat::One;
        assert_eq!(told(&mut q), Some((Some("/2".into()), true)));
        q.repeat = Repeat::Off;
        q.go_to(3);
        assert_eq!(told(&mut q), None, "nothing follows, and it wasn't told of anything");
    }

    #[test]
    fn songs_can_be_moved_and_taken_out_around_the_playing_one() {
        let mut q = Queue { songs: songs(&[("a", 6)]), pos: 2, ..Default::default() };
        let playing = |q: &Queue| q.current().unwrap().path().display().to_string();
        for (from, to) in [(5, 0), (0, 5), (1, 4), (4, 1), (3, 5), (0, 1)] {
            q.move_to(from, to);
            assert_eq!(playing(&q), "/a/2", "moving {from} to {to}");
        }
        q.remove(0);
        assert_eq!((playing(&q).as_str(), q.songs.len()), ("/a/2", 5));
        q.remove(q.pos);
        assert_eq!(q.songs.len(), 5, "not the playing one");
        q.forget(|s| s.path() != Path::new("/a/2"));
        assert_eq!((q.pos, q.songs.len()), (0, 1));
    }

    #[test]
    fn songs_that_are_here_are_found_among_those_that_are_not() {
        let guest = |id: &str| song(&crate::system::cache_dir().join(format!("stream/{id}/song.m4a")).display().to_string(), id, "A");
        let mut q = Queue::default();
        q.fill(vec![guest("no-video-01"), guest("no-video-02"), song("/music/one.opus", "One", "A"), guest("no-video-03")], None);
        assert_eq!(q.next_here(), Some(2));
        q.go_to(2);
        assert_eq!(q.next_here(), None);
    }
}

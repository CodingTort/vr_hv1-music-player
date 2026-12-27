//! What was listened to and when: a line per song in a file of its own, and
//! the figures of "Your listening" that come out of it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::queue::SongRef;

/// One listen. The names are kept too: a song may be deleted or renamed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    /// When it began, in seconds since 1970.
    #[serde(rename = "t")]
    pub at: i64,
    /// How long it was heard, in seconds.
    #[serde(rename = "s")]
    pub secs: u32,
    #[serde(rename = "p")]
    pub path: PathBuf,
    #[serde(rename = "n")]
    pub title: String,
    #[serde(rename = "a")]
    pub artist: String,
    #[serde(rename = "l", default, skip_serializing_if = "String::is_empty")]
    pub album: String,
}

fn file() -> PathBuf {
    crate::system::config_dir().join("history.jsonl")
}

/// All of them, oldest first. Read once.
fn all() -> &'static Mutex<Vec<Listen>> {
    static ALL: OnceLock<Mutex<Vec<Listen>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let text = std::fs::read_to_string(file()).unwrap_or_default();
        // (A line cut short by a power cut costs only itself.)
        Mutex::new(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
    })
}

fn keep(listen: Listen) {
    if !crate::config::get().keep_history {
        return;
    }
    use std::io::Write;
    // (Read before it is written: it would count twice.)
    let mut known = all().lock().unwrap();
    if let Ok(line) = serde_json::to_string(&listen) {
        let _ = std::fs::create_dir_all(crate::system::config_dir());
        // The line break comes first: it also ends a line that was cut short.
        let written = std::fs::OpenOptions::new().create(true).append(true).open(file()).and_then(|mut f| f.write_all(format!("\n{line}").as_bytes()));
        if let Err(e) = written {
            eprintln!("lavanda: could not write the listening history: {e}");
        }
    }
    known.push(listen);
}

/// Something was heard elsewhere: on the phone.
pub fn add(song: &SongRef, at: i64, secs: u32) {
    keep(Listen { at, secs, path: song.path().to_path_buf(), title: song.title.clone(), artist: song.artist.clone(), album: song.album.clone() });
}

// ── The playing song ─────────────────────────────────────────────────────────

pub fn every() -> Vec<Listen> {
    all().lock().unwrap().clone()
}

/// From a backup.
#[allow(dead_code)] // only the window has backups
pub fn replace(listens: Vec<Listen>) {
    let text: String = listens.iter().filter_map(|l| serde_json::to_string(l).ok()).map(|l| l + "\n").collect();
    if let Err(e) = crate::persist::write_atomic(&file(), &text) {
        eprintln!("lavanda: could not write the listening history: {e}");
    }
    *all().lock().unwrap() = listens;
}

/// How much of the playing song has been heard.
#[derive(Default)]
pub struct Listening {
    song: Option<SongRef>,
    began: i64,
    heard: Duration,
    /// Since when it has been playing without a break.
    since: Option<Instant>,
    counted: bool,
}

impl Listening {
    /// Another song begins; the last one goes into the history.
    pub fn begin(&mut self, song: &SongRef, playing: bool) {
        self.end();
        *self = Listening { song: Some(song.clone()), began: Local::now().timestamp(), since: playing.then(Instant::now), ..Default::default() };
    }

    pub fn set_playing(&mut self, playing: bool) {
        if let Some(since) = self.since.take() {
            self.heard += since.elapsed();
        }
        self.since = playing.then(Instant::now);
    }

    fn heard(&self) -> Duration {
        self.heard + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }

    /// Whether this counts as having heard the song: half a minute, or half
    /// of a short one.
    fn counts(&self) -> bool {
        let Some(song) = &self.song else { return false };
        let enough = match song.track.duration / 2 {
            Duration::ZERO => Duration::from_secs(30),
            half => half.min(Duration::from_secs(30)),
        };
        self.heard() >= enough
    }

    /// The song, the first time it is asked after enough of it was heard.
    pub fn just_counted(&mut self) -> Option<SongRef> {
        if self.counted || !self.counts() {
            return None;
        }
        self.counted = true;
        self.song.clone()
    }

    /// Nothing plays any more.
    pub fn end(&mut self) {
        if let Some(song) = self.song.as_ref().filter(|_| self.counts()) {
            add(song, self.began, self.heard().as_secs() as u32);
        }
        *self = Listening::default();
    }
}

// ── The figures ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Period {
    Week,
    Month,
    Year,
    All,
}

impl Period {
    pub const ALL: [(Period, &str); 4] = [(Period::Week, "Last 7 days"), (Period::Month, "Last 30 days"), (Period::Year, "This year"), (Period::All, "All time")];

    fn first_day(self, today: NaiveDate) -> NaiveDate {
        match self {
            Period::Week => today - Days::new(6),
            Period::Month => today - Days::new(29),
            Period::Year => NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap_or(today),
            Period::All => NaiveDate::MIN,
        }
    }
}

/// Something with how often and how long it was heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Top {
    pub name: String,
    /// The artist, for songs and albums.
    pub by: String,
    pub plays: u32,
    pub secs: u64,
    /// One of its songs, for a picture.
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    pub secs: u64,
    pub plays: u32,
    pub songs: Vec<Top>,
    pub artists: Vec<Top>,
    pub albums: Vec<Top>,
    /// Different songs and artists.
    pub different: (usize, usize),
    /// Seconds in each hour of the day.
    pub hours: [u64; 24],
    /// Seconds in each part of the period: days, or months.
    pub over_time: Vec<(String, u64)>,
    /// Days in a row with music, up to today or yesterday; and the longest.
    pub streak: (u32, u32),
    /// Songs heard for the first time in this period.
    pub new_songs: usize,
    /// The same period before this one, in seconds.
    pub before: Option<u64>,
}

/// The figures of a period. What is in the library goes by the names it has
/// there now, whatever it was called when it was heard.
pub fn figures(period: Period, library: &[SongRef]) -> Figures {
    let by_path: HashMap<&Path, &SongRef> = library.iter().map(|s| (s.path(), s)).collect();
    let by_id: HashMap<&str, &SongRef> = library.iter().filter_map(|s| Some((s.track.yt_id.as_deref()?, s))).collect();
    let mut all = every();
    for l in &mut all {
        if let Some(s) = by_path.get(l.path.as_path()).or_else(|| by_id.get(crate::stream::id_of(&l.path)?)) {
            (l.path, l.title, l.artist, l.album) = (s.path().to_path_buf(), s.title.clone(), s.artist.clone(), s.album.clone());
        }
    }
    count(&all, period, Local::now())
}

fn local(at: i64) -> DateTime<Local> {
    Local.timestamp_opt(at, 0).earliest().unwrap_or_default()
}

fn count(all: &[Listen], period: Period, now: DateTime<Local>) -> Figures {
    let today = now.date_naive();
    let first = period.first_day(today);
    let day = |l: &Listen| local(l.at).date_naive();
    let mut f = Figures::default();
    let (mut songs, mut artists, mut albums) = (HashMap::new(), HashMap::new(), HashMap::new());
    let add = |tops: &mut HashMap<(String, String), Top>, l: &Listen, name: &str, by: &str| {
        let top = tops.entry((name.to_lowercase(), by.to_lowercase())).or_insert_with(|| Top { name: name.into(), by: by.into(), plays: 0, secs: 0, path: l.path.clone() });
        top.plays += 1;
        top.secs += l.secs as u64;
    };
    let mut days = BTreeSet::new();
    let mut known = BTreeSet::new();
    let mut parts: BTreeMap<(i32, u32, u32), u64> = BTreeMap::new();
    for l in all {
        let on = day(l);
        days.insert(on);
        let is_new = known.insert((l.title.to_lowercase(), l.artist.to_lowercase()));
        if on < first || on > today {
            continue;
        }
        f.secs += l.secs as u64;
        f.plays += 1;
        f.new_songs += is_new as usize;
        f.hours[local(l.at).hour() as usize] += l.secs as u64;
        add(&mut songs, l, &l.title, &l.artist);
        add(&mut artists, l, &l.artist, "");
        if !l.album.is_empty() {
            add(&mut albums, l, &l.album, &l.artist);
        }
        let part = if matches!(period, Period::Year | Period::All) { (on.year(), on.month(), 0) } else { (on.year(), on.month(), on.day()) };
        *parts.entry(part).or_default() += l.secs as u64;
    }
    f.different = (songs.len(), artists.len());
    let ranked = |tops: HashMap<_, Top>| {
        let mut tops: Vec<Top> = tops.into_values().collect();
        tops.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.secs.cmp(&a.secs)).then(a.name.cmp(&b.name)));
        tops
    };
    (f.songs, f.artists, f.albums) = (ranked(songs), ranked(artists), ranked(albums));

    // Days and months without music are shown as well.
    let name = |d: NaiveDate, form: &str| d.format(form).to_string();
    f.over_time = match period {
        Period::Week | Period::Month => (0..=(today - first).num_days() as u64)
            .map(|i| first + Days::new(i))
            .map(|d| (name(d, if period == Period::Week { "%a" } else { "%-d %b" }), parts.get(&(d.year(), d.month(), d.day())).copied().unwrap_or(0)))
            .collect(),
        Period::Year | Period::All => {
            let start = if period == Period::Year { Some((today.year(), 1)) } else { parts.keys().next().map(|(y, m, _)| (*y, *m)) };
            let (mut y, mut m) = start.unwrap_or((today.year(), today.month()));
            let mut months = Vec::new();
            while (y, m) <= (today.year(), today.month()) {
                let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(today);
                months.push((name(first, if period == Period::Year { "%b" } else { "%b %y" }), parts.get(&(y, m, 0)).copied().unwrap_or(0)));
                (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            }
            months
        }
    };

    let (mut run, mut last): (u32, Option<NaiveDate>) = (0, None);
    for d in days {
        run = if last.is_some_and(|l| l + Days::new(1) == d) { run + 1 } else { 1 };
        f.streak.1 = f.streak.1.max(run);
        last = Some(d);
    }
    if last.is_some_and(|l| l + Days::new(1) >= today) {
        f.streak.0 = run;
    }
    if let Period::Week | Period::Month = period {
        let length = (today - first).num_days() as u64 + 1;
        let range = first - Days::new(length)..first;
        let secs: u64 = all.iter().filter(|l| range.contains(&day(l))).map(|l| l.secs as u64).sum();
        f.before = (secs > 0).then_some(secs);
    }
    f
}

pub fn is_empty() -> bool {
    all().lock().unwrap().is_empty()
}

/// The day the history begins.
pub fn since() -> Option<String> {
    all().lock().unwrap().first().map(|l| local(l.at).format("%-d %B %Y").to_string())
}

pub fn forget() {
    all().lock().unwrap().clear();
    let _ = std::fs::remove_file(file());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::models::Song;

    fn at(day: &str, hour: u32, secs: u32, title: &str, artist: &str) -> Listen {
        let day: NaiveDate = day.parse().unwrap();
        let at = Local.from_local_datetime(&day.and_hms_opt(hour, 0, 0).unwrap()).earliest().unwrap().timestamp();
        Listen { at, secs, path: format!("/{title}").into(), title: title.into(), artist: artist.into(), album: if artist == "A" { "One".into() } else { String::new() } }
    }

    fn now() -> DateTime<Local> {
        Local.from_local_datetime(&"2026-12-26T22:00:00".parse().unwrap()).earliest().unwrap()
    }

    #[test]
    fn counts_songs_artists_hours_and_days() {
        let all = [
            at("2025-12-30", 9, 100, "old", "Z"),
            at("2026-12-10", 9, 200, "x", "A"),
            at("2026-12-16", 9, 50, "x", "A"),
            at("2026-12-24", 21, 60, "x", "A"),
            at("2026-12-25", 21, 60, "X", "a"),
            at("2026-12-25", 22, 90, "y", "B"),
            at("2026-12-26", 21, 30, "z", "A"),
        ];
        let f = count(&all, Period::Week, now());
        assert_eq!((f.secs, f.plays, f.different, f.new_songs), (240, 4, (3, 2), 2));
        assert_eq!(f.songs.iter().map(|t| (t.name.as_str(), t.plays)).collect::<Vec<_>>(), [("x", 2), ("y", 1), ("z", 1)]);
        assert_eq!((f.artists[0].name.as_str(), f.artists[0].plays, f.albums.len()), ("A", 3, 1));
        assert_eq!((f.hours[21], f.hours[22], f.hours[9]), (150, 90, 0));
        assert_eq!(f.over_time.len(), 7);
        assert_eq!(f.over_time.last().unwrap(), &("Sat".to_string(), 30));
        assert_eq!((f.streak, f.before), ((3, 3), Some(50)));
        let f = count(&all, Period::Month, now());
        assert_eq!((f.secs, f.over_time.len(), f.before), (490, 30, None));
        let f = count(&all, Period::Year, now());
        assert_eq!((f.plays, f.over_time.len(), f.over_time[11].1), (6, 12, 490));
        let f = count(&all, Period::All, now());
        assert_eq!((f.plays, f.over_time.len(), f.over_time[0].0.as_str()), (7, 13, "Dec 25"));
        // Nothing at all.
        let f = count(&[], Period::Week, now());
        assert_eq!((f.plays, f.over_time.len(), f.streak), (0, 7, (0, 0)));
        assert_eq!(count(&[], Period::All, now()).over_time.len(), 1);
        // The row of days is over when a day was left out.
        assert_eq!(count(&all[..3], Period::All, now()).streak, (0, 1));
    }

    #[test]
    fn a_song_counts_after_half_a_minute_of_listening() {
        let song = crate::queue::tests::song("/a", "a", "b");
        let ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs));
        let mut l = Listening { song: Some(song.clone()), since: ago(29), ..Default::default() };
        assert!(l.just_counted().is_none());
        // Time while paused isn't listening.
        l.set_playing(false);
        assert!(l.just_counted().is_none() && l.heard() >= Duration::from_secs(29));
        l.set_playing(true);
        l.since = ago(2);
        assert!(l.just_counted().is_some());
        assert!(l.just_counted().is_none(), "once only");
        // Half of a short one.
        let mut short = Song::clone(&song);
        short.track.duration = Duration::from_secs(20);
        let l = Listening { song: Some(std::sync::Arc::new(short)), since: ago(11), ..Default::default() };
        assert!(l.counts());
    }

}

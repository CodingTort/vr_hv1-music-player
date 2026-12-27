//! Mixes that make themselves from the library: what is on repeat, what was
//! forgotten, and songs that go with an artist or a genre. They change from
//! day to day, but not during one.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use chrono::{DateTime, Datelike, Local, Timelike};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::history::Listen;
use crate::queue::SongRef;

/// With fewer songs it isn't a mix.
const LEAST: usize = 6;
const MOST: usize = 40;

#[derive(Debug, Clone)]
pub struct Mix {
    pub name: String,
    pub songs: Vec<SongRef>,
}

impl Mix {
    /// Who is in it: "Ado, YOASOBI and others".
    pub fn who(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        for s in &self.songs {
            if !s.artist.is_empty() && !names.contains(&s.artist.as_str()) {
                names.push(&s.artist);
            }
        }
        let more = if names.len() > 2 { " and others" } else { "" };
        names.truncate(2);
        names.join(", ") + more
    }
}

/// What the songs are chosen by.
#[derive(Default)]
struct Known {
    plays: HashMap<PathBuf, u32>,
    liked: HashSet<PathBuf>,
    /// How often each was heard in the last four weeks.
    lately: HashMap<PathBuf, u32>,
}

/// Today's.
pub fn of(library: &[SongRef]) -> Vec<Mix> {
    let now = Local::now();
    let (plays, liked, recent) = crate::persist::get(|db| (db.play_counts.clone(), db.favorites.clone(), db.recently_played.clone()));
    let known = Known::until_today(now, plays, liked, recent, crate::history::every());
    let songs: Vec<SongRef> = library.iter().filter(|s| !crate::queue::is_unwanted(s)).cloned().collect();
    make(&one_of_each(&songs, &known), &known, now.date_naive().num_days_from_ce())
}

impl Known {
    /// What is heard today counts from tomorrow on: the mixes stay as they
    /// are while one listens to them.
    fn until_today(now: DateTime<Local>, mut plays: HashMap<PathBuf, u32>, liked: HashSet<PathBuf>, recent: Vec<(PathBuf, String)>, history: Vec<Listen>) -> Self {
        let midnight = now.timestamp() - now.num_seconds_from_midnight() as i64;
        let today = now.format("%Y-%m-%d").to_string();
        // (The history may have begun only after some of them were played.)
        let mut lately: HashMap<PathBuf, u32> = recent.into_iter().filter(|(_, at)| !at.starts_with(&today)).map(|(path, _)| (path, 0)).collect();
        for l in history {
            if l.at >= midnight {
                if let Some(n) = plays.get_mut(&l.path) {
                    *n = n.saturating_sub(1);
                }
            } else if l.at >= midnight - 28 * 24 * 60 * 60 {
                *lately.entry(l.path).or_default() += 1;
            }
        }
        Known { plays, liked, lately }
    }
}

/// A song that is there in two files only once: the file that is played more.
fn one_of_each(library: &[SongRef], known: &Known) -> Vec<SongRef> {
    let plays = |s: &SongRef| known.plays.get(s.path()).copied().unwrap_or(0);
    let name = |s: &SongRef| (crate::playlist_io::plain_title(&s.title), s.artist.to_lowercase());
    let mut best: HashMap<(String, String), &SongRef> = HashMap::new();
    for s in library {
        let one = best.entry(name(s)).or_insert(s);
        if plays(s) > plays(one) {
            *one = s;
        }
    }
    let best: HashSet<&std::path::Path> = best.into_values().map(|s| s.path()).collect();
    library.iter().filter(|s| best.contains(s.path())).cloned().collect()
}

fn make(library: &[SongRef], known: &Known, day: i32) -> Vec<Mix> {
    let plays = |s: &SongRef| known.plays.get(s.path()).copied().unwrap_or(0);
    let liked = |s: &SongRef| known.liked.contains(s.path());
    let mut rng = StdRng::seed_from_u64(day as u64);
    let mut mixes = Vec::new();
    let mut add = |name: String, songs: Vec<SongRef>| {
        if songs.len() >= LEAST {
            mixes.push(Mix { name, songs });
        }
    };

    let heard = |s: &SongRef| known.lately.get(s.path()).copied().unwrap_or(0);
    let mut often: Vec<SongRef> = library.iter().filter(|s| heard(s) >= 3).cloned().collect();
    often.sort_by_key(|s| Reverse(heard(s)));
    often.truncate(MOST);
    add("On repeat".into(), often);

    // Artists and genres in the order of how much they are played.
    let ranked = |name_of: fn(&SongRef) -> &str| {
        let mut all: HashMap<String, (String, u32, u32)> = HashMap::new();
        for s in library.iter().filter(|s| !name_of(s).trim().is_empty()) {
            let one = all.entry(name_of(s).to_lowercase()).or_insert_with(|| (name_of(s).into(), 0, 0));
            one.1 += 1;
            one.2 += plays(s) + 5 * liked(s) as u32;
        }
        let mut all: Vec<(String, u32, u32)> = all.into_values().collect();
        all.sort_by(|a, b| (b.2, b.1, &a.0).cmp(&(a.2, a.1, &b.0)));
        all.into_iter().map(|(name, ..)| name).collect::<Vec<_>>()
    };
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    // What is liked and played comes more often, but not only that.
    let mut pick = |from: Vec<&SongRef>, n: usize| {
        let mut all: Vec<(f64, &SongRef)> = from.into_iter().map(|s| (rng.gen_range(0.0f64..1.0).powf(1.0 / (1 + plays(s).min(8) + 4 * liked(s) as u32) as f64), s)).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().take(n).map(|(_, s)| s.clone()).collect::<Vec<_>>()
    };

    let unknown = crate::locale::get().unknown;
    let artists: Vec<String> = ranked(|s| &s.artist).into_iter().filter(|a| a != unknown).take(6).collect();
    let genres: Vec<String> = ranked(|s| &s.genre).into_iter().take(6).collect();
    // Two of the six each day.
    let today = |all: &[String]| -> Vec<String> {
        let first = day as usize * 2;
        (0..all.len().min(2)).map(|i| all[(first + i) % all.len()].clone()).collect()
    };
    for artist in today(&artists) {
        let own: Vec<&SongRef> = library.iter().filter(|s| same(&s.artist, &artist)).collect();
        let kinds: HashSet<&str> = own.iter().map(|s| s.genre.as_str()).filter(|g| !g.is_empty()).collect();
        let others: Vec<&SongRef> = library.iter().filter(|s| !same(&s.artist, &artist) && kinds.contains(s.genre.as_str())).collect();
        // Half of each, or at least a handful of the artist's.
        let others = pick(others, MOST / 2);
        let mut songs = pick(own, others.len().max(LEAST).min(MOST / 2));
        let (between, n) = (songs.len(), others.len());
        for (i, song) in others.into_iter().enumerate().rev() {
            songs.insert((i + 1) * between / (n + 1), song);
        }
        // (Without the others it is what the artist's page shows.)
        if n > 0 {
            add(format!("{artist} mix"), songs);
        }
    }
    let forgotten: Vec<&SongRef> = library.iter().filter(|s| (liked(s) || plays(s) >= 5) && !known.lately.contains_key(s.path())).collect();
    add("Forgotten favourites".into(), pick(forgotten, MOST));
    for genre in today(&genres) {
        let songs: Vec<&SongRef> = library.iter().filter(|s| same(&s.genre, &genre)).collect();
        // (Otherwise it is all of them, which the genre's page shows.)
        if songs.len() > 2 * LEAST {
            let n = (songs.len() * 2 / 3).min(MOST);
            add(format!("{genre} mix"), pick(songs, n));
        }
    }
    let unheard: Vec<&SongRef> = library.iter().filter(|s| plays(s) == 0 && !known.lately.contains_key(s.path())).collect();
    add("Not heard yet".into(), pick(unheard, MOST));
    let mut decades: HashMap<u32, Vec<&SongRef>> = HashMap::new();
    for s in library {
        if let Some(year) = s.track.year.filter(|y| (1900..2100).contains(y)) {
            decades.entry(year / 10 * 10).or_default().push(s);
        }
    }
    let mut decades: Vec<(u32, Vec<&SongRef>)> = decades.into_iter().filter(|(_, songs)| songs.len() > 2 * LEAST && songs.len() * 3 < library.len() * 2).collect();
    decades.sort_by_key(|d| d.0);
    if !decades.is_empty() {
        let (decade, songs) = decades.swap_remove(day as usize % decades.len());
        let n = (songs.len() * 2 / 3).min(MOST);
        add(format!("The {decade}s"), pick(songs, n));
    }
    mixes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::tests::song;

    #[test]
    fn mixes_are_made_of_what_is_there() {
        let library: Vec<SongRef> = (0..60)
            .map(|i| {
                let mut s = (*song(&format!("/{i}"), &format!("Song {i}"), ["Ado", "YOASOBI", "Eve", "Queen"][i % 4])).clone();
                s.genre = if i % 4 == 3 { "Rock" } else { "J-Pop" }.into();
                s.track.year = Some(if i < 20 { 1985 } else { 2021 });
                s.into()
            })
            .collect();
        let mut known = Known::default();
        for i in 0..60 {
            let path = PathBuf::from(format!("/{i}"));
            match i {
                0..=9 => _ = (known.plays.insert(path.clone(), 9), known.lately.insert(path, 4)),
                10..=19 => _ = known.plays.insert(path, 7),
                20..=29 => _ = known.liked.insert(path),
                _ => {}
            }
        }
        let mixes = make(&library, &known, 739_000);
        let of = |name: &str| mixes.iter().find(|m| m.name == name).map(|m| m.songs.iter().map(|s| s.path().to_string_lossy()[1..].parse::<usize>().unwrap()).collect::<Vec<_>>()).unwrap_or_default();
        assert_eq!(of("On repeat").len(), 10);
        let mut forgotten = of("Forgotten favourites");
        forgotten.sort();
        assert_eq!(forgotten, (10..30).collect::<Vec<_>>());
        assert!(!of("Not heard yet").is_empty() && of("Not heard yet").iter().all(|i| *i >= 20));
        assert!(mixes.iter().any(|m| m.name.starts_with("The ")));
        // Artists take turns in an artist's mix.
        let one = mixes.iter().find(|m| ["Ado mix", "YOASOBI mix", "Eve mix"].contains(&m.name.as_str())).unwrap();
        let own = |s: &SongRef| one.name.starts_with(&s.artist);
        assert!(one.songs.iter().any(|s| own(s)) && !one.songs.windows(4).any(|w| w.iter().all(|s| own(s))));
        for m in &mixes {
            let different: HashSet<_> = m.songs.iter().map(|s| s.path()).collect();
            assert!(m.songs.len() >= LEAST && m.songs.len() <= MOST && different.len() == m.songs.len(), "{}", m.name);
        }
        // The same all day, others the next.
        let names = |m: &[Mix]| m.iter().map(|m| (m.name.clone(), m.songs.iter().map(|s| s.path().to_path_buf()).collect::<Vec<_>>())).collect::<Vec<_>>();
        assert_eq!(names(&mixes), names(&make(&library, &known, 739_000)));
        assert_ne!(names(&mixes), names(&make(&library, &known, 739_001)));
        // Also while they are heard.
        let now = Local::now();
        let of_today = |history: Vec<Listen>, plays: u32, recent: Vec<(PathBuf, String)>| {
            let known = Known::until_today(now, HashMap::from([(PathBuf::from("/40"), plays)]), HashSet::new(), recent, history);
            names(&make(&library, &known, 739_000))
        };
        let listen = Listen { at: now.timestamp(), secs: 200, path: "/40".into(), title: String::new(), artist: String::new(), album: String::new() };
        let before = of_today(Vec::new(), 2, Vec::new());
        assert_eq!(before, of_today(vec![listen], 3, vec![("/40".into(), now.format("%Y-%m-%d %H:%M").to_string())]));
        // A song in two files is one, the one that is played.
        let twice = [song("/a", "Song 1", "Ado"), song("/b", "song 1!", "ado"), song("/c", "Song 1", "Queen")];
        let known = Known { plays: HashMap::from([(PathBuf::from("/b"), 1)]), ..Default::default() };
        assert_eq!(one_of_each(&twice, &known).iter().map(|s| s.path().to_string_lossy().into_owned()).collect::<Vec<_>>(), ["/b", "/c"]);
        // Nothing for a handful of songs.
        assert!(make(&library[..5], &Known::default(), 1).is_empty());
    }
}

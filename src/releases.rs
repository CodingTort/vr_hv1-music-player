//! What artists brought out, newest first: from Apple's public music
//! catalogue, which is sent the artist's name and a few of their songs. The
//! songs of a release come from YouTube Music.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::catalog::{self, fit, Entry};
use crate::lyrics::normalize;
use crate::queue::SongRef;
use crate::youtube::YtResult;

/// For so many days something is new.
const NEW: i64 = 60;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub id: u64,
    /// An album's name as the library has it, in Latin letters; a single is
    /// called like its song.
    pub name: String,
    /// The name in the other script, if there is one.
    also: String,
    pub artist: String,
    /// "Album", "EP" or "Single".
    pub kind: String,
    /// "2026-12-23"
    pub day: String,
    pub songs: u32,
    /// Link to its cover.
    pub art: String,
    /// Whose catalogue it is in.
    country: String,
}

impl Release {
    /// Out of what the catalogue says in English and, if that is another
    /// one, in its country's language.
    fn new(e: &Entry, local: Option<&Entry>, country: &str) -> Release {
        let kind = match &e.collection_name {
            n if n.ends_with(" - Single") => "Single",
            n if n.ends_with(" - EP") => "EP",
            _ => "Album",
        };
        let (mut name, mut also) = (e.album(), local.map(Entry::album).unwrap_or_default());
        if kind == "Single" && !also.is_empty() {
            std::mem::swap(&mut name, &mut also);
        }
        if also == name {
            also.clear();
        }
        let day = e.release_date.chars().take(10).collect();
        Release { id: e.collection_id, name, also, artist: e.artist_name.clone(), kind: kind.into(), day, songs: e.track_count, art: e.art(), country: country.into() }
    }

    /// Days since it came out; less than 0 if it is yet to come.
    fn age(&self) -> Option<i64> {
        Some((chrono::Local::now().date_naive() - self.date()?).num_days())
    }

    fn date(&self) -> Option<chrono::NaiveDate> {
        self.day.parse().ok()
    }

    pub fn is_out(&self) -> bool {
        self.age().is_none_or(|days| days >= 0)
    }

    /// "Today", "3 days ago", "12 November", "2024".
    pub fn when(&self) -> String {
        let (Some(age), Some(date)) = (self.age(), self.date()) else { return self.day.clone() };
        match age {
            0 => "Today".into(),
            1 => "Yesterday".into(),
            2..=13 => format!("{age} days ago"),
            ..0 => format!("Comes {}", date.format("%-d %B")),
            14..=300 => date.format("%-d %B").to_string(),
            _ => date.format("%Y").to_string(),
        }
    }

    pub fn full_date(&self) -> String {
        self.date().map_or_else(|| self.day.clone(), |d| d.format("%-d %B %Y").to_string())
    }

    /// Whether this can be its name.
    fn is_called(&self, name: &str) -> bool {
        let name = normalize(name);
        !name.is_empty() && [&self.name, &self.also].iter().any(|n| normalize(n) == name)
    }

    /// Whether the library has it: a single's song, or something of an album.
    pub fn is_in(&self, library: &[SongRef]) -> bool {
        library.iter().any(|s| fit(&s.artist, &self.artist) > 0 && self.is_called(if self.kind == "Single" { &s.title } else { &s.album }))
    }
}

// ── What there is ─────────────────────────────────────────────────────────────

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    /// The artists' numbers, whose catalogue they are in, and the day they
    /// were looked for. 0: not in any.
    artists: HashMap<String, (u64, String, u64)>,
    new: Vec<Release>,
    /// The day the new ones were asked for, and about whom.
    day: u64,
    about: HashSet<String>,
}

fn store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    static STORE: Mutex<Option<Store>> = Mutex::new(None);
    let mut store = STORE.lock().unwrap();
    f(store.get_or_insert_with(|| std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()))
}

fn file() -> std::path::PathBuf {
    crate::system::cache_dir().join("releases.json")
}

fn save() {
    if let Ok(text) = store(|s| serde_json::to_string(s)) {
        crate::persist::write_later(file(), text);
    }
}

async fn number(artist: &str, songs: &[SongRef], soon: bool) -> Result<Option<(u64, String)>, String> {
    let (key, today) = (normalize(artist), catalog::today());
    match store(|s| s.artists.get(&key).cloned()) {
        Some((id, country, _)) if id > 0 => return Ok(Some((id, country))),
        Some((_, _, day)) if !soon && today < day + 30 => return Ok(None),
        _ => {}
    }
    let found = catalog::artist(artist, songs, soon).await?;
    let (id, country) = found.unwrap_or((0, ""));
    store(|s| s.artists.insert(key, (id, country.into(), today)));
    save();
    Ok(found.map(|(id, country)| (id, country.into())))
}

/// The last `most` releases of each of these artists.
async fn releases(ids: &str, country: &str, most: &str, soon: bool) -> Result<Vec<Release>, String> {
    let all = catalog::get("lookup", &[("id", ids), ("entity", "album"), ("limit", most), ("sort", "recent"), ("country", country), ("lang", "en_us")], soon).await?;
    let all: Vec<Entry> = all.into_iter().filter(|e| e.collection_id > 0).collect();
    // Albums have their English names only; songs say what theirs is called
    // in the country itself.
    let mut local = Vec::new();
    if language(country) != "en_us" {
        for some in all.chunks(100) {
            let ids = some.iter().map(|e| e.collection_id.to_string()).collect::<Vec<_>>().join(",");
            let songs = catalog::get("lookup", &[("id", &ids), ("entity", "song"), ("limit", "1"), ("country", country), ("lang", language(country))], soon).await;
            local.extend(songs.unwrap_or_default().into_iter().filter(|e| e.track_id > 0));
        }
    }
    Ok(in_order(all.iter().map(|e| Release::new(e, local.iter().find(|l| l.collection_id == e.collection_id), country)).collect()))
}

/// Newest first, and each only once: some are there with and without the
/// words that aren't for everybody.
fn in_order(mut all: Vec<Release>) -> Vec<Release> {
    all.sort_by(|a, b| b.day.cmp(&a.day).then(b.songs.cmp(&a.songs)));
    let mut seen = HashSet::new();
    all.retain(|r| seen.insert((normalize(&r.artist), normalize(&r.name), r.songs)));
    all
}

/// The languages Apple has names in.
fn language(country: &str) -> &'static str {
    if country == "JP" { "ja_jp" } else { "en_us" }
}

/// All releases of an artist, of whom these songs are.
pub async fn of(artist: String, songs: Vec<SongRef>) -> Result<Vec<Release>, String> {
    let Some((id, country)) = number(&artist, &songs, true).await? else { return Ok(Vec::new()) };
    releases(&id.to_string(), &country, "200", true).await
}

/// What these artists brought out lately and the library doesn't have. Asks
/// once a day, and about new artists.
pub async fn new_ones(artists: Vec<(String, Vec<SongRef>)>, library: Vec<SongRef>) -> Vec<Release> {
    let today = catalog::today();
    let about: HashSet<String> = artists.iter().map(|(name, _)| normalize(name)).collect();
    if !store(|s| s.day == today && s.about.is_superset(&about)) {
        let mut ids: HashMap<String, Vec<String>> = HashMap::new();
        let mut all = true;
        for (name, songs) in &artists {
            match number(name, songs, false).await {
                Ok(Some((id, country))) => ids.entry(country).or_default().push(id.to_string()),
                Ok(None) => {}
                Err(_) => all = false,
            }
        }
        let mut new = Vec::new();
        for (country, ids) in ids {
            for some in ids.chunks(50) {
                match releases(&some.join(","), &country, "8", false).await {
                    Ok(found) => new.extend(found.into_iter().filter(|r| r.age().is_some_and(|days| days <= NEW))),
                    Err(_) => all = false,
                }
            }
        }
        // Without a connection those of last time are better than none, and
        // it is asked again at the next occasion.
        if all {
            store(|s| (s.new, s.day, s.about) = (in_order(new), today, about));
            save();
        }
    }
    // Not what they are only a guest on, and no more than a few of each.
    let mut by: HashMap<String, usize> = HashMap::new();
    let mut is_new = |r: &Release| {
        let theirs = artists.iter().any(|(name, _)| fit(name, &r.artist) > 0);
        theirs && r.is_out() && r.age().is_some_and(|days| days <= NEW) && !r.is_in(&library) && {
            let n = by.entry(normalize(&r.artist)).or_default();
            *n += 1;
            *n <= 3
        }
    };
    store(|s| s.new.iter().filter(|r| is_new(r)).cloned().collect())
}

// ── The songs of one ──────────────────────────────────────────────────────────

/// The songs of a release: those of the library, and of YouTube Music.
pub async fn songs(r: Release, library: Vec<SongRef>) -> Result<Vec<SongRef>, String> {
    let found = on_youtube(&r).await?;
    let known = |s: &SongRef| library.iter().find(|l| normalize(&l.title) == normalize(&s.title) && fit(&l.artist, &s.artist) > 0).cloned();
    Ok(crate::stream::songs(&found, &library).into_iter().map(|s| known(&s).unwrap_or(s)).collect())
}

pub async fn on_youtube(r: &Release) -> Result<Vec<YtResult>, String> {
    let id = r.id.to_string();
    let about = [("id", id.as_str()), ("entity", "song"), ("limit", "200"), ("country", &r.country), ("lang", language(&r.country))];
    let (tracks, found) = tokio::join!(catalog::get("lookup", &about, true), async {
        let mut found = crate::youtube::albums(&format!("{} {}", r.artist, r.name)).await?;
        if found.is_empty() && !r.also.is_empty() {
            found = crate::youtube::albums(&format!("{} {}", r.artist, r.also)).await?;
        }
        Ok::<_, String>(found)
    });
    let tracks: Vec<Entry> = tracks.unwrap_or_default().into_iter().filter(|e| e.track_id > 0).collect();
    let best = found?.into_iter().map(|(title, items)| (likeness(r, &tracks, &title, &items), items)).max_by(|a, b| a.0.total_cmp(&b.0));
    let mut items = match best {
        Some((like, items)) if like >= 2.0 => items,
        // A single may be there as a song only.
        _ if tracks.len() == 1 => {
            let found = crate::youtube::search(&format!("{} {}", r.artist, tracks[0].track_name), 8).await?;
            found.into_iter().filter(|i| fit(&r.artist, &i.uploader) > 0 && same_length(&tracks[0], i, 4.0)).take(1).collect()
        }
        _ => Vec::new(),
    };
    name(&mut items, &tracks, &r.artist);
    Ok(items)
}

fn seconds(item: &YtResult) -> Option<f64> {
    item.duration.split(':').try_fold(0.0, |sum, part| Some(sum * 60.0 + part.parse::<f64>().ok()?))
}

fn same_length(t: &Entry, item: &YtResult, within: f64) -> bool {
    seconds(item).is_some_and(|s| (t.track_time_millis / 1000.0 - s).abs() <= within)
}

/// How much an album of YouTube Music is like this release. From 2 on it is
/// this one: covers of it for karaoke have its name, and maybe its lengths,
/// but not its artist.
fn likeness(r: &Release, tracks: &[Entry], title: &str, items: &[YtResult]) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let share = |n: usize| n as f32 / items.len().max(tracks.len()) as f32;
    let lengths = share(tracks.iter().filter(|t| items.iter().any(|i| same_length(t, i, 3.0))).count());
    let theirs = items.iter().filter(|i| fit(&r.artist, &i.uploader) > 0).count() as f32 / items.len() as f32;
    let (called, said) = (r.is_called(title), normalize(title));
    let among = [&r.name, &r.also].iter().map(|n| normalize(n)).any(|n| !n.is_empty() && (said.contains(&n) || n.contains(&said)));
    let named = if called { 1.0 } else if among { 0.5 } else { 0.0 };
    match theirs > 0.0 {
        true => theirs + lengths + named,
        // An artist may have another name there.
        false => (lengths + named) * if called { 1.0 } else { 0.5 },
    }
}

/// Calls the songs what they are called where the artist is from: on YouTube
/// it is often "Kawakiwoameku".
fn name(items: &mut [YtResult], tracks: &[Entry], artist: &str) {
    let mut left: Vec<Option<&Entry>> = tracks.iter().map(Some).collect();
    for (n, item) in items.iter_mut().enumerate() {
        let here = left.get(n).copied().flatten().filter(|t| same_length(t, item, 4.0)).map(|_| n);
        if let Some(t) = here.or_else(|| left.iter().position(|t| t.is_some_and(|t| same_length(t, item, 2.0)))).and_then(|at| left[at].take()) {
            item.title.clone_from(&t.track_name);
        }
        item.uploader = artist.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::tests::song;

    fn entry(name: &str, songs: u32, day: &str) -> Entry {
        Entry { collection_id: 5, collection_name: name.into(), artist_name: "A".into(), track_count: songs, release_date: format!("{day}T08:00:00Z"), ..Default::default() }
    }

    fn track(name: &str, secs: f64) -> Entry {
        Entry { track_id: 1, track_name: name.into(), track_time_millis: secs * 1000.0, ..Default::default() }
    }

    fn item(title: &str, by: &str, duration: &str) -> YtResult {
        YtResult { id: "aaaaaaaaaaa".into(), title: title.into(), uploader: by.into(), duration: duration.into(), url: String::new() }
    }

    #[test]
    fn a_single_is_called_like_its_song_and_an_album_as_in_the_library() {
        let single = Release::new(&entry("Patient A - Single", 1, "2026-10-24"), Some(&entry("患者A - Single", 1, "")), "JP");
        assert_eq!((single.name.as_str(), single.kind.as_str(), single.day.as_str()), ("患者A", "Single", "2026-10-24"));
        let album = Release::new(&entry("Kyougen", 14, "2022-01-26"), Some(&entry("狂言", 14, "")), "JP");
        assert_eq!((album.name.as_str(), album.kind.as_str(), album.when().as_str(), album.full_date().as_str()), ("Kyougen", "Album", "2022", "26 January 2022"));
        assert!(album.is_called("狂言") && album.is_called("KYOUGEN") && !album.is_called(""));
        assert!(single.is_in(&[song("/a", "患者A", "A")]) && !single.is_in(&[song("/a", "患者A", "B")]));
    }

    #[test]
    fn newest_first_and_once() {
        let new = |name, songs, day| Release::new(&entry(name, songs, day), None, "US");
        let all = in_order(vec![new("Old", 9, "2020-01-01"), new("New", 9, "2026-01-01"), new("new", 9, "2025-12-31"), new("New", 12, "2026-02-01")]);
        assert_eq!(all.iter().map(|r| (r.name.as_str(), r.songs)).collect::<Vec<_>>(), [("New", 12), ("New", 9), ("Old", 9)]);
    }

    #[test]
    fn the_right_album_is_told_from_covers_of_it() {
        let r = Release { name: "Daddy! Do!".into(), artist: "鈴木雅之".into(), ..Default::default() };
        let tracks = [track("DADDY ! DO !", 252.0), track("DADDY ! DO ! (Instrumental)", 252.0)];
        let like = |title: &str, items: &[YtResult]| likeness(&r, &tracks, title, items);
        let right = like("Daddy! Do!", &[item("Daddy Do", "鈴木雅之 Official", "4:12"), item("Daddy Do (Inst.)", "鈴木雅之 Official", "4:12")]);
        let karaoke = like("Daddy! Do! (カラオケ) [原曲歌手:鈴木雅之]", &[item("Daddy! Do!", "歌っちゃ王 - Topic", "4:12")]);
        let other_name = like("Daddy! Do!", &[item("Daddy Do", "Masayuki Suzuki", "4:12"), item("Daddy Do (Inst.)", "Masayuki Suzuki", "4:13")]);
        let other_album = like("Best of", &[item("X", "鈴木雅之 Official", "3:00"), item("Y", "鈴木雅之 Official", "2:00")]);
        assert!(right == 3.0 && other_name == 2.0 && karaoke < 1.0 && other_album < 2.0, "{right} {other_name} {karaoke} {other_album}");
        assert_eq!(like("Daddy! Do!", &[]), 0.0);
    }

    #[test]
    fn songs_get_the_names_of_their_country() {
        let mut items = [item("Kawakiwoameku", "Ado", "4:12"), item("Bonus", "Ado", "1:00"), item("Mousou", "Ado", "2:59")];
        name(&mut items, &[track("カワキヲアメク", 253.0), track("妄想", 179.4)], "Ado");
        assert_eq!(items.each_ref().map(|i| i.title.as_str()), ["カワキヲアメク", "Bonus", "妄想"]);
    }
}
